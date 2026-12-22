//! Installation d'un Micro Windows sur une entrée existante : déclaration du module, sauvegarde des
//! valeurs d'origine, nom affiché, retrait complet.
//!
//! Les lectures marchent sans droits ; les écritures demandent l'administrateur. Rack Live se relance
//! donc lui-même avec [`demander`] (fenêtre de contrôle de compte de Windows) et [`executer`] fait le travail.

use std::path::{Path, PathBuf};

pub use crate::commun::*;
use crate::journal::noter;
use crate::lien::{self, Lien};
use crate::registre::{delete_tree, wide, RegKey, HKEY_LOCAL_MACHINE, REG_TYPE_MULTI_SZ, REG_TYPE_SZ};
use crate::{Guid, CLSID_MODULE};

const CLE: &str = "SOFTWARE\\Gaudio\\Rack Live\\Micros";
const CAPTURE: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\MMDevices\\Audio\\Capture";
const NOM: &str = "{a45c254e-df1c-4efd-8020-67d146a850e0},2";
const NOM_CARTE: &str = "{b3f8fa53-0004-438e-9003-51a46e139bfc},6";
const EFX: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},7";
const EFX_MODES: &str = "{d3993a3f-99c2-4402-b5ec-a92a0367664b},7";
/// Liste d'effets de fin de chaîne (pilotes récents) : si elle existe, Windows ignore [`EFX`].
const EFX_LISTE: &str = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},15";
const SANS_EFFETS: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5";
const MODE_DEFAUT: &str = "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}";
/// Valeurs de l'entrée touchées par l'installation : sauvegardées, puis remises au retrait.
const TOUCHEES: [&str; 4] = [EFX, EFX_MODES, EFX_LISTE, SANS_EFFETS];

fn refus(quoi: &'static str) -> impl Fn(i32) -> String {
    move |e| format!("{quoi} : accès refusé (code {e})")
}

pub fn entrees() -> Vec<Entree> {
    let Some(racine) = RegKey::open(HKEY_LOCAL_MACHINE, CAPTURE) else { return Vec::new() };
    let mut v: Vec<Entree> = racine.subkeys().into_iter().filter_map(|id| entree(&id)).collect();
    v.sort_by(|a, b| (&a.carte, &a.nom).cmp(&(&b.carte, &b.nom)));
    v
}

fn entree(id: &str) -> Option<Entree> {
    let k = RegKey::open(HKEY_LOCAL_MACHINE, &format!("{CAPTURE}\\{id}"))?;
    // 1 = DEVICE_STATE_ACTIVE
    if k.get_dword("DeviceState") != Some(1) {
        return None;
    }
    let p = RegKey::open(HKEY_LOCAL_MACHINE, &format!("{CAPTURE}\\{id}\\Properties"))?;
    Some(Entree { id: id.to_lowercase(), nom: p.get_string(Some(NOM))?, carte: p.get_string(Some(NOM_CARTE)).unwrap_or_default() })
}

/// Le module est-il (encore) déclaré sur cette entrée, et les effets autorisés ?
fn module_en_place(id: &str) -> bool {
    RegKey::open(HKEY_LOCAL_MACHINE, &format!("{CAPTURE}\\{id}\\FxProperties"))
        .is_some_and(|fx| module_declare(&fx) && fx.get_dword(SANS_EFFETS) != Some(1))
}

fn module_declare(fx: &RegKey) -> bool {
    let nous = CLSID_MODULE.to_string();
    match fx.get_raw(EFX_LISTE) {
        Some((REG_TYPE_MULTI_SZ, d)) => textes(&d).iter().any(|s| s.eq_ignore_ascii_case(&nous)),
        _ => fx.get_string(Some(EFX)).is_some_and(|s| s.eq_ignore_ascii_case(&nous)),
    }
}

