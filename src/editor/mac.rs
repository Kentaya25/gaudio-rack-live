//! Fenêtre macOS (AppKit) qui accueille l'interface d'un plugin (IPlugView).
//!
//! Même rôle que `win.rs`. AppKit n'accepte que le fil principal : c'est celui de l'interface de
//! Rack Live, et c'est lui aussi qui distribue les clics à ces fenêtres. Les tailles sont en points :
//! le Mac s'occupe seul des écrans Retina. Chaque appel au plugin passe par le garde-fou.

use std::cell::Cell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use crate::vst::plugin::SlotFlags;
use anyhow::{anyhow, bail, Result};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSBackingStoreType, NSFloatingWindowLevel, NSWindow, NSWindowDelegate, NSWindowStyleMask};
use objc2_foundation::{NSNotification, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};
use vst3::Steinberg::Vst::{IEditController, IEditControllerTrait};
use vst3::Steinberg::*;
use vst3::{Class, ComPtr, ComRef, ComWrapper};

struct Shared {
    flags: Arc<SlotFlags>,
    window: Retained<NSWindow>,
    /// Libérée à la main : un plugin qui a planté n'est plus rappelé, même pour ça.
    view: ManuallyDrop<ComPtr<IPlugView>>,
    resizable: bool,
    closed: Cell<bool>,
    /// Vrai pendant que Rack Live change lui-même la taille de la fenêtre.
    sizing: Cell<bool>,
    /// Faux dès que la vue est rendue au plugin.
    alive: Cell<bool>,
}

fn rect(w: f64, h: f64) -> ViewRect {
    ViewRect { left: 0, top: 0, right: w.round() as i32, bottom: h.round() as i32 }
}

impl Shared {
    fn content(&self) -> NSSize {
        self.window.contentRectForFrameRect(self.window.frame()).size
    }

    /// Change la taille utile de la fenêtre ; son coin haut gauche ne bouge pas.
    fn resize(&self, w: f64, h: f64) {
        let old = self.window.frame();
        let content = NSRect::new(old.origin, NSSize::new(w.max(1.0), h.max(1.0)));
        let size = self.window.frameRectForContentRect(content).size;
        // Sur Mac, l'origine est en bas : c'est elle qui se déplace.
        let origin = NSPoint::new(old.origin.x, old.origin.y + old.size.height - size.height);
        let before = self.sizing.replace(true);
        self.window.setFrame_display(NSRect::new(origin, size), true);
        self.sizing.set(before);
    }
}

define_class!(
    // SAFETY : NSObject n'impose rien à ses sous-classes, et `Delegate` n'a pas de `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Rc<Shared>]
    struct Delegate;

    // SAFETY : aucun engagement à tenir.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY : les signatures sont celles d'AppKit.
    unsafe impl NSWindowDelegate for Delegate {
        /// Bouton rouge : la fenêtre se cache, Rack Live la détruit ensuite proprement (removed() d'abord).
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _sender: &NSWindow) -> bool {
            let s = self.ivars();
            s.closed.set(true);
            s.window.orderOut(None);
            false
        }

        /// Pendant qu'on tire un bord : le plugin dit quelles tailles il accepte.
        #[unsafe(method(windowWillResize:toSize:))]
        fn window_will_resize(&self, _sender: &NSWindow, wanted: NSSize) -> NSSize {
            let s = self.ivars();
            if !s.resizable || !s.alive.get() {
                return s.window.frame().size;
            }
            let content = s.window.contentRectForFrameRect(NSRect::new(NSPoint::new(0.0, 0.0), wanted)).size;
            let mut r = rect(content.width, content.height);
            let v = &s.view;
            if s.flags.call(|| unsafe { v.checkSizeConstraint(&mut r) }) != Some(kResultTrue) {
                s.flags.call(|| unsafe { v.getSize(&mut r) });
            }
            let size = NSSize::new((r.right - r.left).max(1) as f64, (r.bottom - r.top).max(1) as f64);
            s.window.frameRectForContentRect(NSRect::new(NSPoint::new(0.0, 0.0), size)).size
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _n: &NSNotification) {
            let s = self.ivars();
            if s.resizable && s.alive.get() && !s.sizing.get() {
                s.sizing.set(true);
                let size = s.content();
                let mut r = rect(size.width, size.height);
                let v = &s.view;
                s.flags.call(|| unsafe { v.onSize(&mut r) });
                s.sizing.set(false);
            }
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker, shared: Rc<Shared>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(shared);
        // SAFETY : la signature de `init` de NSObject est la bonne.
        unsafe { msg_send![super(this), init] }
    }
}

/// Cadre fourni au plugin pour qu'il puisse demander un redimensionnement.
struct PlugFrame {
    shared: Weak<Shared>,
}

