//! Étage d'entrée : relie le flux d'entrée (son horloge, sa fréquence) au flux
//! de sortie (qui cadence tout le traitement).
//!
//! - Même horloge (ASIO, un seul pilote) : copie directe, aucune latence ajoutée.
//! - Sinon : rééchantillonnage cubique (Hermite) dont le rapport suit la
//!   différence de fréquence nominale (44,1 kHz vers 48 kHz par exemple) et se
//!   corrige en douceur pour garder le tampon au bon niveau malgré la dérive
//!   des horloges. Pas de morceaux jetés, donc pas de clics.
//!
//! Temps réel : aucune allocation, aucun verrou.

use std::sync::atomic::{AtomicU32, Ordering};

/// Correction maximale du rapport (±1 %) : inaudible, couvre toute dérive réelle.
const MAX_CORRECTION: f64 = 0.01;
/// Durée d'une fenêtre de mesure (s). Le niveau moyen sur la fenêtre gomme les
/// dents de scie dues aux paquets d'entrée ; le rapport ne change qu'une fois
/// par fenêtre, donc la hauteur du son n'est jamais modulée.
const WINDOW_S: f64 = 0.5;
/// Part de l'écart corrigée à chaque fenêtre (stabilité : bien en dessous de 1).
const LOOP_GAIN: f64 = 0.1;

pub struct InputStage {
    /// Nombre de canaux entrelacés dans le tampon d'entrée.
    ch: usize,
    /// Rapport nominal : fréquence d'entrée / fréquence de sortie.
    ratio: f64,
    direct: bool,
    priming: bool,
    /// Quatre trames d'historique par canal : `hist[k * ch + c]`.
    hist: Vec<f32>,
    frac: f64,
    ratio_now: f64,
    in_rate: f64,
    out_rate: f64,
    /// Fenêtre de mesure en cours : somme pondérée du remplissage, trames de sortie.
    win_sum: f64,
    win_out: f64,
    integ: f64,
}

#[inline]
fn hermite(y0: f32, y1: f32, y2: f32, y3: f32, x: f32) -> f32 {
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * x + c2) * x + c1) * x + y1
}

impl InputStage {
    pub fn new(in_rate: u32, out_rate: u32, same_clock: bool, channels: usize) -> InputStage {
        let ratio = in_rate as f64 / out_rate.max(1) as f64;
        let ch = channels.max(1);
        InputStage {
            ch,
            ratio,
            direct: same_clock && in_rate == out_rate,
            priming: true,
            hist: vec![0.0; 4 * ch],
            frac: 0.0,
            ratio_now: ratio,
            in_rate: in_rate as f64,
            out_rate: out_rate.max(1) as f64,
            win_sum: 0.0,
            win_out: 0.0,
            integ: 0.0,
        }
    }

    fn target(&self, chunk_in: usize, total_out: usize) -> f64 {
        if self.direct {
            total_out as f64
        } else {
            chunk_in as f64 + total_out as f64 * self.ratio + 4.0
        }
    }

    /// Une fois par callback de sortie : décide s'il y a assez d'avance.
    /// Renvoie vrai si l'entrée doit être lue pendant ce callback.
    pub fn begin(&mut self, rx: &mut rtrb::Consumer<f32>, chunk_in: usize, total_out: usize, underruns: &AtomicU32) -> bool {
        let avail = (rx.slots() / self.ch) as f64;
        let target = self.target(chunk_in.max(1), total_out);
        if self.priming {
            if avail >= target {
                self.priming = false;
                self.frac = 0.0;
                self.win_sum = 0.0;
                self.win_out = 0.0;
            }
            return !self.priming;
        }
        let need = if self.direct { total_out as f64 } else { (total_out as f64 * self.ratio_now).ceil() + 2.0 };
        if avail < need {
            // Trou : on se réamorce proprement au lieu d'enchaîner les trous.
            underruns.fetch_add(1, Ordering::Relaxed);
            self.priming = true;
            return false;
        }
        let span = chunk_in.max(total_out) as f64;
        if avail > target + 6.0 * span {
            // Très gros retard (pilote bloqué un moment) : on revient à la cible d'un coup.
            let drop = (avail - target) as usize;
            if let Ok(chunk) = rx.read_chunk(drop * self.ch) {
                chunk.commit_all();
            }
            self.win_sum = 0.0;
            self.win_out = 0.0;
            return true;
        }
        if !self.direct {
            self.win_sum += avail * total_out as f64;
            self.win_out += total_out as f64;
            if self.win_out >= WINDOW_S * self.out_rate {
                let mean = self.win_sum / self.win_out;
                let dev = mean - target;
                // Trames d'entrée consommées pendant une fenêtre : une correction `c`
                // déplace le niveau d'environ c × ce nombre de trames par fenêtre.
                let per_window = self.in_rate * self.win_out / self.out_rate;
                let kp = LOOP_GAIN / per_window;
                self.integ = (self.integ + 0.1 * kp * dev).clamp(-MAX_CORRECTION, MAX_CORRECTION);
                let corr = (kp * dev + self.integ).clamp(-MAX_CORRECTION, MAX_CORRECTION);
                self.ratio_now = self.ratio * (1.0 + corr);
                self.win_sum = 0.0;
                self.win_out = 0.0;
            }
        }
        true
    }