pub fn micros() -> Vec<Micro> {
    let Some(racine) = RegKey::open(HKEY_LOCAL_MACHINE, CLE) else { return Vec::new() };
    let mut v: Vec<Micro> = racine
        .subkeys()
        .into_iter()
        .filter_map(|id| {
            let k = RegKey::open(HKEY_LOCAL_MACHINE, &format!("{CLE}\\{id}"))?;
            let place = k.get_dword("Place")? as usize;
            if place >= MAX {
                return None;
            }
            let vivante = entree(&id);
            let etat = if vivante.is_none() {
                EtatMicro::Debranche
            } else if !module_en_place(&id) || !dll_installee().exists() || !lien::chemin(&id).exists() {
                EtatMicro::Efface
            } else if k.get_dword("Version") != Some(lien::VERSION) {
                EtatMicro::Ancien
            } else {
                EtatMicro::Pret
            };
            let (nom, carte) = match vivante {
                Some(e) => (e.nom, e.carte),
                None => (k.get_string(Some("Nom")).unwrap_or_default(), String::new()),
            };
            Some(Micro { place, id: id.to_lowercase(), nom, carte, etat })
        })
        .collect();
    v.sort_by_key(|m| m.place);
    v
}

// ───────────────────────── Demande (sans droits) ─────────────────────────

impl Demande {
    pub fn arguments(&self) -> Vec<String> {
        let mut v = vec![ARGUMENT.to_string()];
        match self {
            Demande::Installer { id, nom } => {
                v.extend(["installer".into(), id.clone()]);
                v.extend(nom.as_deref().map(nom_propre).filter(|n| !n.is_empty()));
            }
            Demande::Retirer { id } => v.extend(["retirer".into(), id.clone()]),
            Demande::ToutRetirer => v.push("tout-retirer".into()),
        }
        v
    }

    /// Relit les arguments qui suivent [`ARGUMENT`].
    pub fn lire(args: &[String]) -> Option<Demande> {
        let id = |i: usize| args.get(i).and_then(|s| Guid::parse(s)).map(|g| g.to_string().to_lowercase());
        match args.first()?.as_str() {
            "installer" => Some(Demande::Installer { id: id(1)?, nom: args.get(2).map(|n| nom_propre(n)).filter(|n| !n.is_empty()) }),
            "retirer" => Some(Demande::Retirer { id: id(1)? }),
            "tout-retirer" => Some(Demande::ToutRetirer),
            _ => None,
        }
    }
}

/// Relance ce programme en administrateur pour faire le travail, et attend la fin (à appeler hors du
/// thread de l'interface). Windows affiche sa fenêtre de confirmation.
pub fn demander(d: &Demande) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (verbe, fichier) = (wide("runas"), wide(&exe.to_string_lossy()));
    let params = wide(&d.arguments().iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(" "));
    unsafe {
        let mut i: SHELLEXECUTEINFOW = std::mem::zeroed();
        i.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        i.fMask = SEE_MASK_NOCLOSEPROCESS;
        i.lpVerb = verbe.as_ptr();
        i.lpFile = fichier.as_ptr();
        i.lpParameters = params.as_ptr();
        if ShellExecuteExW(&mut i) == 0 {
            return Err(match GetLastError() {
                ERROR_CANCELLED => "demande refusée, rien n'a changé".into(),
                e => format!("Windows n'a pas pu lancer l'installation (code {e})"),
            });
        }
        WaitForSingleObject(i.hProcess, INFINITE);
        let mut code = 1u32;
        GetExitCodeProcess(i.hProcess, &mut code);
        CloseHandle(i.hProcess);
        if code == 0 {
            return Ok(());
        }
    }
    Err(std::fs::read_to_string(fichier_erreur()).unwrap_or_else(|_| "l'installation n'a pas abouti".into()))
}

fn fichier_erreur() -> PathBuf {
    lien::dossier().join("erreur.txt")
}

// ───────────────────────── Travail (administrateur) ─────────────────────────

/// Exécute une demande ; renvoie le code de sortie du programme.
pub fn executer(args: &[String]) -> i32 {
    let _ = std::fs::remove_file(fichier_erreur());
    let r = match Demande::lire(args) {
        Some(Demande::Installer { id, nom }) => installer(&id, nom.as_deref()),
        Some(Demande::Retirer { id }) => retirer(&[id]),
        Some(Demande::ToutRetirer) => retirer(&micros().into_iter().map(|m| m.id).collect::<Vec<_>>()),
        None => Err("demande inconnue".into()),
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            noter(&format!("échec : {e}"));
            let _ = std::fs::write(fichier_erreur(), &e);
            1
        }
    }
}

