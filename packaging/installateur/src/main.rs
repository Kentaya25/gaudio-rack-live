//! Installateur de Gaudio Rack Live : un seul exe qui contient l'application.
//!
//! Installation pour l'utilisateur courant, sans droits administrateur :
//! `%LOCALAPPDATA%\Programs\Gaudio Rack Live`, raccourci dans le menu Démarrer, entrée dans
//! « Applications installées » de Windows. Désinstallation (`--uninstall`) depuis les Paramètres de Windows ;
//! la session et la liste des plugins (`%APPDATA%\Gaudio Rack Live`) sont gardées.

#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const NAME: &str = "Gaudio Rack Live";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const APP_EXE: &str = "Gaudio Rack Live.exe";
const UNINSTALLER: &str = "Désinstaller.exe";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Gaudio Rack Live";

/// Module « Micro Windows » : copié dans Program Files par l'application, seulement si l'utilisateur s'en sert.
const MICRO_DLL: &str = "gaudio_micro.dll";
/// Présente tant qu'un Micro Windows est installé.
const MICRO_KEY: &str = r"SOFTWARE\Gaudio\Rack Live\Micros";

const FILES: [(&str, &[u8]); 3] = [
    (APP_EXE, include_bytes!(concat!(env!("RACKLIVE_PAYLOAD"), "/racklive.exe"))),
    (MICRO_DLL, include_bytes!(concat!(env!("RACKLIVE_PAYLOAD"), "/gaudio_micro.dll"))),
    ("LICENSE.txt", include_bytes!("../../../LICENSE")),
];

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MB_OK: u32 = 0x0;
const MB_YESNO: u32 = 0x4;
const MB_ICONINFORMATION: u32 = 0x40;
const MB_ICONWARNING: u32 = 0x30;
const MB_ICONQUESTION: u32 = 0x20;
const IDYES: i32 = 6;
const MOVEFILE_DELAY_UNTIL_REBOOT: u32 = 0x4;
const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as i32 as isize;
const WM_CLOSE: u32 = 0x10;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const KEY_READ_64: u32 = 0x20019 | 0x0100;
const KEY_WRITE: u32 = 0x20006;
const REG_SZ: u32 = 1;
const REG_DWORD: u32 = 4;

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, flags: u32) -> i32;
    fn EnumWindows(f: extern "system" fn(*mut c_void, isize) -> i32, param: isize) -> i32;
    fn IsWindowVisible(hwnd: *mut c_void) -> i32;
    fn GetWindowTextW(hwnd: *mut c_void, text: *mut u16, max: i32) -> i32;
    fn GetWindowThreadProcessId(hwnd: *mut c_void, pid: *mut u32) -> u32;
    fn PostMessageW(hwnd: *mut c_void, msg: u32, w: usize, l: isize) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(process: *mut c_void, flags: u32, name: *mut u16, size: *mut u32) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}
#[link(name = "advapi32")]
extern "system" {
    fn RegCreateKeyExW(
        key: isize,
        sub: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        sam: u32,
        sec: *const c_void,
        result: *mut isize,
        disposition: *mut u32,
    ) -> i32;
    fn RegSetValueExW(key: isize, name: *const u16, reserved: u32, ty: u32, data: *const u8, len: u32) -> i32;
    fn RegCloseKey(key: isize) -> i32;
    fn RegOpenKeyExW(key: isize, sub: *const u16, options: u32, sam: u32, result: *mut isize) -> i32;
    fn RegDeleteTreeW(key: isize, sub: *const u16) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn message(text: &str, flags: u32) -> i32 {
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide(NAME).as_ptr(), flags) }
}

fn ask(text: &str) -> bool {
    message(text, MB_YESNO | MB_ICONQUESTION) == IDYES
}

fn main() {
    let result = if std::env::args().any(|a| a == "--uninstall") { uninstall() } else { install() };
    if let Err(e) = result {
        message(&format!("L'opération n'a pas abouti :\n\n{e}"), MB_OK | MB_ICONWARNING);
    }
}