    /// Produit `n` trames de sortie par canal (`bufs[c][..n]`) à partir du tampon d'entrée.
    pub fn read(&mut self, rx: &mut rtrb::Consumer<f32>, bufs: &mut [Vec<f32>], n: usize) {
        let ch = self.ch;
        if self.direct {
            for i in 0..n {
                for c in 0..ch {
                    let v = rx.pop().unwrap_or(0.0);
                    if let Some(b) = bufs.get_mut(c) {
                        b[i] = v;
                    }
                }
            }
            return;
        }
        for i in 0..n {
            while self.frac >= 1.0 {
                // Plus rien : on tient la dernière valeur (pas de clic).
                let have = rx.slots() >= ch;
                self.hist.copy_within(ch.., 0);
                for c in 0..ch {
                    let last = self.hist[2 * ch + c];
                    self.hist[3 * ch + c] = if have { rx.pop().unwrap_or(last) } else { last };
                }
                self.frac -= 1.0;
            }
            let x = self.frac as f32;
            let h = &self.hist;
            for (c, b) in bufs.iter_mut().enumerate().take(ch) {
                b[i] = hermite(h[c], h[ch + c], h[2 * ch + c], h[3 * ch + c], x);
            }
            self.frac += self.ratio_now;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// Simule `secs` secondes : l'entrée pousse `in_n` trames à `in_rate` (horloge
    /// réelle `in_clock`), la sortie en lit `out_n` à `out_rate`. Renvoie
    /// (trous après 2 s, latence max en trames d'entrée, signal de sortie).
    fn simulate(
        in_n: usize,
        in_rate: u32,
        in_clock: f64,
        out_n: usize,
        out_rate: u32,
        same_clock: bool,
        secs: f64,
        tone_hz: f32,
    ) -> (u32, usize, Vec<f32>) {
        let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(1 << 17);
        let mut st = InputStage::new(in_rate, out_rate, same_clock, 2);
        let under = AtomicU32::new(0);
        let (din, dout) = (in_n as f64 / in_clock, out_n as f64 / out_rate as f64);
        let (mut tin, mut tout) = (0.0, 0.0);
        let mut phase = 0.0f64;
        let mut out = Vec::new();
        let mut bufs = vec![vec![0f32; out_n], vec![0f32; out_n]];
        let mut warm = 0;
        let mut max_lat = 0;
        while tout < secs {
            if tin <= tout {
                for _ in 0..in_n {
                    let v = (phase * std::f64::consts::TAU).sin() as f32 * 0.5;
                    phase = (phase + tone_hz as f64 / in_rate as f64).fract();
                    let _ = tx.push(v);
                    let _ = tx.push(v);
                }
                tin += din;
            } else {
                if st.begin(&mut rx, in_n, out_n, &under) {
                    st.read(&mut rx, &mut bufs, out_n);
                } else {
                    bufs[0].fill(0.0);
                }
                out.extend_from_slice(&bufs[0]);
                tout += dout;
                if tout <= 2.0 {
                    warm = under.load(Ordering::Relaxed);
                } else {
                    max_lat = max_lat.max(rx.slots() / 2);
                }
            }
        }
        (under.load(Ordering::Relaxed) - warm, max_lat, out)
    }

    /// Qualité d'interpolation : SNR moyen sur des segments de 50 ms (insensible
    /// à une dérive de hauteur imperceptible), en dB.
    /// La fréquence est ajustée par segment (±0,05 %) : on mesure le bruit
    /// d'interpolation, pas une variation de hauteur déjà vérifiée à part.
    fn interp_snr_db(x: &[f32], freq: f64, rate: f64) -> f64 {
        let seg = (rate * 0.05) as usize;
        let snrs: Vec<f64> = x
            .chunks(seg)
            .filter(|c| c.len() == seg)
            .map(|c| (-50..=50).map(|k| sine_snr_db(c, freq * (1.0 + k as f64 * 1e-5), rate)).fold(f64::MIN, f64::max))
            .collect();
        snrs.iter().sum::<f64>() / snrs.len() as f64
    }

    /// Fréquence mesurée par passages à zéro montants (Hz).
    fn measured_freq(x: &[f32], rate: f64) -> f64 {
        let zc = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        zc as f64 * rate / x.len() as f64
    }

    /// Rapport signal/bruit d'un sinus de fréquence connue (ajustement aux moindres carrés).
    fn sine_snr_db(x: &[f32], freq: f64, rate: f64) -> f64 {
        let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            let t = std::f64::consts::TAU * freq * i as f64 / rate;
            let (s, c) = t.sin_cos();
            ss += s * s;
            cc += c * c;
            sc += s * c;
            xs += v as f64 * s;
            xc += v as f64 * c;
        }
        let det = ss * cc - sc * sc;
        let a = (xs * cc - xc * sc) / det;
        let b = (xc * ss - xs * sc) / det;
        let (mut sig, mut noise) = (0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            let t = std::f64::consts::TAU * freq * i as f64 / rate;
            let fit = a * t.sin() + b * t.cos();
            sig += fit * fit;
            noise += (v as f64 - fit).powi(2);
        }
        10.0 * (sig / noise.max(1e-30)).log10()
    }

    #[test]
    fn micro_44k1_vers_sortie_48k() {
        // Paquets d'entrée de 10 ms à 44,1 kHz, sortie de 256 trames à 48 kHz.
        let (u, lat, out) = simulate(441, 44_100, 44_100.0, 256, 48_000, false, 30.0, 1000.0);
        assert_eq!(u, 0, "trous en régime établi");
        assert!(lat < 441 + 256 + 441 * 2, "latence trop grande : {lat} trames");
        // Régime établi : 10 secondes à partir de t = 10 s.
        let seg = &out[48_000 * 10..48_000 * 20];
        let snr = interp_snr_db(seg, 1000.0, 48_000.0);
        assert!(snr > 60.0, "qualité d'interpolation insuffisante : {snr:.1} dB");
        let f = measured_freq(seg, 48_000.0);
        assert!((f - 1000.0).abs() / 1000.0 < 0.0002, "hauteur instable : {f:.3} Hz au lieu de 1000");
    }

    #[test]
    fn sortie_48k_vers_micro_96k_et_inverse() {
        let (u1, _, _) = simulate(960, 96_000, 96_000.0, 128, 48_000, false, 20.0, 440.0);
        assert_eq!(u1, 0);
        let (u2, _, _) = simulate(256, 48_000, 48_000.0, 480, 96_000, false, 20.0, 440.0);
        assert_eq!(u2, 0);
    }

    #[test]
    fn derive_d_horloge_absorbee_sans_trou() {
        // Même fréquence nominale, horloges réelles décalées de ±0,1 % (bien pire que la réalité).
        for clock in [48_048.0, 47_952.0] {
            let (u, lat, out) = simulate(480, 48_000, clock, 256, 48_000, false, 60.0, 1000.0);
            assert_eq!(u, 0, "trous avec une horloge à {clock} Hz");
            assert!(lat < 480 + 256 + 480 * 3, "latence qui dérive : {lat} trames");
            let seg = &out[48_000 * 40..48_000 * 50];
            // L'entrée tourne réellement à `clock` : le 1 kHz nominal sort à 1000 × clock / 48000 Hz.
            let expected = 1000.0 * clock / 48_000.0;
            let snr = interp_snr_db(seg, expected, 48_000.0);
            assert!(snr > 50.0, "qualité avec dérive à {clock} Hz : {snr:.1} dB");
            let f = measured_freq(seg, 48_000.0);
            assert!((f - expected).abs() / expected < 0.0002, "hauteur instable : {f:.3} Hz au lieu de {expected:.3}");
        }
    }

    #[test]
    fn asio_copie_directe_sans_latence() {
        let (u, lat, out) = simulate(128, 48_000, 48_000.0, 128, 48_000, true, 10.0, 1000.0);
        assert_eq!(u, 0);
        assert_eq!(lat, 0, "ASIO : rien ne doit rester en attente");
        // Copie exacte : un sinus parfait.
        assert!(sine_snr_db(&out[48_000..96_000], 1000.0, 48_000.0) > 100.0);
    }
}