// Les deux dossiers suivants sont demandés à Windows, jamais aux variables d'environnement : un
// programme sans droits peut les changer, et ferait alors lancer ou charger ses fichiers à lui.

#[cfg(test)]
static FAUX_PROGRAMMES: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

fn dossier_programme() -> PathBuf {
    #[cfg(test)]
    if let Some(d) = FAUX_PROGRAMMES.lock().unwrap().as_ref() {
        return d.join("Gaudio Rack Live");
    }
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFilesX64, SHGetKnownFolderPath};
    let mut base = PathBuf::from(r"C:\Program Files");
    // SAFETY : Windows rend un texte terminé par un zéro, à libérer dans tous les cas.
    unsafe {
        let mut p = std::ptr::null_mut();
        if SHGetKnownFolderPath(&FOLDERID_ProgramFilesX64, 0, std::ptr::null_mut(), &mut p) == 0 {
            let n = (0..).take_while(|i| *p.add(*i) != 0).count();
            base = PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
        }
        CoTaskMemFree(p as *const _);
    }
    base.join("Gaudio Rack Live")
}

fn dossier_systeme() -> PathBuf {
    let mut b = [0u16; 260];
    // SAFETY : `b` est donné avec sa taille ; zéro ou une taille plus grande veut dire « échec ».
    let n = unsafe { windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(b.as_mut_ptr(), b.len() as u32) } as usize;
    match b.get(..n) {
        Some(t) if n > 0 => PathBuf::from(String::from_utf16_lossy(t)),
        _ => PathBuf::from(r"C:\Windows\System32"),
    }
}

/// La DLL va dans « Program Files » : le service audio la charge, un simple utilisateur ne doit pas pouvoir la changer.
fn dll_installee() -> PathBuf {
    dossier_programme().join(DLL)
}

/// Copie la DLL livrée à côté de l'exe. Si Windows utilise l'ancienne, elle est renommée puis effacée plus tard.
fn poser_dll() -> Result<PathBuf, String> {
    let source = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(DLL);
    let dest = dll_installee();
    let neuf = std::fs::read(&source).map_err(|e| format!("{DLL} introuvable à côté de Gaudio Rack Live : {e}"))?;
    if std::fs::read(&dest).is_ok_and(|v| v == neuf) {
        return Ok(dest);
    }
    let dossier = dossier_programme();
    let erreur = |e: std::io::Error| format!("{} : {e}", dossier.display());
    std::fs::create_dir_all(&dossier).map_err(erreur)?;
    balayer_anciennes();
    if dest.exists() {
        let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        std::fs::rename(&dest, dossier.join(format!("ancien-{s}.dll"))).map_err(erreur)?;
    }
    std::fs::write(&dest, neuf).map_err(erreur)?;
    Ok(dest)
}

fn balayer_anciennes() {
    for e in std::fs::read_dir(dossier_programme()).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with("ancien-") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Dossier des liaisons : l'utilisateur connecté et le service audio y écrivent, les autres comptes n'y lisent rien
/// (le son du micro y passe).
fn preparer_dossier() -> Result<(), String> {
    let d = lien::dossier();
    let parent = d.parent().unwrap_or(&d).to_path_buf();
    for p in [&parent, &d] {
        // Un lien posé là d'avance enverrait nos droits ailleurs : refusé.
        if std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!("{} est un lien vers un autre dossier", p.display()));
        }
    }
    std::fs::create_dir_all(&d).map_err(|e| format!("{} : {e}", d.display()))?;
    // Système, administrateurs, utilisateur en session (INTERACTIVE), SERVICE LOCAL (compte du moteur audio).
    let s = commande("icacls")
        .arg(&d)
        .args([
            "/inheritance:r",
            "/grant:r",
            "*S-1-5-18:(OI)(CI)F",
            "*S-1-5-32-544:(OI)(CI)F",
            "*S-1-5-4:(OI)(CI)M",
            "*S-1-5-19:(OI)(CI)M",
            "/Q",
        ])
        .output()
        .map_err(|e| format!("icacls : {e}"))?;
    if s.status.success() {
        Ok(())
    } else {
        Err(format!("droits du dossier {} : {}", d.display(), String::from_utf8_lossy(&s.stderr).trim()))
    }
}

