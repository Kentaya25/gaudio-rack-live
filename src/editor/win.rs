//! Fenêtre Win32 native qui accueille l'interface d'un plugin (IPlugView).
//!
//! Les messages de ces fenêtres sont distribués par la boucle d'événements
//! de l'application principale (même thread), il n'y a donc pas de boucle à part.
//! Chaque appel au plugin passe par le garde-fou (`SlotFlags::call`).

use std::cell::Cell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Once};

use crate::vst::plugin::SlotFlags;
use anyhow::{anyhow, bail, Result};
use vst3::Steinberg::Vst::{IEditController, IEditControllerTrait};
use vst3::Steinberg::*;
use vst3::{Class, ComPtr, ComWrapper};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const CLASS_NAME: &str = "RackLivePluginEditor";

struct WinShared {
    hwnd: AtomicIsize,
    closed: AtomicBool,
    in_resize: AtomicBool,
}

struct WinState {
    shared: Arc<WinShared>,
    flags: Arc<SlotFlags>,
    view: ManuallyDrop<ComPtr<IPlugView>>,
    resizable: bool,
    sizing: Cell<bool>,
}

/// Cadre fourni au plugin pour qu'il puisse demander un redimensionnement.
struct PlugFrame {
    shared: Arc<WinShared>,
}

impl Class for PlugFrame {
    type Interfaces = (IPlugFrame,);
}

impl IPlugFrameTrait for PlugFrame {
    unsafe fn resizeView(&self, view: *mut IPlugView, new_size: *mut ViewRect) -> tresult {
        let hwnd = self.shared.hwnd.load(Ordering::Acquire) as HWND;
        if hwnd.is_null() || new_size.is_null() || view.is_null() {
            return vst3::Steinberg::kInvalidArgument;
        }
        let r = &*new_size;
        let (w, h) = window_size_for_client(hwnd, r.right - r.left, r.bottom - r.top);
        self.shared.in_resize.store(true, Ordering::Release);
        SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        self.shared.in_resize.store(false, Ordering::Release);
        if let Some(v) = vst3::ComRef::from_raw(view) {
            v.onSize(new_size);
        }
        vst3::Steinberg::kResultOk
    }
}