fn env_dir(var: &str) -> Result<PathBuf, String> {
    std::env::var_os(var).map(PathBuf::from).ok_or_else(|| format!("variable {var} absente"))
}

fn install_dir() -> Result<PathBuf, String> {
    Ok(env_dir("LOCALAPPDATA")?.join("Programs").join(NAME))
}

fn start_menu_link() -> Result<PathBuf, String> {
    Ok(env_dir("APPDATA")?.join(r"Microsoft\Windows\Start Menu\Programs").join(format!("{NAME}.lnk")))
}

/// Outil de Windows, par son chemin complet et sans fenêtre noire. Par son seul nom, un faux programme
/// posé à côté de l'installateur (dans Téléchargements) serait lancé à sa place.
fn tool(name: &str) -> Command {
    let windows = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let sys = windows.join("System32");
    let exe = if name == "powershell" { sys.join(r"WindowsPowerShell\v1.0\powershell.exe") } else { sys.join(format!("{name}.exe")) };
    let mut c = Command::new(exe);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

fn close_app() {
    close_exe(APP_EXE);
}

/// Un programme de ce nom tourne-t-il ? (`tasklist` ne cite le nom que s'il le trouve.)
fn running(exe: &str) -> bool {
    tool("tasklist")
        .args(["/FI", &format!("IMAGENAME eq {exe}"), "/NH", "/FO", "CSV"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(exe))
}

/// Attend la fin du programme, `secondes` au plus. Vrai s'il est fermé.
fn wait_closed(exe: &str, secondes: u64) -> bool {
    let fin = std::time::Instant::now() + std::time::Duration::from_secs(secondes);
    while std::time::Instant::now() < fin {
        if !running(exe) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    !running(exe)
}

/// Nom du fichier exe d'un programme en cours (vide si Windows refuse de le dire).
fn exe_name(pid: u32) -> String {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(p);
        let path = PathBuf::from(String::from_utf16_lossy(&buf[..if ok { len as usize } else { 0 }]));
        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// Demande à la fenêtre principale de se fermer, comme un clic sur ✕. Vrai si elle a été trouvée.
/// Pas `taskkill` : il s'adresse à la première fenêtre du programme, qui peut être une fenêtre
/// cachée ajoutée par Windows (indicateur de saisie). Rack Live ne recevait alors rien.
fn ask_to_close(exe: &str) -> bool {
    struct Search<'a> {
        exe: &'a str,
        found: bool,
    }
    extern "system" fn each(hwnd: *mut c_void, param: isize) -> i32 {
        unsafe {
            let s = &mut *(param as *mut Search);
            let mut title = [0u16; 64];
            let n = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32).max(0) as usize;
            if IsWindowVisible(hwnd) != 0 && String::from_utf16_lossy(&title[..n]) == NAME {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if exe_name(pid).eq_ignore_ascii_case(s.exe) {
                    s.found |= PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0;
                }
            }
        }
        1
    }
    let mut s = Search { exe, found: false };
    unsafe { EnumWindows(each, &mut s as *mut Search as isize) };
    s.found
}

/// Ferme le programme avant de remplacer ses fichiers. D'abord comme le bouton ✕ : Rack Live
/// enregistre la session, arrête l'audio et note une fermeture normale dans son journal.
/// De force seulement s'il ne s'est pas fermé en 10 secondes (mode scène verrouillé, plugin bloqué).
fn close_exe(exe: &str) {
    if !running(exe) {
        return;
    }
    let taskkill = |force: bool| {
        let mut c = tool("taskkill");
        if force {
            c.arg("/F");
        }
        let _ = c.args(["/IM", exe]).output();
    };
    if !ask_to_close(exe) {
        taskkill(false);
    }
    if wait_closed(exe, 10) {
        return;
    }
    taskkill(true);
    wait_closed(exe, 5);
    // Laisse Windows libérer les fichiers du programme fermé.
    std::thread::sleep(std::time::Duration::from_millis(300));
}

fn put(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(path, data).map_err(|e| format!("{} : {e}", path.display()))
}

fn shortcut(link: &Path, target: &Path) -> Result<(), String> {
    let ps = |s: &Path| s.display().to_string().replace('\'', "''");
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}'); $s.TargetPath='{}'; $s.WorkingDirectory='{}'; $s.Description='Chaîne de plugins VST3 pour le live et le stream'; $s.Save()",
        ps(link),
        ps(target),
        ps(target.parent().unwrap_or(target)),
    );
    let out = tool("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .map_err(|e| format!("raccourci : {e}"))?;
    out.status.success().then_some(()).ok_or_else(|| format!("raccourci : {}", String::from_utf8_lossy(&out.stderr).trim()))
}

fn install() -> Result<(), String> {
    let dir = install_dir()?;
    let upgrade = dir.join(APP_EXE).exists();
    let question = format!(
        "{} Gaudio Rack Live {VERSION} pour ton compte Windows ?\n\n{}\n\n\
         Tes réglages de RackLive sont repris au premier lancement, sans toucher à l'ancienne version.",
        if upgrade { "Mettre à jour" } else { "Installer" },
        dir.display()
    );
    if !ask(&question) {
        return Ok(());
    }
    close_app();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{} : {e}", dir.display()))?;
    for (name, data) in FILES {
        put(&dir.join(name), data)?;
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    put(&dir.join(UNINSTALLER), &std::fs::read(&me).map_err(|e| e.to_string())?)?;

    let app = dir.join(APP_EXE);
    shortcut(&start_menu_link()?, &app)?;
    register_uninstall(&dir, &app)?;

    if ask(&format!("Gaudio Rack Live {VERSION} est installé.\n\nOuvrir l'application maintenant ?")) {
        let _ = Command::new(&app).current_dir(&dir).spawn();
    }
    Ok(())
}

fn register_uninstall(dir: &Path, app: &Path) -> Result<(), String> {
    unsafe {
        let mut key = 0isize;
        let r = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            wide(UNINSTALL_KEY).as_ptr(),
            0,
            std::ptr::null(),
            0,
            KEY_WRITE,
            std::ptr::null(),
            &mut key,
            std::ptr::null_mut(),
        );
        if r != 0 {
            return Err(format!("entrée « Applications installées » : code {r}"));
        }
        let uninstall = format!("\"{}\" --uninstall", dir.join(UNINSTALLER).display());
        let size_kb = (FILES.iter().map(|f| f.1.len()).sum::<usize>() / 1024 * 2) as u32;
        for (name, value) in [
            ("DisplayName", NAME.to_owned()),
            ("DisplayVersion", VERSION.to_owned()),
            ("Publisher", "Gaudio".to_owned()),
            ("DisplayIcon", app.display().to_string()),
            ("InstallLocation", dir.display().to_string()),
            ("UninstallString", uninstall),
            ("URLInfoAbout", "https://gaudio.pro/outils.html".to_owned()),
            ("HelpLink", "https://github.com/Kentaya25/gaudio-rack-live".to_owned()),
        ] {
            let v = wide(&value);
            RegSetValueExW(key, wide(name).as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32);
        }
        for (name, value) in [("NoModify", 1u32), ("NoRepair", 1), ("EstimatedSize", size_kb)] {
            RegSetValueExW(key, wide(name).as_ptr(), 0, REG_DWORD, &value as *const u32 as *const u8, 4);
        }
        RegCloseKey(key);
    }
    Ok(())
}

fn windows_mics_installed() -> bool {
    unsafe {
        let mut key = 0isize;
        let found = RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide(MICRO_KEY).as_ptr(), 0, KEY_READ_64, &mut key) == 0;
        if found {
            RegCloseKey(key);
        }
        found
    }
}