impl Class for PlugFrame {
    type Interfaces = (IPlugFrame,);
}

impl IPlugFrameTrait for PlugFrame {
    unsafe fn resizeView(&self, view: *mut IPlugView, new_size: *mut ViewRect) -> tresult {
        // Une demande venue d'un autre fil est refusée avant de toucher à quoi que ce soit.
        if MainThreadMarker::new().is_none() || view.is_null() || new_size.is_null() {
            return kInvalidArgument;
        }
        let Some(s) = self.shared.upgrade().filter(|s| s.alive.get()) else { return kInvalidArgument };
        let r = &*new_size;
        s.resize((r.right - r.left) as f64, (r.bottom - r.top) as f64);
        if let Some(v) = ComRef::from_raw(view) {
            v.onSize(new_size);
        }
        kResultOk
    }
}

pub struct EditorWindow {
    shared: Rc<Shared>,
    frame: ComWrapper<PlugFrame>,
    /// La fenêtre ne garde pas son délégué en vie : c'est à nous de le faire.
    delegate: Retained<Delegate>,
}

impl EditorWindow {
    pub fn open(controller: &ComPtr<IEditController>, flags: &Arc<SlotFlags>, title: &str, _owner: Option<isize>) -> Result<EditorWindow> {
        let mtm = MainThreadMarker::new().ok_or_else(|| anyhow!("fenêtre demandée hors du fil principal"))?;
        // AppKit doit être prêt avant la première fenêtre (sans effet s'il l'est déjà).
        NSApplication::sharedApplication(mtm);
        let crashed = || anyhow!("le plugin a planté : {}", flags.crash_reason());

        // SAFETY : appels VST3 sur le fil de l'interface, chacun sous garde-fou.
        unsafe {
            let Some(raw) = flags.call(|| controller.createView(c"editor".as_ptr())) else { return Err(crashed()) };
            let view = ManuallyDrop::new(ComPtr::from_raw(raw).ok_or_else(|| anyhow!("ce plugin n'a pas d'interface graphique"))?);
            if !flags.ok(|| view.isPlatformTypeSupported(kPlatformTypeNSView)) {
                if flags.crashed() {
                    return Err(crashed());
                }
                let mut view = view;
                flags.call(|| ManuallyDrop::drop(&mut view));
                bail!("l'interface du plugin n'est pas compatible Mac");
            }
            let mut size = rect(0.0, 0.0);
            flags.call(|| view.getSize(&mut size));
            let (mut w, mut h) = ((size.right - size.left) as f64, (size.bottom - size.top) as f64);
            if w <= 0.0 || h <= 0.0 {
                (w, h) = (640.0, 400.0);
            }
            let resizable = flags.call(|| view.canResize()) == Some(kResultTrue);

            let mut style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
            if resizable {
                style |= NSWindowStyleMask::Resizable;
            }
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h)),
                style,
                NSBackingStoreType::Buffered,
                false,
            );
            // Sans ça, AppKit la libérerait une seconde fois à la fermeture.
            window.setReleasedWhenClosed(false);
            window.setTitle(&NSString::from_str(title));
            // Au-dessus de Rack Live, mais jamais au-dessus d'une autre application.
            window.setLevel(NSFloatingWindowLevel);
            window.setHidesOnDeactivate(true);
            cascade(&window);

            let shared = Rc::new(Shared {
                flags: flags.clone(),
                window,
                view,
                resizable,
                closed: Cell::new(false),
                sizing: Cell::new(false),
                alive: Cell::new(true),
            });
            let delegate = Delegate::new(mtm, shared.clone());
            shared.window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            let frame = ComWrapper::new(PlugFrame { shared: Rc::downgrade(&shared) });
            // Construite avant l'affichage : si le plugin refuse ou plante, `Drop` range tout.
            let me = EditorWindow { shared, frame, delegate };

            let (s, v) = (&me.shared, &me.shared.view);
            let fp = me.frame.as_com_ref::<IPlugFrame>().unwrap().as_ptr();
            flags.call(|| v.setFrame(fp));
            let parent = s.window.contentView().ok_or_else(|| anyhow!("impossible de créer la fenêtre du plugin"))?;
            let parent = Retained::as_ptr(&parent) as *mut c_void;
            if !flags.ok(|| v.attached(parent, kPlatformTypeNSView)) {
                return Err(if flags.crashed() { crashed() } else { anyhow!("le plugin n'a pas pu afficher son interface") });
            }
            // La taille peut changer une fois l'interface attachée.
            let mut now = rect(0.0, 0.0);
            if flags.ok(|| v.getSize(&mut now)) {
                let (w2, h2) = ((now.right - now.left) as f64, (now.bottom - now.top) as f64);
                let c = s.content();
                if w2 > 0.0 && h2 > 0.0 && (w2 != c.width || h2 != c.height) {
                    s.resize(w2, h2);
                }
            }
            s.window.makeKeyAndOrderFront(None);
            Ok(me)
        }
    }

    pub fn is_closed(&self) -> bool {
        self.shared.closed.get()
    }

    pub fn focus(&self) {
        let w = &self.shared.window;
        if w.isMiniaturized() {
            w.deminiaturize(None);
        }
        w.makeKeyAndOrderFront(None);
    }
}