unsafe fn window_size_for_client(hwnd: HWND, cw: i32, ch: i32) -> (i32, i32) {
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let mut rc = RECT { left: 0, top: 0, right: cw.max(1), bottom: ch.max(1) };
    AdjustWindowRectEx(&mut rc, style, 0, ex);
    (rc.right - rc.left, rc.bottom - rc.top)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WinState;
    if st.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &*st;
    match msg {
        WM_CLOSE => {
            // L'application détruit la fenêtre proprement (removed() d'abord).
            st.shared.closed.store(true, Ordering::Release);
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_SIZE => {
            if st.resizable && !st.shared.in_resize.load(Ordering::Acquire) && !st.sizing.get() {
                st.sizing.set(true);
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let mut vr = ViewRect { left: 0, top: 0, right: rc.right, bottom: rc.bottom };
                let v = &st.view;
                if st.flags.ok(|| v.checkSizeConstraint(&mut vr)) {
                    st.flags.call(|| v.onSize(&mut vr));
                }
                st.sizing.set(false);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => 1,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let name = wide(CLASS_NAME);
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: GetModuleHandleW(std::ptr::null()),
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as usize as HBRUSH,
            lpszMenuName: std::ptr::null(),
            lpszClassName: name.as_ptr(),
        };
        RegisterClassW(&wc);
        // `name` doit rester valide : on le garde à vie.
        std::mem::forget(name);
    });
}

pub struct EditorWindow {
    state: Box<WinState>,
    frame: ComWrapper<PlugFrame>,
    hwnd: HWND,
}

impl EditorWindow {
    pub fn open(controller: &ComPtr<IEditController>, flags: &Arc<SlotFlags>, title: &str, owner: Option<isize>) -> Result<EditorWindow> {
        register_class();
        unsafe {
            let crashed = || anyhow!("le plugin a planté : {}", flags.crash_reason());
            let Some(raw) = flags.call(|| controller.createView(c"editor".as_ptr())) else { return Err(crashed()) };
            let view = ComPtr::from_raw(raw).ok_or_else(|| anyhow!("ce plugin n'a pas d'interface graphique"))?;
            // Libérée à la main : un plugin qui a planté n'est plus rappelé, même pour ça.
            let view = ManuallyDrop::new(view);
            let release = |mut v: ManuallyDrop<ComPtr<IPlugView>>| {
                flags.call(|| ManuallyDrop::drop(&mut v));
            };
            if !flags.ok(|| view.isPlatformTypeSupported(kPlatformTypeHWND)) {
                release(view);
                if flags.crashed() {
                    return Err(crashed());
                }
                bail!("l'interface du plugin n'est pas compatible Windows");
            }
            let mut size: ViewRect = std::mem::zeroed();
            flags.call(|| view.getSize(&mut size));
            let (mut cw, mut ch) = (size.right - size.left, size.bottom - size.top);
            if cw <= 0 || ch <= 0 {
                cw = 640;
                ch = 400;
            }
            let resizable = flags.call(|| view.canResize()) == Some(vst3::Steinberg::kResultTrue);

            let shared = Arc::new(WinShared {
                hwnd: AtomicIsize::new(0),
                closed: AtomicBool::new(false),
                in_resize: AtomicBool::new(false),
            });
            let state = Box::new(WinState { shared: shared.clone(), flags: flags.clone(), view, resizable, sizing: Cell::new(false) });
            let view = &state.view;

            let mut style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
            if resizable {
                style |= WS_THICKFRAME | WS_MAXIMIZEBOX;
            }
            let mut rc = RECT { left: 0, top: 0, right: cw, bottom: ch };
            AdjustWindowRectEx(&mut rc, style, 0, 0);
            let class = wide(CLASS_NAME);
            let wtitle = wide(title);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                wtitle.as_ptr(),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                rc.right - rc.left,
                rc.bottom - rc.top,
                owner.map(|h| h as HWND).unwrap_or(std::ptr::null_mut()),
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                &*state as *const WinState as *const c_void,
            );
            if hwnd.is_null() {
                release(state.view);
                bail!("impossible de créer la fenêtre du plugin");
            }
            shared.hwnd.store(hwnd as isize, Ordering::Release);

            let frame = ComWrapper::new(PlugFrame { shared: shared.clone() });
            let fp = frame.as_com_ref::<IPlugFrame>().unwrap().as_ptr();
            flags.call(|| view.setFrame(fp));

            let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
            if !flags.crashed() {
                if let Some(cs) = view.cast::<IPlugViewContentScaleSupport>() {
                    flags.call(|| cs.setContentScaleFactor(scale));
                    if flags.crashed() {
                        std::mem::forget(cs);
                    }
                }
            }

            if !flags.ok(|| view.attached(hwnd as *mut c_void, kPlatformTypeHWND)) {
                flags.call(|| view.setFrame(std::ptr::null_mut()));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                if flags.crashed() {
                    // Sa fenêtre contient peut-être déjà ses contrôles : on la cache sans y toucher.
                    ShowWindow(hwnd, SW_HIDE);
                    std::mem::forget(frame);
                    return Err(crashed());
                }
                DestroyWindow(hwnd);
                release(state.view);
                bail!("le plugin n'a pas pu afficher son interface");
            }

            // La taille peut changer une fois l'interface attachée (mise à l'échelle).
            let mut size2: ViewRect = std::mem::zeroed();
            if flags.ok(|| view.getSize(&mut size2)) {
                let (w2, h2) = (size2.right - size2.left, size2.bottom - size2.top);
                if w2 > 0 && h2 > 0 && (w2 != cw || h2 != ch) {
                    let (w, h) = window_size_for_client(hwnd, w2, h2);
                    shared.in_resize.store(true, Ordering::Release);
                    SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER);
                    shared.in_resize.store(false, Ordering::Release);
                }
            }
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            Ok(EditorWindow { state, frame, hwnd })
        }
    }

    pub fn is_closed(&self) -> bool {
        self.state.shared.closed.load(Ordering::Acquire)
    }

    pub fn focus(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
        }
    }
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        let f = self.state.flags.clone();
        unsafe {
            let v = &self.state.view;
            f.call(|| v.removed());
            f.call(|| v.setFrame(std::ptr::null_mut()));
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            self.state.shared.hwnd.store(0, Ordering::Release);
            if f.crashed() {
                // Le plugin a planté : sa fenêtre est cachée et abandonnée, il n'est plus rappelé.
                ShowWindow(self.hwnd, SW_HIDE);
                std::mem::forget(self.frame.clone());
                return;
            }
            DestroyWindow(self.hwnd);
            let v = &mut self.state.view;
            f.call(|| ManuallyDrop::drop(v));
        }
    }
}