/// Des entrées Windows portent encore le son de Rack Live : les rendre à Windows avant de partir.
fn remove_windows_mics(dir: &Path) -> Result<(), String> {
    if !windows_mics_installed() {
        return Ok(());
    }
    message(
        "Tu as des Micros Windows : leurs entrées vont reprendre leur son d'origine.\n\nWindows va demander ton accord, puis son audio se coupera environ une seconde.",
        MB_OK | MB_ICONINFORMATION,
    );
    let app = dir.join(APP_EXE).display().to_string().replace('\'', "''");
    let script = format!("Start-Process -FilePath '{app}' -ArgumentList '--micro','tout-retirer' -Verb RunAs -Wait");
    let _ = tool("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output();
    if windows_mics_installed() {
        return Err("les Micros Windows sont toujours en place, rien n'a été désinstallé. Relance la désinstallation et réponds Oui à la demande de Windows.".into());
    }
    Ok(())
}

fn uninstall() -> Result<(), String> {
    if !ask("Désinstaller Gaudio Rack Live ?\n\nTa session et ta liste de plugins sont gardées, pour une prochaine installation.") {
        return Ok(());
    }
    close_app();
    let dir = install_dir()?;
    remove_windows_mics(&dir)?;
    let _ = std::fs::remove_file(start_menu_link()?);
    unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, wide(UNINSTALL_KEY).as_ptr());
    }
    for (name, _) in FILES {
        let p = dir.join(name);
        if p.exists() && std::fs::remove_file(&p).is_err() {
            unsafe {
                MoveFileExW(wide(&p.display().to_string()).as_ptr(), std::ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
            }
        }
    }
    // L'exe en cours ne peut pas s'effacer lui-même : un cmd détaché finit le travail.
    let _ = tool("cmd")
        .raw_arg(format!("/c %SystemRoot%\\System32\\ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"", dir.display()))
        .spawn();
    message("Gaudio Rack Live est désinstallé.", MB_OK | MB_ICONINFORMATION);
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Lancé depuis Téléchargements, l'installateur ne doit pas exécuter un faux `tasklist.exe` posé à
    /// côté de lui. L'essai se copie dans un dossier piégé et s'y relance.
    #[test]
    fn un_faux_outil_pose_a_cote_n_est_pas_lance() {
        if std::env::var_os("ESSAI_PIEGE").is_some() {
            // Dans le dossier piégé : le vrai `tasklist` voit ce programme tourner, le faux non.
            assert!(super::running("essai-piege.exe"), "faux tasklist lancé");
            return;
        }
        let d = std::env::temp_dir().join(format!("grl-piege-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let copie = d.join("essai-piege.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &copie).unwrap();
        std::fs::copy(r"C:\Windows\System32\hostname.exe", d.join("tasklist.exe")).unwrap();
        let s = super::Command::new(&copie)
            .args(["un_faux_outil", "--test-threads=1"])
            .env("ESSAI_PIEGE", "1")
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&d);
        assert!(s.status.success(), "{}", String::from_utf8_lossy(&s.stdout));
    }

    /// Essai à la main : `ESSAI_EXE="Essai Fermeture.exe" cargo test -- --ignored`, avec une copie de
    /// Rack Live lancée sous ce nom (profil d'essai). Ne touche jamais au vrai Rack Live.
    #[test]
    #[ignore]
    fn ferme_proprement_une_copie() {
        let exe = std::env::var("ESSAI_EXE").expect("ESSAI_EXE");
        assert_ne!(exe, super::APP_EXE, "jamais sur le vrai Rack Live");
        assert!(super::running(&exe), "{exe} ne tourne pas");
        let debut = std::time::Instant::now();
        super::close_exe(&exe);
        assert!(!super::running(&exe));
        println!("ESSAI fermé en {:.1} s", debut.elapsed().as_secs_f32());
    }
}