/// Outil de Windows, par son chemin complet et sans fenêtre noire.
fn commande(nom: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let sys = dossier_systeme();
    let exe = if nom == "powershell" { sys.join(r"WindowsPowerShell\v1.0\powershell.exe") } else { sys.join(format!("{nom}.exe")) };
    let mut c = std::process::Command::new(exe);
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

fn declarer_module(dll: &Path) -> Result<(), String> {
    let id = CLSID_MODULE.to_string();
    let e = refus("déclaration du module");
    let base = format!("SOFTWARE\\Classes\\CLSID\\{id}");
    let k = RegKey::create(HKEY_LOCAL_MACHINE, &base).map_err(&e)?;
    k.set_string(None, "Gaudio Rack Live (Micro Windows)").map_err(&e)?;
    let k = RegKey::create(HKEY_LOCAL_MACHINE, &format!("{base}\\InprocServer32")).map_err(&e)?;
    k.set_string(None, &dll.to_string_lossy()).map_err(&e)?;
    k.set_string(Some("ThreadingModel"), "Both").map_err(&e)?;
    let a = RegKey::create(HKEY_LOCAL_MACHINE, &format!("SOFTWARE\\Classes\\AudioEngine\\AudioProcessingObjects\\{id}")).map_err(&e)?;
    a.set_string(Some("FriendlyName"), "Gaudio Rack Live").map_err(&e)?;
    a.set_string(Some("Copyright"), "Gaudio, GPL-3.0").map_err(&e)?;
    for (nom, v) in [
        ("MajorVersion", 1),
        ("MinorVersion", 0),
        ("Flags", crate::apo::APO_FLAGS),
        ("MinInputConnections", 1),
        ("MaxInputConnections", 1),
        ("MinOutputConnections", 1),
        ("MaxOutputConnections", 1),
        ("MaxInstances", u32::MAX),
        ("NumAPOInterfaces", 1),
    ] {
        a.set_dword(nom, v).map_err(&e)?;
    }
    a.set_string(Some("APOInterface0"), &crate::apo::IID_IAUDIOPROCESSINGOBJECT.to_string()).map_err(&e)
}

fn installer(id: &str, nom: Option<&str>) -> Result<(), String> {
    let e = entree(id).ok_or("cette entrée Windows est absente ou débranchée")?;
    let deja = micros();
    let place = match deja.iter().find(|m| m.id == id) {
        Some(m) => m.place,
        None => (0..MAX).find(|p| deja.iter().all(|m| m.place != *p)).ok_or(format!("{MAX} Micros Windows au maximum"))?,
    };
    preparer_dossier()?;
    Lien::creer(&lien::chemin(id)).map_err(|x| format!("liaison audio : {x}"))?;
    declarer_module(&poser_dll()?)?;

    let s = refus("sauvegarde");
    let r = refus("réglages de l'entrée");
    let chemin_fx = format!("{CAPTURE}\\{id}\\FxProperties");
    // Certains micros n'ont aucun effet déclaré : la clé est alors à créer.
    let fx = RegKey::open_values_rw(HKEY_LOCAL_MACHINE, &chemin_fx).or_else(|_| RegKey::create(HKEY_LOCAL_MACHINE, &chemin_fx)).map_err(&r)?;
    let k = RegKey::create(HKEY_LOCAL_MACHINE, &format!("{CLE}\\{id}")).map_err(&s)?;
    let copie = RegKey::create(HKEY_LOCAL_MACHINE, &format!("{CLE}\\{id}\\Origine")).map_err(&s)?;
    // Valeurs d'origine : prises quand notre module n'est pas en place. Après une mise à jour du pilote,
    // ce sont donc les nouvelles valeurs qui seront remises au retrait, pas les anciennes.
    if !module_declare(&fx) {
        for v in TOUCHEES {
            match fx.get_raw(v) {
                Some((ty, d)) => copie.set_raw(v, ty, &d).map_err(&s)?,
                None => copie.set_string(Some(v), "-").map_err(&s)?,
            }
        }
    }
    if copie.get_string(Some("Nom")).is_none() {
        copie.set_string(Some("Nom"), &e.nom).map_err(&s)?;
    }
    // Réparation sans nom précisé : on remet celui que portait le micro, si la mise à jour l'a effacé.
    let ancien = k.get_string(Some("Nom")).filter(|_| nom.is_none() && copie.get_string(Some("Nom")).as_ref() == Some(&e.nom));
    let affiche = nom.or(ancien.as_deref()).unwrap_or(&e.nom);
    k.set_dword("Place", place as u32).map_err(&s)?;
    k.set_string(Some("Nom"), affiche).map_err(&s)?;

    let nous = CLSID_MODULE.to_string();
    match fx.get_raw(EFX_LISTE) {
        Some((REG_TYPE_MULTI_SZ, d)) => {
            // En dernier : ce que nous rendons n'est plus retouché ensuite.
            let mut l: Vec<String> = textes(&d).into_iter().filter(|x| !x.eq_ignore_ascii_case(&nous)).collect();
            l.push(nous);
            fx.set_multi_sz(EFX_LISTE, &l.iter().map(String::as_str).collect::<Vec<_>>()).map_err(&r)?;
        }
        _ => fx.set_string(Some(EFX), &nous).map_err(&r)?,
    }
    fx.set_multi_sz(EFX_MODES, &[MODE_DEFAUT]).map_err(&r)?;
    // Les « améliorations audio » de l'entrée doivent être actives pour que Windows charge le module.
    fx.set_dword(SANS_EFFETS, 0).map_err(&r)?;
    if affiche != e.nom {
        renommer(id, affiche)?;
    }
    // Écrite en dernier : une installation interrompue se voit comme « à mettre à jour ».
    k.set_dword("Version", lien::VERSION).map_err(&s)?;
    noter(&format!("installé sur « {} » ({id}), place {}", e.nom, place + 1));
    relancer_service_audio()
}

fn renommer(id: &str, nom: &str) -> Result<(), String> {
    RegKey::open_values_rw(HKEY_LOCAL_MACHINE, &format!("{CAPTURE}\\{id}\\Properties"))
        .and_then(|p| p.set_string(Some(NOM), nom))
        .map_err(refus("nom de l'entrée"))
}

/// Remet les entrées dans leur état d'origine ; retire aussi le module quand plus rien ne s'en sert.
fn retirer(ids: &[String]) -> Result<(), String> {
    let r = refus("réglages de l'entrée");
    for id in ids {
        let copie = RegKey::open(HKEY_LOCAL_MACHINE, &format!("{CLE}\\{id}\\Origine"));
        if let Ok(fx) = RegKey::open_values_rw(HKEY_LOCAL_MACHINE, &format!("{CAPTURE}\\{id}\\FxProperties")) {
            // Module déjà effacé par une mise à jour : les valeurs en place sont les bonnes.
            if module_declare(&fx) {
                for v in TOUCHEES {
                    match copie.as_ref().and_then(|c| c.get_raw(v)) {
                        Some((REG_TYPE_SZ, d)) if textes(&d) == ["-"] => fx.delete_value(v).map_err(&r)?,
                        Some((ty, d)) => fx.set_raw(v, ty, &d).map_err(&r)?,
                        None if v == EFX || v == EFX_MODES => fx.delete_value(v).map_err(&r)?,
                        None => {}
                    }
                }
            }
        }
        if let Some(nom) = copie.as_ref().and_then(|c| c.get_string(Some("Nom"))) {
            let pose = RegKey::open(HKEY_LOCAL_MACHINE, &format!("{CLE}\\{id}")).and_then(|k| k.get_string(Some("Nom")));
            let actuel = RegKey::open(HKEY_LOCAL_MACHINE, &format!("{CAPTURE}\\{id}\\Properties")).and_then(|p| p.get_string(Some(NOM)));
            // Renommée entre-temps par l'utilisateur : on garde son choix.
            if actuel.is_some() && actuel == pose && actuel.as_ref() != Some(&nom) {
                renommer(id, &nom)?;
            }
        }
        drop(copie);
        delete_tree(HKEY_LOCAL_MACHINE, &format!("{CLE}\\{id}"));
        noter(&format!("retiré de {id}"));
    }
    let reste = !micros().is_empty();
    if !reste {
        let id = CLSID_MODULE.to_string();
        delete_tree(HKEY_LOCAL_MACHINE, CLE);
        delete_tree(HKEY_LOCAL_MACHINE, &format!("SOFTWARE\\Classes\\CLSID\\{id}"));
        delete_tree(HKEY_LOCAL_MACHINE, &format!("SOFTWARE\\Classes\\AudioEngine\\AudioProcessingObjects\\{id}"));
    }
    relancer_service_audio()?;
    // Le service relancé ne tient plus ni la DLL ni les liaisons. Rack Live peut encore les tenir : sans gravité.
    for id in ids {
        let _ = std::fs::remove_file(lien::chemin(id));
        let _ = std::fs::remove_file(lien::chemin(id).with_extension("verrou"));
    }
    if !reste {
        let _ = std::fs::remove_file(dll_installee());
        balayer_anciennes();
        let _ = std::fs::remove_dir(dossier_programme()); // seulement s'il est vide
    }
    Ok(())
}

/// Windows ne relit les effets d'une entrée qu'au démarrage de son service audio (environ une seconde de coupure).
fn relancer_service_audio() -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    let s = commande("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", "Restart-Service -Name Audiosrv -Force -ErrorAction Stop"])
        .output()
        .map_err(|e| format!("redémarrage du son de Windows : {e}"))?;
    if s.status.success() {
        Ok(())
    } else {
        Err("le son de Windows n'a pas redémarré : redémarre l'ordinateur pour terminer".into())
    }
}

