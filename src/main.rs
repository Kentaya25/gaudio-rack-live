// En version finale, pas de console noire derrière la fenêtre sous Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod control;
mod diag;
mod editor;
mod engine;
mod gardien;
mod input_stage;
mod journal;
mod midi;
mod projet;
mod rack;
mod selftest;
mod session;
mod ui;
mod vst;

use std::path::PathBuf;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 2 && args[1] == "--scan-worker" {
        // Processus d'analyse des plugins (voir vst::scan).
        std::process::exit(vst::scan::worker_main());
    }
    #[cfg(any(windows, target_os = "macos"))]
    if args.len() >= 2 && args[1] == gardien::ARG {
        // Attend la fin de l'appli et la relance si elle a planté.
        std::process::exit(gardien::guard_main(&args[2..]));
    }
    if args.len() >= 2 && args[1] == gaudio_micro::installation::ARGUMENT {
        // Relancé en administrateur par l'interface pour poser ou retirer un Micro Windows.
        std::process::exit(gaudio_micro::installation::executer(&args[2..]));
    }
    if args.len() >= 3 && args[1] == "--bench-scan" {
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS);
        }
        // Mesure : analyse complète d'un dossier, sans interface ni cache.
        let t0 = std::time::Instant::now();
        let (tx, rx) = std::sync::mpsc::channel();
        vst::scan::spawn_scan(Default::default(), vec![PathBuf::from(&args[2])], true, tx, || {});
        let mut cache = None;
        let mut last_ok = 0.0;
        while cache.is_none() {
            match rx.recv() {
                Ok(vst::scan::ScanEvent::Done(c)) => cache = Some(c),
                Ok(vst::scan::ScanEvent::Module(_, m)) if m.error.is_none() => last_ok = t0.elapsed().as_secs_f64(),
                Err(_) => break,
                _ => {}
            }
        }
        let c = cache.unwrap();
        println!(
            "scan: tous les plugins utilisables en {last_ok:.2} s, terminé en {:.2} s, {} fichiers, {} plugins, {} échecs",
            t0.elapsed().as_secs_f64(),
            c.modules.len(),
            c.all_classes().len(),
            c.failures().len()
        );
        for (p, e) in c.failures() {
            println!("  échec {} : {e}", p.display());
        }
        return;
    }
    if args.len() >= 2 && args[1] == "--list-devices" {
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS);
        }
        for h in engine::host_names() {
            let (ins, outs) = engine::list_devices(&h);
            println!("[{h}]");
            for d in ins {
                println!("  entrée : {} ({} canaux)", d.name, d.channels);
            }
            for d in outs {
                println!("  sortie : {} ({} canaux)", d.name, d.channels);
            }
        }
        return;
    }
    if args.len() >= 3 && args[1] == "--selftest" {
        // Application fenêtrée sous Windows : on se rattache à la console qui l'a lancée.
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS);
        }
        std::process::exit(selftest::run(&PathBuf::from(&args[2])));
    }

    gardien::begin(&args);
    // Mac : le gardien ne voit pas le code de fin, une erreur interne doit donc être notée.
    #[cfg(target_os = "macos")]
    let result = std::panic::catch_unwind(app::run).unwrap_or_else(|_| gardien::stop_now(101));
    #[cfg(not(target_os = "macos"))]
    let result = app::run();
    if let Err(e) = result {
        eprintln!("Gaudio Rack Live n'a pas pu démarrer : {e:#}");
        std::process::exit(1);
    }
}
