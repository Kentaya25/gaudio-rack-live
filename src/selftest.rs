//! Test sans carte son : `racklive --selftest <chemin.vst3>`.
//!
//! Charge chaque plugin du fichier, l'active, lui fait traiter un signal,
//! vérifie la sortie, la sauvegarde/restauration d'état et la fermeture.
//! Pratique pour valider un plugin avant de s'en servir en live.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Instant;

use crate::vst::module;
use crate::vst::plugin::PluginInstance;

pub fn run(path: &Path) -> i32 {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Com::CoInitializeEx(std::ptr::null(), 2);
    }
    let m = match module::load(path) {
        Ok(m) => m,
        Err(e) => {
            println!("ÉCHEC chargement : {e:#}");
            return 1;
        }
    };
    let classes = m.classes();
    println!("{} plugin(s) dans {}", classes.len(), path.display());
    let mut failures = 0;
    for (k, c) in classes.iter().enumerate() {
        print!("[{}/{}] {} ({}) … ", k + 1, classes.len(), c.name, c.vendor);
        match test_one(c) {
            Ok(msg) => println!("OK — {msg}"),
            Err(e) => {
                failures += 1;
                println!("ÉCHEC — {e:#}");
            }
        }
    }
    println!("Terminé : {} OK, {} échec(s)", classes.len() - failures, failures);
    // Comme l'appli à sa fermeture : sans cela, certains plugins plantent à la fin du programme.
    drop(m);
    module::exit_all();
    if failures > 0 {
        1
    } else {
        0
    }
}

fn test_one(c: &crate::vst::module::ClassEntry) -> anyhow::Result<String> {
    let t0 = Instant::now();
    let mut inst = PluginInstance::load(c, 1)?;
    let (ic, oc) = (inst.in_channels, inst.out_channels);
    let sr = 48_000.0;
    let block = 512;
    let mut slot = inst.activate(sr, block)?;

    // Signal de test : sinus 440 Hz à -6 dBFS sur 1 seconde.
    let mut peak_in = 0.0f32;
    let mut peak_out = 0.0f32;
    let mut phase = 0.0f32;
    let mut l = vec![0.0f32; block];
    let mut r = vec![0.0f32; block];
    let blocks = (sr as usize) / block;
    let tp = Instant::now();
    for _ in 0..blocks {
        for i in 0..block {
            let v = 0.5 * (phase * std::f32::consts::TAU).sin();
            phase = (phase + 440.0 / sr as f32).fract();
            l[i] = v;
            r[i] = v;
            peak_in = peak_in.max(v.abs());
        }
        slot.process(&mut l, &mut r, block);
        for i in 0..block {
            peak_out = peak_out.max(l[i].abs()).max(r[i].abs());
        }
    }
    let proc_time = tp.elapsed();
    if inst.flags.crashed() {
        anyhow::bail!("plantage pendant le traitement : {}", inst.flags.crash_reason());
    }
    if inst.flags.faulted.load(Ordering::Relaxed) {
        anyhow::bail!("process() renvoie des erreurs en continu");
    }
    let nans = inst.flags.nan_events.load(Ordering::Relaxed);
    let errs = inst.flags.proc_errors.load(Ordering::Relaxed);
    if errs > 0 {
        anyhow::bail!("process() a échoué {errs} fois sur {blocks} : le son passe sans traitement");
    }
    if nans > 0 {
        anyhow::bail!("{nans} blocs sur {blocks} contenaient des valeurs invalides (NaN/infini), contournées par sécurité");
    }

    // Paramètre modifié « depuis l'interface » : doit atteindre le processeur.
    let _ = inst.shared.to_audio.lock().push((0, 0.25));
    slot.process(&mut l, &mut r, block);
    for i in 0..block {
        let v = 0.5 * (phase * std::f32::consts::TAU).sin();
        phase = (phase + 440.0 / sr as f32).fract();
        l[i] = v;
        r[i] = v;
    }
    slot.process(&mut l, &mut r, block);
    let peak_after_param = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));

    // Sauvegarde / restauration d'état.
    let (comp, ctrl) = inst.get_states();
    inst.set_states(&comp, &ctrl);
    let (comp2, _) = inst.get_states();
    let state_ok = comp == comp2;

    drop(slot);
    inst.deactivate();
    let flags = inst.flags.clone();
    drop(inst);
    if flags.crashed() {
        anyhow::bail!("plantage : {}", flags.crash_reason());
    }

    let cpu = proc_time.as_secs_f64() * 100.0; // % d'une seconde de son
    Ok(format!(
        "E/S {ic}→{oc} canaux, crête entrée {:.2} sortie {:.2}, après réglage du paramètre 0 : {:.3}, \
         état {} octets ({}), NaN {}, CPU {:.2} %, total {} ms",
        peak_in,
        peak_out,
        peak_after_param,
        comp.len(),
        if state_ok { "identique après rechargement" } else { "différent après rechargement" },
        nans,
        cpu,
        t0.elapsed().as_millis()
    ))
}