/// Au centre pour la première, puis un peu décalées : deux fenêtres ne se cachent pas.
fn cascade(window: &NSWindow) {
    thread_local!(static NEXT: Cell<Option<(f64, f64)>> = const { Cell::new(None) });
    window.center();
    let from = NEXT.get().map_or(NSPoint::new(0.0, 0.0), |(x, y)| NSPoint::new(x, y));
    let next = window.cascadeTopLeftFromPoint(from);
    NEXT.set(Some((next.x, next.y)));
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        let s = &self.shared;
        let (f, v) = (&s.flags, &s.view);
        // SAFETY : appels VST3 sur le fil de l'interface, chacun sous garde-fou.
        unsafe {
            f.call(|| v.removed());
            f.call(|| v.setFrame(std::ptr::null_mut()));
            s.alive.set(false);
            s.window.setDelegate(None);
            s.window.orderOut(None);
            if f.crashed() {
                // Le plugin a planté : sa fenêtre est cachée et abandonnée, il n'est plus rappelé.
                std::mem::forget(self.frame.clone());
                std::mem::forget(self.delegate.clone());
                std::mem::forget(s.window.clone());
                return;
            }
            s.window.close();
            // `view` ne se libère pas toute seule (ManuallyDrop) : on rend ici notre unique part.
            let raw = v.as_ptr();
            f.call(|| drop(ComPtr::from_raw(raw)));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use objc2_app_kit::NSView;

    use super::*;
    use crate::vst::essai;
    use crate::vst::plugin::PluginInstance;

    const ASK: &str = "RACKLIVE_ESSAI_FENETRE";
    const DONE: &str = "fenêtre de plugin : tout est bon";

    /// AppKit exige le fil principal, et les essais tournent sur d'autres : l'essai relance ce
    /// programme, et la scène se joue avant même son `main`.
    #[used]
    #[link_section = "__DATA,__mod_init_func"]
    static BEFORE_MAIN: extern "C" fn() = {
        extern "C" fn play() {
            if std::env::var_os(ASK).is_some() {
                a_window_lives_its_life();
                a_crash_while_showing_is_survived();
                println!("{DONE}");
                std::process::exit(0);
            }
        }
        play
    };

    #[test]
    fn mac_plugin_windows_open_resize_and_close() {
        let out = std::process::Command::new(std::env::current_exe().unwrap()).arg("--list").env(ASK, "1").output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains(DONE), "{:?}\n{said}\n{}", out.status, String::from_utf8_lossy(&out.stderr));
    }

    thread_local! {
        static SIZE: Cell<(i32, i32)> = const { Cell::new((400, 300)) };
        static FRAME: Cell<*mut IPlugFrame> = const { Cell::new(std::ptr::null_mut()) };
        static INSIDE: RefCell<Option<Retained<NSView>>> = const { RefCell::new(None) };
        static CRASH: Cell<bool> = const { Cell::new(false) };
        static REMOVED: Cell<u32> = const { Cell::new(0) };
        static FREED: Cell<u32> = const { Cell::new(0) };
    }

    /// Une interface de plugin minimale : un carré vide, 200 × 100 au moins.
    struct Face;

    impl Drop for Face {
        fn drop(&mut self) {
            FREED.set(FREED.get() + 1);
        }
    }

    impl Class for Face {
        type Interfaces = (IPlugView,);
    }

    impl IPlugViewTrait for Face {
        unsafe fn isPlatformTypeSupported(&self, kind: FIDString) -> tresult {
            let nsview = std::ffi::CStr::from_ptr(kind) == std::ffi::CStr::from_ptr(kPlatformTypeNSView);
            if nsview { kResultTrue } else { kResultFalse }
        }
        unsafe fn attached(&self, parent: *mut c_void, _: FIDString) -> tresult {
            if CRASH.get() {
                std::ptr::read_volatile(std::hint::black_box(16usize) as *const u64);
            }
            let mtm = MainThreadMarker::new().unwrap();
            let (w, h) = SIZE.get();
            let v = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w as f64, h as f64)));
            (*(parent as *const NSView)).addSubview(&v);
            INSIDE.set(Some(v));
            kResultOk
        }
        unsafe fn removed(&self) -> tresult {
            REMOVED.set(REMOVED.get() + 1);
            if let Some(v) = INSIDE.take() {
                v.removeFromSuperview();
            }
            kResultOk
        }
        unsafe fn onWheel(&self, _: f32) -> tresult {
            kResultFalse
        }
        unsafe fn onKeyDown(&self, _: char16, _: int16, _: int16) -> tresult {
            kResultFalse
        }
        unsafe fn onKeyUp(&self, _: char16, _: int16, _: int16) -> tresult {
            kResultFalse
        }
        unsafe fn getSize(&self, r: *mut ViewRect) -> tresult {
            let (w, h) = SIZE.get();
            *r = rect(w as f64, h as f64);
            kResultOk
        }
        unsafe fn onSize(&self, r: *mut ViewRect) -> tresult {
            SIZE.set(((*r).right - (*r).left, (*r).bottom - (*r).top));
            kResultOk
        }
        unsafe fn onFocus(&self, _: TBool) -> tresult {
            kResultOk
        }
        unsafe fn setFrame(&self, f: *mut IPlugFrame) -> tresult {
            FRAME.set(f);
            kResultOk
        }
        unsafe fn canResize(&self) -> tresult {
            kResultTrue
        }
        unsafe fn checkSizeConstraint(&self, r: *mut ViewRect) -> tresult {
            (*r).right = (*r).right.max((*r).left + 200);
            (*r).bottom = (*r).bottom.max((*r).top + 100);
            kResultTrue
        }
    }

    fn face() -> *mut IPlugView {
        ComWrapper::new(Face).to_com_ptr::<IPlugView>().unwrap().into_raw()
    }

    fn size(e: &EditorWindow) -> (f64, f64) {
        let s = e.shared.content();
        (s.width, s.height)
    }

    fn a_window_lives_its_life() {
        essai::set_face(face);
        let p = PluginInstance::load(&essai::gain(), 1).unwrap();
        let e = EditorWindow::open(p.controller().unwrap(), &p.flags, "Essai — Rack 1", None).unwrap();
        assert_eq!(size(&e), (400.0, 300.0), "la taille demandée par le plugin");
        let w = e.shared.window.clone();
        assert_eq!(w.title().to_string(), "Essai — Rack 1");
        let inside = INSIDE.with_borrow(|v| v.as_ref().and_then(|v| v.window()));
        assert_eq!(inside.as_deref(), Some(&*w), "l'interface est bien dans notre fenêtre");

        // Le plugin demande plus grand : le haut de la fenêtre reste en place.
        let top = |w: &NSWindow| w.frame().origin.y + w.frame().size.height;
        let before = top(&w);
        let view = e.shared.view.as_ptr();
        let r = unsafe { ComRef::from_raw(FRAME.get()).unwrap().resizeView(view, &mut rect(520.0, 340.0)) };
        assert_eq!((r, size(&e), SIZE.get()), (kResultOk, (520.0, 340.0), (520, 340)));
        assert_eq!(top(&w), before);

        // On tire un bord : jamais plus petit que ce que le plugin accepte, et il est prévenu.
        let tiny = e.delegate.windowWillResize_toSize(&w, NSSize::new(10.0, 10.0));
        let tiny = w.contentRectForFrameRect(NSRect::new(NSPoint::new(0.0, 0.0), tiny)).size;
        assert_eq!((tiny.width, tiny.height), (200.0, 100.0));
        w.setContentSize(NSSize::new(600.0, 420.0));
        assert_eq!(SIZE.get(), (600, 420), "le plugin suit la fenêtre");

        // Bouton rouge, puis Rack Live range.
        assert!(!e.is_closed());
        w.performClose(None);
        assert!(e.is_closed() && !w.isVisible());
        assert_eq!(REMOVED.get(), 0, "encore attachée : c'est Rack Live qui la retire");
        drop(e);
        assert_eq!((REMOVED.get(), FREED.get()), (1, 1), "retirée une fois, libérée une fois");
        assert!(FRAME.get().is_null());
        assert!(!p.flags.crashed());
    }

    fn a_crash_while_showing_is_survived() {
        CRASH.set(true);
        let p = PluginInstance::load(&essai::gain(), 2).unwrap();
        let e = EditorWindow::open(p.controller().unwrap(), &p.flags, "Essai", None).err().expect("il plante").to_string();
        assert_eq!(e, "le plugin a planté : accès mémoire interdit");
        assert_eq!((REMOVED.get(), FREED.get()), (1, 1), "il n'est plus jamais rappelé");
        CRASH.set(false);
        assert!(EditorWindow::open(p.controller().unwrap(), &p.flags, "Essai", None).is_err(), "ni rouvert");
    }
}