fn textes(b: &[u8]) -> Vec<String> {
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    u.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "{aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee}";

    #[test]
    fn la_demande_fait_l_aller_retour() {
        for d in [
            Demande::Installer { id: ID.into(), nom: Some("Gaudio Rack Live".into()) },
            Demande::Installer { id: ID.into(), nom: None },
            Demande::Retirer { id: ID.into() },
            Demande::ToutRetirer,
        ] {
            assert_eq!(Demande::lire(&d.arguments()[1..]), Some(d));
        }
    }

    #[test]
    fn rien_de_douteux_ne_passe_en_administrateur() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(Demande::lire(&a(&["installer", "..\\..\\autre"])), None);
        assert_eq!(Demande::lire(&a(&["effacer", ID])), None);
        assert_eq!(Demande::lire(&[]), None);
        assert_eq!(nom_propre("  Voix\" \\ du chant\n "), "Voix  du chant");
        assert_eq!(nom_propre(&"é".repeat(200)).chars().count(), 48);
    }

    /// Un compte change ses variables d'environnement sans aucun droit : l'administrateur ne s'y fie pas.
    #[test]
    fn les_dossiers_de_windows_ne_viennent_pas_de_l_environnement() {
        let _seul = crate::UN_PAR_UN.lock().unwrap_or_else(|e| e.into_inner());
        let dossiers = || format!("{}|{}", commande("icacls").get_program().to_string_lossy(), dll_installee().display()).to_lowercase();
        if let Ok(attendu) = std::env::var("ESSAI_DOSSIERS") {
            assert_eq!(dossiers(), attendu);
            return;
        }
        let s = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("les_dossiers_de_windows")
            .env("ESSAI_DOSSIERS", dossiers())
            .env("SystemRoot", r"C:\Piege")
            .env("ProgramW6432", r"C:\Piege")
            .env("ProgramFiles", r"C:\Piege")
            .output()
            .unwrap();
        assert!(s.status.success(), "{}", String::from_utf8_lossy(&s.stdout));
    }

    #[test]
    fn listes_du_registre() {
        let d: Vec<u8> = "{A}\0{B}\0\0".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        assert_eq!(textes(&d), ["{A}", "{B}"]);
    }

    // ── Faux registre Windows : HKLM est détourné vers une clé d'essai de l'utilisateur ──

    use windows_sys::Win32::System::Registry::RegOverridePredefKey;
    const HKCU: isize = 0x8000_0001u32 as i32 as isize;

    /// Tout le contenu d'une clé, pour comparer avant et après.
    fn contenu(chemin: &str) -> Vec<(String, u32, Vec<u8>)> {
        use windows_sys::Win32::System::Registry::*;
        let mut v = Vec::new();
        unsafe {
            let mut h = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE as _, wide(chemin).as_ptr(), 0, KEY_READ, &mut h) != 0 {
                return v;
            }
            for i in 0.. {
                let (mut n, mut ln, mut d, mut ld, mut ty) = ([0u16; 256], 256u32, [0u8; 4096], 4096u32, 0u32);
                if RegEnumValueW(h, i, n.as_mut_ptr(), &mut ln, std::ptr::null(), &mut ty, d.as_mut_ptr(), &mut ld) != 0 {
                    break;
                }
                v.push((String::from_utf16_lossy(&n[..ln as usize]), ty, d[..ld as usize].to_vec()));
            }
            RegCloseKey(h);
        }
        v.sort();
        v
    }

    struct FauxWindows {
        cle: String,
        dossier: PathBuf,
        dll_posee: Option<PathBuf>,
        _vraie: RegKey,
    }
    impl FauxWindows {
        fn nouveau() -> FauxWindows {
            let cle = format!("Software\\GaudioEssai{}", std::process::id());
            let dossier = std::env::temp_dir().join(format!("gaudio-micro-inst-{}", std::process::id()));
            std::env::set_var("ProgramData", dossier.join("donnees"));
            *FAUX_PROGRAMMES.lock().unwrap() = Some(dossier.join("programmes"));
            let source = std::env::current_exe().unwrap().with_file_name(DLL);
            let dll_posee = (!source.exists()).then(|| {
                std::fs::write(&source, b"essai").unwrap();
                source
            });
            let k = RegKey::create(HKCU, &cle).unwrap();
            assert_eq!(unsafe { RegOverridePredefKey(HKEY_LOCAL_MACHINE as _, k.brute() as _) }, 0);
            FauxWindows { cle, dossier, dll_posee, _vraie: k }
        }
        fn entree(&self, id: &str, nom: &str) -> (String, String) {
            let base = format!("{CAPTURE}\\{id}");
            RegKey::create(HKEY_LOCAL_MACHINE, &base).unwrap().set_dword("DeviceState", 1).unwrap();
            let p = RegKey::create(HKEY_LOCAL_MACHINE, &format!("{base}\\Properties")).unwrap();
            p.set_string(Some(NOM), nom).unwrap();
            p.set_string(Some(NOM_CARTE), "Carte d'essai").unwrap();
            (format!("{base}\\Properties"), format!("{base}\\FxProperties"))
        }
    }
    impl Drop for FauxWindows {
        fn drop(&mut self) {
            unsafe { RegOverridePredefKey(HKEY_LOCAL_MACHINE as _, std::ptr::null_mut()) };
            *FAUX_PROGRAMMES.lock().unwrap() = None;
            delete_tree(HKCU, &self.cle);
            let _ = std::fs::remove_dir_all(&self.dossier);
            if let Some(d) = &self.dll_posee {
                let _ = std::fs::remove_file(d);
            }
        }
    }

    /// Poser puis retirer doit rendre chaque entrée à l'identique, valeur par valeur.
    #[test]
    fn installer_puis_retirer_rend_tout_a_l_identique() {
        let _seul = crate::UN_PAR_UN.lock().unwrap_or_else(|e| e.into_inner());
        let w = FauxWindows::nouveau();
        let ids = [ID, "{00000000-0000-0000-0000-00000000000a}", "{00000000-0000-0000-0000-00000000000b}"];
        // Comme l'Orion (effets coupés), pilote récent avec liste d'effets, micro sans aucun effet déclaré.
        let a = w.entree(ids[0], "Recording 7/8");
        RegKey::create(HKEY_LOCAL_MACHINE, &a.1).unwrap().set_dword(SANS_EFFETS, 1).unwrap();
        let b = w.entree(ids[1], "Micro USB");
        let fx = RegKey::create(HKEY_LOCAL_MACHINE, &b.1).unwrap();
        fx.set_multi_sz(EFX_LISTE, &["{11111111-0000-0000-0000-000000000000}"]).unwrap();
        fx.set_multi_sz(EFX_MODES, &["{22222222-0000-0000-0000-000000000000}"]).unwrap();
        fx.set_string(Some(EFX), "{33333333-0000-0000-0000-000000000000}").unwrap();
        let c = w.entree(ids[2], "Casque");
        let tout = || [&a.0, &a.1, &b.0, &b.1, &c.0, &c.1].map(|p| contenu(p));
        let avant = tout();
        assert_eq!(entrees().len(), 3);
        assert!(micros().is_empty());

        let ok = |d: Demande| assert_eq!(executer(&d.arguments()[1..]), 0, "{:?}", std::fs::read_to_string(fichier_erreur()));
        ok(Demande::Installer { id: ids[0].into(), nom: Some("Gaudio Rack Live".into()) });
        ok(Demande::Installer { id: ids[1].into(), nom: None });
        ok(Demande::Installer { id: ids[2].into(), nom: Some("Stream".into()) });
        let m = micros();
        assert_eq!(m.iter().map(|m| (m.place, m.nom.as_str(), m.etat)).collect::<Vec<_>>(), [
            (0, "Gaudio Rack Live", EtatMicro::Pret),
            (1, "Micro USB", EtatMicro::Pret),
            (2, "Stream", EtatMicro::Pret)
        ]);
        let liste = RegKey::open(HKEY_LOCAL_MACHINE, &b.1).unwrap().get_raw(EFX_LISTE).unwrap().1;
        assert_eq!(textes(&liste), ["{11111111-0000-0000-0000-000000000000}".to_string(), CLSID_MODULE.to_string()], "l'effet du pilote reste en place");
        assert!(dll_installee().exists() && Lien::ouvrir(&lien::chemin(ids[0])).is_ok());
        // Installer deux fois ne perd pas les valeurs d'origine.
        ok(Demande::Installer { id: ids[0].into(), nom: None });
        assert_eq!(micros()[0].nom, "Gaudio Rack Live");

        // Le pilote est mis à jour : effets et nom remis à neuf. On répare, la place et le nom reviennent.
        RegKey::create(HKEY_LOCAL_MACHINE, &a.1).unwrap().delete_value(EFX).unwrap();
        RegKey::create(HKEY_LOCAL_MACHINE, &a.1).unwrap().delete_value(EFX_MODES).unwrap();
        RegKey::create(HKEY_LOCAL_MACHINE, &a.1).unwrap().set_dword(SANS_EFFETS, 1).unwrap();
        renommer(ids[0], "Recording 7/8").unwrap();
        assert_eq!(micros()[0].etat, EtatMicro::Efface);
        ok(Demande::Installer { id: ids[0].into(), nom: None });
        assert_eq!((micros()[0].etat, micros()[0].place, micros()[0].nom.clone()), (EtatMicro::Pret, 0, "Gaudio Rack Live".to_string()));

        ok(Demande::Retirer { id: ids[1].into() });
        assert_eq!(micros().len(), 2);
        assert!(dll_installee().exists(), "les autres s'en servent encore");
        ok(Demande::ToutRetirer);
        assert_eq!(tout(), avant, "chaque valeur est revenue");
        assert!(RegKey::open(HKEY_LOCAL_MACHINE, CLE).is_none() && !dll_installee().exists() && !lien::chemin(ids[0]).exists());
        assert!(RegKey::open(HKEY_LOCAL_MACHINE, &format!("SOFTWARE\\Classes\\CLSID\\{CLSID_MODULE}")).is_none());
        // Entrée inconnue : refus, sans rien écrire.
        assert_eq!(executer(&["installer".into(), "{00000000-0000-0000-0000-0000000000ff}".into()]), 1);
        assert_eq!(tout(), avant);
    }

    /// Lecture seule : ne doit pas échouer, quel que soit l'ordinateur.
    #[test]
    fn lecture_des_entrees_de_ce_pc() {
        let _seul = crate::UN_PAR_UN.lock().unwrap_or_else(|e| e.into_inner());
        for e in entrees() {
            println!("{} | {} | {}", e.id, e.nom, e.carte);
            assert!(Guid::parse(&e.id).is_some());
        }
        println!("{:?}", micros());
    }
}
