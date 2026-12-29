//! Diagnostic du trajet du signal : où le son arrive, où il se perd.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::engine::{self, MAX_IN_CH};
use crate::rack::Rack;

fn db(v: f32) -> String {
    if v <= 1e-6 {
        "-inf".into()
    } else {
        dec(20.0 * v.log10())
    }
}

/// Une décimale, à la française.
fn dec(v: f32) -> String {
    format!("{v:.1}").replace('.', ",")
}

fn oui(b: bool) -> &'static str {
    if b { "oui" } else { "non" }
}

/// Niveaux « tenus » (retombée lente) pour juger de la présence d'un signal.
pub struct Diag {
    pub ch_hold: [f32; MAX_IN_CH],
    pub plug: HashMap<u64, (f32, f32)>,
    /// Crêtes de cette image, pour les vumètres : canaux d'entrée, sortie de chaque plugin.
    pub ch_now: Vec<f32>,
    pub plug_now: HashMap<u64, f32>,
    running_since: Option<Instant>,
    silence_since: Option<Instant>,
}

impl Default for Diag {
    fn default() -> Diag {
        Diag { ch_hold: [0.0; MAX_IN_CH], plug: HashMap::new(), ch_now: Vec::new(), plug_now: HashMap::new(), running_since: None, silence_since: None }
    }
}

/// Ce qui ne va pas sur l'entrée, avec éventuellement le canal à utiliser.
pub enum Problem {
    NoInputSelected,
    NoInputData,
    DigitalSilence,
}

impl Problem {
    /// Résumé d'une ligne pour la bannière.
    pub fn title(&self) -> String {
        match self {
            Problem::NoInputSelected => "Aucune entrée n'est ouverte".into(),
            Problem::NoInputData => "Le pilote n'envoie aucun son d'entrée".into(),
            Problem::DigitalSilence => "Silence total sur l'entrée".into(),
        }
    }

    pub fn message(&self, rack: &Rack) -> String {
        let a = &rack.session.audio;
        match self {
            Problem::NoInputSelected => {
                if a.host.eq_ignore_ascii_case("asio") {
                    "Aucune entrée n'est ouverte : dans Réglages audio, choisis le pilote de ta carte dans « Entrée ».".into()
                } else {
                    "Aucune entrée n'est ouverte : choisis ta carte son comme entrée dans Réglages audio.".into()
                }
            }
            Problem::NoInputData => "Le pilote ne livre aucun son d'entrée. Ferme les autres logiciels qui utilisent la carte \
                 (OBS, logiciel de la carte, DAW), puis clique sur « Relancer l'audio »."
                .into(),
            Problem::DigitalSilence => "Silence absolu sur toutes les entrées : rien n'arrive de la carte. En WASAPI, vérifie \
                 Paramètres Windows > Confidentialité > Microphone > « autoriser les applications de bureau ». \
                 Vérifie aussi que le micro est bien branché et que son gain n'est pas à zéro."
                .into(),
        }
    }
}

impl Diag {
    /// À appeler à chaque image.
    pub fn update(&mut self, rack: &Rack) {
        let m = &rack.engine.meters;
        let nch = (m.in_channels.load(Ordering::Relaxed) as usize).min(MAX_IN_CH);
        self.ch_now.clear();
        self.plug_now.clear();
        for c in 0..MAX_IN_CH {
            let v = if c < nch { engine::take_peak(&m.in_ch[c]) } else { 0.0 };
            if c < nch {
                self.ch_now.push(v);
            }
            self.ch_hold[c] = v.max(self.ch_hold[c] * 0.993);
        }
        for p in rack.all_plugins() {
            let i = f32::from_bits(p.flags.peak_in.swap(0, Ordering::Relaxed));
            let o = f32::from_bits(p.flags.peak_out.swap(0, Ordering::Relaxed));
            self.plug_now.insert(p.uid, o);
            let e = self.plug.entry(p.uid).or_default();
            e.0 = i.max(e.0 * 0.95);
            e.1 = o.max(e.1 * 0.95);
        }
        if rack.engine.is_running() {
            self.running_since.get_or_insert_with(Instant::now);
        } else {
            self.running_since = None;
            self.silence_since = None;
        }
        let all_zero = nch > 0 && self.ch_hold[..nch].iter().all(|&v| v == 0.0);
        if all_zero && m.in_callbacks.load(Ordering::Relaxed) > 0 {
            self.silence_since.get_or_insert_with(Instant::now);
        } else {
            self.silence_since = None;
        }
    }

