//! Recherche des plugins VST3 installés.
//!
//! Trois étages, du plus rapide au plus sûr :
//! 1. `Contents/Resources/moduleinfo.json` (plugins récents) : lu directement,
//!    sans charger le plugin.
//! 2. Sinon, des processus d'analyse (`racklive --scan-worker`) chargent les
//!    plugins à notre place. Plusieurs tournent en parallèle et chacun en
//!    analyse des dizaines d'affilée. Un plugin qui plante ou bloque ne tue
//!    que son processus d'analyse, jamais l'application.
//! 3. Les plugins trop lents sont réessayés une fois à la fin, seuls, avec un
//!    délai long (un gros shell comme celui de Waves peut être lent au premier
//!    chargement).

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::module::{self, ClassEntry};
use super::AUDIO_MODULE_CLASS;

/// Délai normal par plugin, puis délai de la seconde chance.
const TIMEOUT: Duration = Duration::from_secs(60);
const RETRY_TIMEOUT: Duration = Duration::from_secs(180);
/// Un processus d'analyse est remplacé après ce nombre de plugins (mémoire bornée).
const WORKER_RECYCLE: usize = 48;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CachedModule {
    pub mtime: u64,
    pub classes: Vec<ClassEntry>,
    pub error: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct PluginCache {
    pub modules: HashMap<PathBuf, CachedModule>,
}

impl PluginCache {
    pub fn all_classes(&self) -> Vec<ClassEntry> {
        let mut v: Vec<ClassEntry> = self.modules.values().flat_map(|m| m.classes.iter().cloned()).collect();
        v.sort_by_cached_key(|c| (c.vendor.to_lowercase(), c.name.to_lowercase()));
        v
    }

    pub fn failures(&self) -> Vec<(PathBuf, String)> {
        let mut v: Vec<_> = self
            .modules
            .iter()
            .filter_map(|(p, m)| m.error.as_ref().map(|e| (p.clone(), e.clone())))
            .collect();
        v.sort();
        v
    }
}

/// Pourquoi un fichier est ignoré, dit simplement ; le détail technique reste dans l'analyse.
pub fn plain_reason(why: &str) -> String {
    let has = |t: &str| why.contains(t);
    let t = if has("planté") {
        "Il plante dès qu'on l'ouvre : réinstalle-le, ou mets-le à jour"
    } else if has("os error 193") {
        "Il est en 32 bits : il faut sa version 64 bits"
    } else if has("os error 126") || has("os error 127") {
        "Il manque un composant dont il a besoin : réinstalle-le"
    } else if has("GetPluginFactory") {
        "Ce n'est pas un plugin VST3"
    } else if has("aucun binaire") {
        "Pas de version pour cet ordinateur dans ce fichier"
    } else if has("LoadLibrary") || has("dlopen") || has("ModuleEntry") || has("fabrique") || has("chargement de") {
        "Il ne s'ouvre pas : réinstalle-le, ou mets-le à jour"
    } else if let Some(s) = why.strip_prefix("délai dépassé (") {
        return format!("Il n'a pas répondu en {} : il attend peut-être sa licence. Ouvre-le une fois dans un autre logiciel, puis TOUT RÉANALYSER", s.trim_end_matches(')'));
    } else {
        why
    };
    t.to_string()
}

/// Dossiers VST3 standards du système, plus ceux ajoutés par l'utilisateur.
pub fn search_paths(extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut v = Vec::new();
    #[cfg(windows)]
    {
        match std::env::var("CommonProgramFiles") {
            Ok(cpf) => v.push(PathBuf::from(cpf).join("VST3")),
            Err(_) => v.push(PathBuf::from(r"C:\Program Files\Common Files\VST3")),
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            v.push(PathBuf::from(local).join("Programs").join("Common").join("VST3"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        v.push(PathBuf::from("/Library/Audio/Plug-Ins/VST3"));
        if let Some(h) = dirs::home_dir() {
            v.push(h.join("Library/Audio/Plug-Ins/VST3"));
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(h) = dirs::home_dir() {
            v.push(h.join(".vst3"));
        }
        v.push(PathBuf::from("/usr/lib/vst3"));
        v.push(PathBuf::from("/usr/local/lib/vst3"));
    }
    v.extend(extra.iter().cloned());
    v
}

/// Liste tous les bundles .vst3 sous les dossiers donnés.
pub fn find_bundles(roots: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > 8 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("vst3")) {
                out.push(p);
            } else if e.file_type().is_ok_and(|t| t.is_dir()) {
                walk(&p, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for r in roots {
        walk(r, 0, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

pub fn mtime(p: &Path) -> u64 {
    let bin = module::binary_path(p).unwrap_or_else(|_| p.to_path_buf());
    std::fs::metadata(&bin)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Étage 1 : moduleinfo.json
// ---------------------------------------------------------------------------

/// Retire les virgules finales et les commentaires `//` (moduleinfo est du JSON5 léger).
fn relax_json(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let (mut i, mut in_str, mut esc) = (0, false, false);
    while i < b.len() {
        let c = b[i];
        if in_str {
            out.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                out.push(c);
            }
            '/' if b.get(i + 1) == Some(&'/') => {
                while i < b.len() && b[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            ',' => {
                let mut j = i + 1;
                while j < b.len() && b[j].is_whitespace() {
                    j += 1;
                }
                if !matches!(b.get(j), Some('}') | Some(']')) {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

/// Lit les classes depuis moduleinfo.json, sans charger le plugin.
pub fn from_moduleinfo(bundle: &Path) -> Option<Vec<ClassEntry>> {
    if !bundle.is_dir() {
        return None;
    }
    let text = std::fs::read_to_string(bundle.join("Contents").join("Resources").join("moduleinfo.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&relax_json(&text)).ok()?;
    let factory_vendor = v["Factory Info"]["Vendor"].as_str().unwrap_or("").to_string();
    let mut out = Vec::new();
    for c in v["Classes"].as_array()? {
        if c["Category"].as_str() != Some(AUDIO_MODULE_CLASS) {
            continue;
        }
        let cid: String = c["CID"].as_str()?.chars().filter(|ch| ch.is_ascii_hexdigit()).collect();
        if cid.len() != 32 {
            return None;
        }
        let sub = match &c["Sub Categories"] {
            serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("|"),
            serde_json::Value::String(s) => s.clone(),
            _ => String::new(),
        };
        let vendor = c["Vendor"].as_str().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| factory_vendor.clone());
        out.push(ClassEntry {
            path: bundle.to_path_buf(),
            cid: cid.to_uppercase(),
            name: c["Name"].as_str()?.to_string(),
            vendor,
            category: AUDIO_MODULE_CLASS.to_string(),
            sub_categories: sub,
            version: c["Version"].as_str().unwrap_or("").to_string(),
        });
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Étage 2 : processus d'analyse
// ---------------------------------------------------------------------------

const OK_TAG: &str = "RL_OK\t";
const ERR_TAG: &str = "RL_ERR\t";

/// Boucle du processus d'analyse : un chemin par ligne sur stdin, une
/// réponse par ligne sur stdout. Se termine quand stdin est fermé.
pub fn worker_main() -> i32 {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Com::CoInitializeEx(std::ptr::null(), 2);
    }
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(path) = line else { break };
        let path = path.trim();
        if path.is_empty() {
            continue;
        }
        let reply = match module::load(Path::new(path)) {
            Ok(m) => format!("{OK_TAG}{}", serde_json::to_string(&m.classes()).unwrap_or_else(|_| "[]".into())),
            Err(e) => format!("{ERR_TAG}{}", format!("{e:#}").replace(['\n', '\r'], " ")),
        };
        // Le saut de ligne initial isole notre réponse d'un éventuel texte
        // affiché par le plugin lui-même.
        let mut out = std::io::stdout().lock();
        if writeln!(out, "\n{reply}").and_then(|_| out.flush()).is_err() {
            break;
        }
    }
    // Sortie immédiate : certains plugins plantent en se déchargeant.
    std::process::exit(0);
}

struct Worker {
    child: Child,
    stdin: ChildStdin,
    replies: Receiver<Result<Vec<ClassEntry>, String>>,
    used: usize,
}

impl Worker {
    fn spawn() -> std::io::Result<Worker> {
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.arg("--scan-worker").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let msg = if let Some(j) = line.strip_prefix(OK_TAG) {
                    serde_json::from_str(j).map_err(|e| format!("réponse illisible : {e}"))
                } else if let Some(e) = line.strip_prefix(ERR_TAG) {
                    Err(e.to_string())
                } else {
                    continue; // texte affiché par un plugin
                };
                if tx.send(msg).is_err() {
                    break;
                }
            }
        });
        Ok(Worker { child, stdin, replies: rx, used: 0 })
    }

    /// Analyse un plugin. `Err(None)` signifie que le processus est perdu
    /// (plantage ou délai) et doit être remplacé.
    fn scan(&mut self, path: &Path, timeout: Duration, cancel: &AtomicBool) -> Result<Vec<ClassEntry>, (String, bool)> {
        self.used += 1;
        if writeln!(self.stdin, "{}", path.display()).and_then(|_| self.stdin.flush()).is_err() {
            return Err(("le processus d'analyse s'est arrêté".into(), false));
        }
        // Attente par petites tranches pour réagir tout de suite à « Arrêter ».
        let start = std::time::Instant::now();
        loop {
            match self.replies.recv_timeout(Duration::from_millis(100)) {
                Ok(Ok(classes)) => return Ok(classes),
                Ok(Err(e)) => return Err((e, false)),
                Err(RecvTimeoutError::Timeout) => {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(("analyse arrêtée".into(), true));
                    }
                    if start.elapsed() >= timeout {
                        return Err((format!("délai dépassé ({} s)", timeout.as_secs()), true));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let code = self.child.wait().ok().and_then(|s| s.code());
                    return Err((format!("le plugin a planté pendant l'analyse (code {code:?})"), false));
                }
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Fin propre si possible, sinon arrêt forcé ; on récupère toujours le processus.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub enum ScanEvent {
    Progress { done: usize, total: usize, current: String },
    Module(PathBuf, CachedModule),
    Done(PluginCache),
}

/// Permet d'arrêter une analyse en cours.
#[derive(Clone, Default)]
pub struct ScanControl {
    pub cancel: Arc<AtomicBool>,
}

fn worker_count() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4)
}

/// Analyse une liste de plugins avec plusieurs processus en parallèle.
/// Renvoie les chemins abandonnés pour délai dépassé.
fn run_pool(
    paths: Vec<PathBuf>,
    workers: usize,
    timeout: Duration,
    ctl: &ScanControl,
    done: &Arc<AtomicUsize>,
    total: usize,
    tx: &Sender<ScanEvent>,
    wake: &Arc<dyn Fn() + Send + Sync>,
) -> Vec<PathBuf> {
    let queue = Arc::new(Mutex::new(VecDeque::from(paths)));
    let timed_out = Arc::new(Mutex::new(Vec::new()));
    let handles: Vec<_> = (0..workers)
        .map(|_| {
            let (queue, timed_out, ctl, done, tx, wake) =
                (queue.clone(), timed_out.clone(), ctl.clone(), done.clone(), tx.clone(), wake.clone());
            std::thread::spawn(move || {
                let mut worker: Option<Worker> = None;
                loop {
                    if ctl.cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let Some(path) = queue.lock().unwrap().pop_front() else { break };
                    let name = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                    let _ = tx.send(ScanEvent::Progress { done: done.load(Ordering::Relaxed), total, current: name });
                    wake();

                    if worker.as_ref().is_some_and(|w| w.used >= WORKER_RECYCLE) {
                        worker = None;
                    }
                    if worker.is_none() {
                        worker = Worker::spawn().ok();
                    }
                    let mt = mtime(&path);
                    let result = match worker.as_mut() {
                        Some(w) => w.scan(&path, timeout, &ctl.cancel),
                        None => Err(("impossible de lancer l'analyse".into(), false)),
                    };
                    let entry = match result {
                        Ok(classes) => CachedModule { mtime: mt, classes, error: None },
                        Err((e, is_timeout)) => {
                            // Le processus est dans un état inconnu : on le remplace.
                            if is_timeout || e.contains("planté") || e.contains("arrêté") {
                                worker = None;
                            }
                            if is_timeout {
                                timed_out.lock().unwrap().push(path.clone());
                            }
                            CachedModule { mtime: mt, classes: Vec::new(), error: Some(e) }
                        }
                    };
                    if ctl.cancel.load(Ordering::Relaxed) && entry.error.is_some() {
                        // Interrompu par l'utilisateur : il sera réanalysé la prochaine fois.
                        timed_out.lock().unwrap().retain(|p| p != &path);
                        break;
                    }
                    done.fetch_add(1, Ordering::Relaxed);
                    let _ = tx.send(ScanEvent::Module(path, entry));
                    wake();
                }
            })
        })
        .collect();
    for h in handles {
        let _ = h.join();
    }
    let v = std::mem::take(&mut *timed_out.lock().unwrap());
    v
}

/// Lance l'analyse en arrière-plan. Ne réanalyse que les fichiers nouveaux ou
/// modifiés, sauf si `force` est vrai. Les résultats arrivent au fur et à mesure.
pub fn spawn_scan(
    mut cache: PluginCache,
    extra: Vec<PathBuf>,
    force: bool,
    tx: Sender<ScanEvent>,
    wake: impl Fn() + Send + Sync + 'static,
) -> ScanControl {
    let ctl = ScanControl::default();
    let ctl2 = ctl.clone();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
    std::thread::spawn(move || {
        let bundles = find_bundles(&search_paths(&extra));
        cache.modules.retain(|p, _| bundles.contains(p));
        let todo: Vec<PathBuf> = bundles
            .into_iter()
            .filter(|p| force || cache.modules.get(p).is_none_or(|m| m.mtime != mtime(p)))
            .collect();
        let total = todo.len();
        let done = Arc::new(AtomicUsize::new(0));

        // Étage 1 : lecture directe.
        let mut to_load = Vec::new();
        for p in todo {
            match from_moduleinfo(&p) {
                Some(classes) => {
                    let m = CachedModule { mtime: mtime(&p), classes, error: None };
                    done.fetch_add(1, Ordering::Relaxed);
                    let _ = tx.send(ScanEvent::Module(p.clone(), m.clone()));
                    cache.modules.insert(p, m);
                }
                None => to_load.push(p),
            }
        }
        wake();

        // Étage 2 puis 3. Les résultats sont aussi recopiés dans le cache final.
        let (itx, irx) = mpsc::channel();
        let fwd_tx = tx.clone();
        let forward = std::thread::spawn(move || {
            let mut got = Vec::new();
            for ev in irx {
                if let ScanEvent::Module(p, m) = &ev {
                    got.push((p.clone(), m.clone()));
                }
                let _ = fwd_tx.send(ev);
            }
            got
        });
        let slow = run_pool(to_load, worker_count(), TIMEOUT, &ctl2, &done, total, &itx, &wake);
        if !slow.is_empty() && !ctl2.cancel.load(Ordering::Relaxed) {
            // Seconde chance, un seul à la fois, pour les plugins lents au premier chargement.
            done.fetch_sub(slow.len(), Ordering::Relaxed);
            run_pool(slow, 1, RETRY_TIMEOUT, &ctl2, &done, total, &itx, &wake);
        }
        drop(itx);
        for (p, m) in forward.join().unwrap_or_default() {
            cache.modules.insert(p, m);
        }
        let _ = tx.send(ScanEvent::Done(cache));
        wake();
    });
    ctl
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relax_json_handles_trailing_commas_comments_and_strings() {
        let src = r#"{ "a": [1, 2, ], // commentaire
            "b": "x, ] // pas un commentaire", "c": {"d": 1,}, }"#;
        let v: serde_json::Value = serde_json::from_str(&relax_json(src)).unwrap();
        assert_eq!(v["a"], serde_json::json!([1, 2]));
        assert_eq!(v["b"], "x, ] // pas un commentaire");
        assert_eq!(v["c"]["d"], 1);
    }

    #[test]
    fn moduleinfo_keeps_only_audio_modules() {
        let dir = std::env::temp_dir().join(format!("rl-mi-{}", std::process::id())).join("X.vst3");
        let res = dir.join("Contents").join("Resources");
        std::fs::create_dir_all(&res).unwrap();
        std::fs::write(
            res.join("moduleinfo.json"),
            r#"{ "Name": "X", "Factory Info": { "Vendor": "Acme", },
                "Classes": [
                  { "CID": "0123456789ABCDEF0123456789abcdef", "Category": "Audio Module Class",
                    "Name": "Comp", "Sub Categories": ["Fx", "Dynamics"], "Version": "1.0" },
                  { "CID": "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF", "Category": "Component Controller Class", "Name": "Ctl" },
                ] }"#,
        )
        .unwrap();
        let c = from_moduleinfo(&dir).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].name, "Comp");
        assert_eq!(c[0].vendor, "Acme");
        assert_eq!(c[0].cid, "0123456789ABCDEF0123456789ABCDEF");
        assert_eq!(c[0].sub_categories, "Fx|Dynamics");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}

#[cfg(test)]
mod raisons {
    use super::plain_reason;

    #[test]
    fn an_ignored_file_says_why_in_plain_words() {
        for (technique, simple) in [
            ("le plugin a planté pendant l'analyse (code Some(81945))", "Il plante dès qu'on l'ouvre : réinstalle-le, ou mets-le à jour"),
            ("chargement de C:\\x.vst3: LoadLibraryExW failed: %1 n'est pas une application Win32 valide. (os error 193)", "Il est en 32 bits : il faut sa version 64 bits"),
            ("chargement de C:\\x.vst3: LoadLibraryExW failed: Le module spécifié est introuvable. (os error 126)", "Il manque un composant dont il a besoin : réinstalle-le"),
            ("chargement de C:\\x.vst3: LoadLibraryExW failed", "Il ne s'ouvre pas : réinstalle-le, ou mets-le à jour"),
            ("aucun binaire compatible dans C:\\x.vst3", "Pas de version pour cet ordinateur dans ce fichier"),
            ("chargement de x: GetPluginFactory introuvable : ce n'est pas un plugin VST3", "Ce n'est pas un plugin VST3"),
            ("délai dépassé (20 s)", "Il n'a pas répondu en 20 s : il attend peut-être sa licence. Ouvre-le une fois dans un autre logiciel, puis TOUT RÉANALYSER"),
        ] {
            assert_eq!(plain_reason(technique), simple, "{technique}");
        }
        assert_eq!(plain_reason("aucun effet audio"), "aucun effet audio", "le reste est déjà lisible");
    }
}
