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
        format!("{:.1}", 20.0 * v.log10())
    }
}

/// Niveaux « tenus » (retombée lente) pour juger de la présence d'un signal.
#[derive(Default)]
pub struct Diag {
    pub ch_hold: [f32; MAX_IN_CH],
    pub plug: HashMap<u64, (f32, f32)>,
    running_since: Option<Instant>,
    silence_since: Option<Instant>,
}

/// Ce qui ne va pas sur l'entrée, avec éventuellement le canal à utiliser.
pub enum Problem {
    NoInputSelected,
    NoInputData,
    DigitalSilence,
    WrongChannel(usize),
}

impl Problem {
    /// Résumé d'une ligne pour la bannière.
    pub fn title(&self) -> String {
        match self {
            Problem::NoInputSelected => "Aucune entrée n'est ouverte".into(),
            Problem::NoInputData => "Le pilote n'envoie aucun son d'entrée".into(),
            Problem::DigitalSilence => "Silence total sur l'entrée".into(),
            Problem::WrongChannel(c) => format!("Le signal arrive sur le canal {}", c + 1),
        }
    }

    pub fn message(&self, rack: &Rack) -> String {
        let a = &rack.session.audio;
        match self {
            Problem::NoInputSelected => {
                if a.host.eq_ignore_ascii_case("asio") {
                    "Aucune entrée n'est ouverte : dans Réglages audio, coche « Utiliser les entrées du pilote ASIO ».".into()
                } else {
                    "Aucune entrée n'est ouverte : choisis ta carte son comme entrée dans Réglages audio.".into()
                }
            }
            Problem::NoInputData => "Le pilote ne livre aucun son d'entrée. Ferme les autres logiciels qui utilisent la carte \
                 (OBS, logiciel de la carte, DAW), puis clique sur Arrêter puis Démarrer."
                .into(),
            Problem::DigitalSilence => "Silence absolu sur toutes les entrées : rien n'arrive de la carte. En WASAPI, vérifie \
                 Paramètres Windows > Confidentialité > Microphone > « autoriser les applications de bureau ». \
                 Vérifie aussi que le micro est bien branché et que son gain n'est pas à zéro."
                .into(),
            Problem::WrongChannel(c) => format!(
                "Le signal arrive sur le canal {}, mais Gaudio Rack Live écoute le canal {}.",
                c + 1,
                a.in_l + 1
            ),
        }
    }
}

impl Diag {
    /// À appeler à chaque image.
    pub fn update(&mut self, rack: &Rack) {
        let m = &rack.engine.meters;
        let nch = (m.in_channels.load(Ordering::Relaxed) as usize).min(MAX_IN_CH);
        for c in 0..MAX_IN_CH {
            let v = if c < nch { engine::take_peak(&m.in_ch[c]) } else { 0.0 };
            self.ch_hold[c] = v.max(self.ch_hold[c] * 0.993);
        }
        for p in &rack.plugins {
            let i = f32::from_bits(p.flags.peak_in.swap(0, Ordering::Relaxed));
            let o = f32::from_bits(p.flags.peak_out.swap(0, Ordering::Relaxed));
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
        // Signal net ailleurs (> -50 dBFS) et quasi rien sur les canaux choisis (< -66 dBFS).
        let nch = (m.in_channels.load(Ordering::Relaxed) as usize).min(MAX_IN_CH);
        let chosen = self.ch_hold.get(a.in_l).copied().unwrap_or(0.0).max(self.ch_hold.get(a.in_r).copied().unwrap_or(0.0));
        let (best, level) = self.ch_hold[..nch]
            .iter()
            .copied()
            .enumerate()
            .fold((0, 0.0f32), |acc, (c, v)| if v > acc.1 { (c, v) } else { acc });
        if chosen < 0.0005 && level > 0.003 && best != a.in_l && best != a.in_r {
            return Some(Problem::WrongChannel(best));
        }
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
            "Réglages : pilote {} · entrée {} (G {} / D {}) · sortie {} (G {} / D {}) · {} Hz · tampon {}",
            a.host,
            match a.input.as_deref() { None => "aucune", Some("") => "par défaut", Some(n) => n },
            a.in_l + 1,
            a.in_r + 1,
            a.output.as_deref().unwrap_or("par défaut"),
            a.out_l + 1,
            a.out_r + 1,
            a.sample_rate,
            a.buffer
        ));
        match &rack.engine.running {
            Some(n) => line(format!(
                "Moteur : démarré · entrée {} {} can. {:?} {} Hz · sortie {} {} can. {:?} {} Hz · tampon {:?} · bloc max {}{}",
                n.in_device.as_deref().unwrap_or("aucune"), n.in_channels, n.in_format, n.in_rate, n.out_device, n.out_channels, n.out_format, n.sample_rate, n.buffer, n.max_block,
                if n.notes.is_empty() { String::new() } else { format!("\nAjustements : {}", n.notes.join(" ; ")) }
            )),
            None => line("Moteur : arrêté".into()),
        }
        let nch = (m.in_channels.load(Ordering::Relaxed) as usize).min(MAX_IN_CH);
        line(format!(
            "Callbacks : sortie {} · entrée {} · canaux d'entrée ouverts {} · trous {} · coupures pilote {} · CPU {:.0} %",
            m.callbacks.load(Ordering::Relaxed),
            m.in_callbacks.load(Ordering::Relaxed),
            nch,
            m.underruns.load(Ordering::Relaxed),
            m.xruns.load(Ordering::Relaxed),
            engine::cpu_load(m) * 100.0
        ));
        let chans: Vec<String> = (0..nch).map(|c| format!("{}:{}", c + 1, db(self.ch_hold[c]))).collect();
        line(format!("Niveau par canal d'entrée (dBFS) : {}", if chans.is_empty() { "-".into() } else { chans.join("  ") }));
        line(format!(
            "Muet : {} · gain entrée {:.1} dB · volume sortie {:.1} dB",
            rack.engine.controls.mute.load(Ordering::Relaxed),
            rack.session.in_gain_db,
            rack.session.out_gain_db
        ));
        line(format!("Chaîne : {} plugin(s)", rack.plugins.len()));
        for (i, p) in rack.plugins.iter().enumerate() {
            let (pi, po) = self.plug.get(&p.uid).copied().unwrap_or((0.0, 0.0));
            line(format!(
                "  {}. {} ({}) · {} · actif dans le moteur : {} · process {} · erreurs {} · NaN {} · en erreur {} · E/S {}/{} · latence {} · niveau {} > {} dBFS · interface {}",
                i + 1,
                p.entry.name,
                p.entry.vendor,
                if p.flags.bypass.load(Ordering::Relaxed) { "bypass" } else { "actif" },
                p.is_active(),
                p.flags.process_calls.load(Ordering::Relaxed),
                p.flags.proc_errors.load(Ordering::Relaxed),
                p.flags.nan_events.load(Ordering::Relaxed),
                p.flags.faulted.load(Ordering::Relaxed),
                p.in_channels,
                p.out_channels,
                p.latency,
                db(pi),
                db(po),
                if p.editor.is_some() { "ouverte" } else { "fermée" }
            ));
        }
        line("Derniers messages :".into());
        for (_, msg) in rack.log.iter().rev().take(10).collect::<Vec<_>>().into_iter().rev() {
            line(format!("  {msg}"));
        }
        s
    }
}