    pub fn problem(&self, rack: &Rack) -> Option<Problem> {
        // Signal de test actif : l'entrée est volontairement ignorée.
        if rack.engine.controls.test_tone.load(Ordering::Relaxed) {
            return None;
        }
        let since = self.running_since?;
        if since.elapsed() < Duration::from_secs(2) {
            return None;
        }
        let a = &rack.session.audio;
        if a.input.is_none() {
            return Some(Problem::NoInputSelected);
        }
        let m = &rack.engine.meters;
        if m.in_callbacks.load(Ordering::Relaxed) == 0 {
            return Some(Problem::NoInputData);
        }
        if self.silence_since.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) {
            return Some(Problem::DigitalSilence);
        }
        // Un signal sur un autre canal que celui écouté n'est pas signalé :
        // tu sais ce que tu as branché (vu-mètres par canal dans Réglages audio).
        None
    }

    /// Texte à copier-coller pour l'assistance.
    pub fn report(&self, rack: &Rack) -> String {
        let a = &rack.session.audio;
        let m = &rack.engine.meters;
        let mut s = String::new();
        let mut line = |t: String| {
            s.push_str(&t);
            s.push('\n');
        };
        line(format!("Gaudio Rack Live {} — diagnostic", env!("CARGO_PKG_VERSION")));
        line(format!(
            "Réglages : pilote {} · entrée {} · sortie {} · fréquence {} · tampon {} · sorties alignées : {}",
            a.host,
            match a.input.as_deref() { None => "aucune", Some("") => "par défaut", Some(n) => n },
            a.output.as_deref().unwrap_or("par défaut"),
            if a.sample_rate == 0 { "auto".into() } else { format!("{} Hz", a.sample_rate) },
            if a.buffer == 0 { "auto".into() } else { a.buffer.to_string() },
            oui(rack.session.align_outputs)
        ));
        match &rack.engine.running {
            Some(n) => line(format!(
                "Moteur : démarré · entrée {} {} can. {} {} Hz · sortie {} {} can. {} {} Hz · tampon {} · bloc max {}{}",
                n.in_device.as_deref().unwrap_or("aucune"), n.in_channels, n.in_format, n.in_rate, n.out_device, n.out_channels, n.out_format, n.sample_rate, match n.buffer { cpal::BufferSize::Fixed(b) => b.to_string(), cpal::BufferSize::Default => "du pilote".into() }, n.max_block,
                if n.notes.is_empty() { String::new() } else { format!("\nAjustements : {}", n.notes.join(" ; ")) }
            )),
            None => line("Moteur : arrêté".into()),
        }
        let nch = (m.in_channels.load(Ordering::Relaxed) as usize).min(MAX_IN_CH);
        line(format!(
            "Blocs audio : sortie {} · entrée {} · canaux d'entrée ouverts {} · trous {} · coupures du pilote {} · CPU {:.0} %",
            m.callbacks.load(Ordering::Relaxed),
            m.in_callbacks.load(Ordering::Relaxed),
            nch,
            m.underruns.load(Ordering::Relaxed),
            m.xruns.load(Ordering::Relaxed),
            engine::cpu_load(m) * 100.0
        ));
        let chans: Vec<String> = (0..nch).map(|c| format!("{}:{}", c + 1, db(self.ch_hold[c]))).collect();
        line(format!("Niveau par canal d'entrée (dBFS) : {}", if chans.is_empty() { "-".into() } else { chans.join("  ") }));
        line(format!("Volume général {} dB · sortie générale coupée : {}", dec(rack.session.master_db), oui(rack.engine.controls.mute.load(Ordering::Relaxed))));
        let sr = rack.engine.running.as_ref().map(|n| n.sample_rate as f32).unwrap_or(48_000.0);
        for (k, (cfg, ch)) in rack.session.racks.iter().zip(&rack.chains).enumerate() {
        let outs: Vec<String> = cfg.outs.iter().map(|o| crate::rack::pair_label(o.l, o.r)).collect();
        line(format!(
            "Rack {} « {} » : entrée {} › sorties {} · gain {} dB · volume {} dB · {}{}{} · latence {} ms · retard d'alignement {} · CPU {:.0} % · plugins : {}",
            k + 1,
            cfg.name,
            crate::rack::pair_label(cfg.in_l, cfg.in_r),
            if outs.is_empty() { "aucune".into() } else { outs.join(", ") },
            dec(cfg.in_gain_db),
            dec(cfg.out_gain_db),
            if cfg.on { "allumé" } else { "bypass" },
            if cfg.mute { " · coupé" } else { "" },
            if cfg.solo { " · solo" } else { "" },
            dec(ch.latency as f32 * 1000.0 / sr),
            match &ch.delays[..cfg.outs.len().min(ch.delays.len())] {
                [] => "aucun".to_string(),
                d => d.iter().map(|d| format!("{} ms", dec(*d as f32 * 1000.0 / sr))).collect::<Vec<_>>().join(", "),
            },
            engine::rack_cpu(&ch.controls) * 100.0,
            ch.plugins.len()
        ));
        for (i, p) in ch.plugins.iter().enumerate() {
            let (pi, po) = self.plug.get(&p.uid).copied().unwrap_or((0.0, 0.0));
            line(format!(
                "  {}. {} ({}) · {} · dans le moteur : {} · blocs traités {} · erreurs {} · valeurs invalides {} · en erreur : {} · entrées/sorties {}/{} · latence {} ms · niveau {} › {} dBFS · fenêtre {}",
                i + 1,
                p.entry.name,
                p.entry.vendor,
                if p.flags.bypass.load(Ordering::Relaxed) { "bypass" } else { "allumé" },
                oui(p.is_active()),
                p.flags.process_calls.load(Ordering::Relaxed),
                p.flags.proc_errors.load(Ordering::Relaxed),
                p.flags.nan_events.load(Ordering::Relaxed),
                oui(p.flags.faulted.load(Ordering::Relaxed)),
                p.in_channels,
                p.out_channels,
                dec(p.latency as f32 * 1000.0 / sr),
                db(pi),
                db(po),
                if p.editor.is_some() { "ouverte" } else { "fermée" }
            ));
        }
        }
        line("Derniers messages :".into());
        for (_, msg) in rack.log.iter().rev().take(10).collect::<Vec<_>>().into_iter().rev() {
            line(format!("  {msg}"));
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le texte à envoyer se lit sans être développeur.
    #[test]
    fn the_report_speaks_plain_french() {
        let mut rack = Rack::new(crate::session::Session::default());
        rack.add_plugin(&crate::vst::essai::gain()).unwrap();
        let t = Diag::default().report(&rack);
        for w in ["true", "false", "NaN", "Fixed(", "Some(", "Callbacks", "process ", "plugin(s)", "[]"] {
            assert!(!t.contains(w), "« {w} » dans :\n{t}");
        }
        assert!(t.contains("sortie générale coupée : non"), "{t}");
    }
}
