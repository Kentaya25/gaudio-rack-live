//! Moteur audio : flux d'entrée/sortie (WASAPI ou ASIO via cpal), conversion
//! des formats d'échantillons, chaîne de plugins dans le thread audio.
//!
//! Règles temps réel du callback : aucune allocation, aucun verrou bloquant.
//! L'interface communique avec le thread audio par des files sans verrou (rtrb).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::vst::plugin::AudioSlot;

pub const MAX_CHAIN: usize = 64;
/// Nombre de canaux d'entrée surveillés individuellement (diagnostic).
pub const MAX_IN_CH: usize = 32;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AudioSettings {
    pub host: String,
    pub input: Option<String>,
    pub output: Option<String>,
    pub sample_rate: u32,
    /// 0 = taille par défaut du pilote.
    pub buffer: u32,
    pub in_l: usize,
    pub in_r: usize,
    pub out_l: usize,
    pub out_r: usize,
    pub autostart: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        AudioSettings {
            host: cpal::default_host().id().name().to_string(),
            // Entrée par défaut du système, fréquence du périphérique : marche
            // directement avec la plupart du matériel.
            input: Some(String::new()),
            output: None,
            sample_rate: 0,
            buffer: 256,
            in_l: 0,
            in_r: 0,
            out_l: 0,
            out_r: 1,
            autostart: true,
        }
    }
}

pub enum Command {
    /// Ajoute un slot en fin de chaîne.
    Insert(Box<AudioSlot>),
    /// Retire un slot (renvoyé à l'interface via la file « garbage »).
    Remove(u64),
    /// Impose l'ordre de la chaîne (liste d'identifiants, sans allocation).
    Order([u64; MAX_CHAIN], usize),
}

#[derive(Default)]
pub struct Meters {
    pub in_l: AtomicU32,
    pub in_r: AtomicU32,
    pub out_l: AtomicU32,
    pub out_r: AtomicU32,
    pub cpu: AtomicU32,
    pub underruns: AtomicU32,
    /// Micro-coupures signalées par le pilote (non fatales).
    pub xruns: AtomicU32,
    pub callbacks: AtomicU64,
    /// Diagnostic de l'entrée : crête de chaque canal de la carte son,
    /// nombre de callbacks d'entrée reçus, nombre de canaux ouverts.
    pub in_ch: [AtomicU32; MAX_IN_CH],
    pub in_callbacks: AtomicU64,
    pub in_channels: AtomicU32,
}

pub struct Controls {
    pub mute: AtomicBool,
    /// Remplace l'entrée par un signal de test (440 Hz, environ -12 dBFS).
    pub test_tone: AtomicBool,
    pub in_gain: AtomicU32,
    pub out_gain: AtomicU32,
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            mute: AtomicBool::new(false),
            test_tone: AtomicBool::new(false),
            in_gain: AtomicU32::new(1.0f32.to_bits()),
            out_gain: AtomicU32::new(1.0f32.to_bits()),
        }
    }
}

fn load_f32(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

fn store_max(a: &AtomicU32, v: f32) {
    let cur = load_f32(a);
    if v > cur {
        a.store(v.to_bits(), Ordering::Relaxed);
    }
}

/// Ce qui a été réellement obtenu du pilote.
#[derive(Clone, Debug)]
pub struct Negotiated {
    out_dev: Option<cpal::Device>,
    in_dev: Option<cpal::Device>,
    pub sample_rate: u32,
    pub max_block: usize,
    pub out_device: String,
    pub out_channels: u16,
    pub out_format: SampleFormat,
    pub in_device: Option<String>,
    pub in_channels: u16,
    pub in_format: SampleFormat,
    /// Fréquence du flux d'entrée (rééchantillonnée vers `sample_rate` si différente).
    pub in_rate: u32,
    pub buffer: cpal::BufferSize,
    /// Ajustements faits automatiquement, à montrer à l'utilisateur.
    pub notes: Vec<String>,
    /// Canaux réellement utilisés (entrée G, entrée D, sortie G, sortie D).
    pub routing: (usize, usize, usize, usize),
}

pub struct Engine {
    streams: Vec<cpal::Stream>,
    cmd_tx: Option<rtrb::Producer<Command>>,
    garbage_rx: Option<rtrb::Consumer<Box<AudioSlot>>>,
    pub meters: Arc<Meters>,
    pub controls: Arc<Controls>,
    pub error: Arc<Mutex<Option<String>>>,
    pub running: Option<Negotiated>,
    /// Thread de rendu de test (remplace la carte son dans les tests).
    #[cfg(test)]
    fake: Option<(Arc<AtomicBool>, std::thread::JoinHandle<bool>)>,
}

// ---------------------------------------------------------------------------
// Énumération des pilotes et périphériques
// ---------------------------------------------------------------------------

pub fn host_names() -> Vec<String> {
    cpal::available_hosts().into_iter().map(|h| h.name().to_string()).collect()
}

fn host_by_name(name: &str) -> Result<cpal::Host> {
    let id = cpal::available_hosts()
        .into_iter()
        .find(|h| h.name() == name)
        .ok_or_else(|| anyhow!("pilote audio « {name} » indisponible"))?;
    Ok(cpal::host_from_id(id)?)
}

pub fn device_name(d: &cpal::Device) -> String {
    d.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "?".into())
}

#[derive(Clone, Debug, Default)]
pub struct DeviceInfo {
    pub name: String,
    pub channels: u16,
}

pub fn list_devices(host: &str) -> (Vec<DeviceInfo>, Vec<DeviceInfo>) {
    let Ok(h) = host_by_name(host) else { return (vec![], vec![]) };
    let ins = h
        .input_devices()
        .map(|it| {
            it.map(|d| DeviceInfo {
                name: device_name(&d),
                channels: d.supported_input_configs().map(|c| c.map(|c| c.channels()).max().unwrap_or(0)).unwrap_or(0),
            })
            .collect()
        })
        .unwrap_or_default();
    let outs = h
        .output_devices()
        .map(|it| {
            it.map(|d| DeviceInfo {
                name: device_name(&d),
                channels: d.supported_output_configs().map(|c| c.map(|c| c.channels()).max().unwrap_or(0)).unwrap_or(0),
            })
            .collect()
        })
        .unwrap_or_default();
    (ins, outs)
}

/// Préférence de format (0 = le meilleur). Tous les formats PCM sont gérés ;
/// le DSD n'est pas un signal que les plugins savent traiter.
/// Fréquences essayées en dernier recours, par ordre de préférence.
const COMMON_RATES: [u32; 8] = [48_000, 44_100, 96_000, 88_200, 32_000, 192_000, 176_400, 22_050];

fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Trouve un périphérique par son nom, avec tolérance : nom exact, puis sans
/// tenir compte de la casse et de la ponctuation (Windows renumérote parfois
/// « 2- USB Audio »), puis le périphérique par défaut du pilote.
fn find_device(host: &cpal::Host, name: Option<&str>, input: bool, notes: &mut Vec<String>) -> Result<cpal::Device> {
    let kind = if input { "entrée" } else { "sortie" };
    let kind_cap = if input { "Entrée" } else { "Sortie" };
    let list: Vec<cpal::Device> = if input { host.input_devices()?.collect() } else { host.output_devices()?.collect() };
    let default = if input { host.default_input_device() } else { host.default_output_device() };
    if let Some(want) = name.filter(|n| !n.trim().is_empty()) {
        if let Some(d) = list.iter().find(|d| device_name(d) == want) {
            return Ok(d.clone());
        }
        let w = norm(want);
        let close = list.iter().find(|d| {
            let n = norm(&device_name(d));
            !w.is_empty() && (n == w || n.contains(&w) || w.contains(&n))
        });
        if let Some(d) = close {
            notes.push(format!("{kind_cap} « {want} » retrouvée sous le nom « {} »", device_name(d)));
            return Ok(d.clone());
        }
        if let Some(d) = default.clone().or_else(|| list.first().cloned()) {
            notes.push(format!("{kind_cap} « {want} » absente avec ce pilote : « {} » utilisée à la place", device_name(&d)));
            return Ok(d);
        }
        bail!("{kind} « {want} » introuvable et aucune autre disponible avec ce pilote");
    }
    default
        .or_else(|| list.first().cloned())
        .ok_or_else(|| anyhow!("aucune {kind} audio disponible avec ce pilote"))
}

fn format_rank(f: SampleFormat) -> u8 {
    match f {
        SampleFormat::F32 => 0,
        SampleFormat::I32 => 1,
        SampleFormat::I24 => 2,
        SampleFormat::F64 => 3,
        SampleFormat::I16 => 4,
        SampleFormat::U24 | SampleFormat::U32 | SampleFormat::I64 | SampleFormat::U64 => 5,
        SampleFormat::U16 => 6,
        SampleFormat::I8 | SampleFormat::U8 => 7,
        _ => 99,
    }
}

/// Choisit le meilleur format pour une fréquence donnée et assez de canaux.
fn pick_config(
    ranges: Vec<cpal::SupportedStreamConfigRange>,
    sr: u32,
    min_channels: usize,
) -> Option<(u16, SampleFormat)> {
    ranges
        .into_iter()
        .filter(|r| r.min_sample_rate() <= sr && r.max_sample_rate() >= sr && r.channels() as usize >= min_channels)
        .filter(|r| format_rank(r.sample_format()) < 99)
        .min_by_key(|r| (format_rank(r.sample_format()), r.channels()))
        .map(|r| (r.channels(), r.sample_format()))
}

impl Engine {
    pub fn new() -> Engine {
        Engine {
            streams: Vec::new(),
            cmd_tx: None,
            garbage_rx: None,
            meters: Arc::new(Meters::default()),
            controls: Arc::new(Controls::default()),
            error: Arc::new(Mutex::new(None)),
            running: None,
            #[cfg(test)]
            fake: None,
        }
    }

    /// Tests : fait tourner la vraie chaîne dans un thread qui imite les callbacks
    /// d'une carte son (bloc de `block` trames, entrée sinusoïdale).
    #[cfg(test)]
    pub fn start_fake(&mut self, sample_rate: u32, block: usize, slots: Vec<Box<AudioSlot>>) {
        self.stop();
        let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(256);
        let (garbage_tx, garbage_rx) = rtrb::RingBuffer::new(256);
        let (mut in_tx, in_rx) = rtrb::RingBuffer::<f32>::new(1 << 16);
        let mut chain = Vec::with_capacity(MAX_CHAIN);
        chain.extend(slots);
        let in_chunk = Arc::new(std::sync::atomic::AtomicUsize::new(block));
        let mut proc = Processor {
            chain,
            cmd_rx,
            garbage_tx,
            in_rx: Some(in_rx),
            l: vec![0.0; 4096],
            r: vec![0.0; 4096],
            meters: self.meters.clone(),
            controls: self.controls.clone(),
            max_block: 4096,
            sample_rate: sample_rate as f32,
            out_ch: 2,
            out_l: 0,
            out_r: 1,
            in_chunk,
            stage: crate::input_stage::InputStage::new(sample_rate, sample_rate, true),
            tone_phase: 0.0,
        };
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let h = std::thread::spawn(move || {
            let mut out = vec![0f32; block * 2];
            let mut phase = 0f32;
            let mut all_finite = true;
            while !stop2.load(Ordering::Relaxed) {
                for _ in 0..block {
                    let v = 0.3 * (phase * std::f32::consts::TAU).sin();
                    phase = (phase + 0.01).fract();
                    let _ = in_tx.push(v);
                    let _ = in_tx.push(v);
                }
                proc.callback(&mut out, block);
                all_finite &= out.iter().all(|x| x.is_finite());
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
            all_finite
        });
        self.cmd_tx = Some(cmd_tx);
        self.garbage_rx = Some(garbage_rx);
        self.fake = Some((stop, h));
        self.running = Some(Negotiated {
            out_dev: None,
            in_dev: None,
            sample_rate,
            max_block: 4096,
            out_device: "test".into(),
            out_channels: 2,
            out_format: SampleFormat::F32,
            in_device: None,
            in_channels: 2,
            in_format: SampleFormat::F32,
            in_rate: sample_rate,
            buffer: cpal::BufferSize::Fixed(block as u32),
            notes: Vec::new(),
            routing: (0, 1, 0, 1),
        });
    }

    /// Tests : arrête le thread de rendu et dit si toute la sortie était valide.
    #[cfg(test)]
    pub fn stop_fake(&mut self) -> bool {
        let ok = match self.fake.take() {
            Some((stop, h)) => {
                stop.store(true, Ordering::Relaxed);
                h.join().expect("le thread audio a paniqué")
            }
            None => true,
        };
        self.stop();
        ok
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Étape 1 : vérifie les périphériques et fixe fréquence/taille de bloc.
    pub fn negotiate(&self, s: &AudioSettings) -> Result<Negotiated> {
        let host = host_by_name(&s.host)?;
        let mut notes = Vec::new();
        let out = find_device(&host, s.output.as_deref(), false, &mut notes)?;
        let need_out = s.out_l.max(s.out_r) + 1;
        let out_ranges: Vec<_> = out.supported_output_configs()?.collect();

        // Fréquence : celle demandée, sinon (ou en « Auto ») celle du périphérique.
        let native = out.default_output_config().ok().map(|c| c.sample_rate());
        let mut sample_rate = if s.sample_rate == 0 { native.unwrap_or(48_000) } else { s.sample_rate };
        let mut picked = pick_config(out_ranges.clone(), sample_rate, need_out);
        if picked.is_none() {
            if let Some(rate) = native.into_iter().chain(COMMON_RATES).find(|&r| pick_config(out_ranges.clone(), r, need_out).is_some()) {
                if s.sample_rate != 0 {
                    notes.push(format!("Fréquence imposée par la sortie : {rate} Hz au lieu de {} Hz", s.sample_rate));
                }
                sample_rate = rate;
                picked = pick_config(out_ranges.clone(), rate, need_out);
            }
        }
        // Sortie avec moins de canaux que demandé : on se replie sur les premiers.
        let (mut out_l, mut out_r) = (s.out_l, s.out_r);
        if picked.is_none() {
            if let Some((c, f)) = pick_config(out_ranges.clone(), sample_rate, 1) {
                out_l = 0;
                out_r = if c > 1 { 1 } else { 0 };
                notes.push(format!("La sortie n'a que {c} canal(aux) : canaux {} et {} utilisés", out_l + 1, out_r + 1));
                picked = Some((c, f));
            }
        }
        let (out_channels, out_format) =
            picked.ok_or_else(|| anyhow!("la sortie « {} » n'accepte aucun format audio utilisable", device_name(&out)))?;

        let mut in_dev = None;
        let (mut in_device, mut in_channels, mut in_format, mut in_rate) = (None, 0, SampleFormat::F32, sample_rate);
        let (mut in_l, mut in_r) = (s.in_l, s.in_r);
        if s.input.is_some() {
            // ASIO : un seul pilote à la fois, l'entrée vient forcément du pilote de sortie.
            let d = if host.id().name().eq_ignore_ascii_case("asio") {
                out.clone()
            } else {
                find_device(&host, s.input.as_deref(), true, &mut notes)?
            };
            let ranges: Vec<_> = d.supported_input_configs()?.collect();
            let need_in = s.in_l.max(s.in_r) + 1;
            let in_native = d.default_input_config().ok().map(|c| c.sample_rate());
            // Même fréquence que la sortie si possible, sinon la sienne : RackLive rééchantillonne.
            let rates = std::iter::once(sample_rate).chain(in_native).chain(COMMON_RATES);
            let mut got = None;
            for need in [need_in, 1] {
                for rate in rates.clone() {
                    if let Some((c, f)) = pick_config(ranges.clone(), rate, need) {
                        got = Some((rate, c, f));
                        break;
                    }
                }
                if got.is_some() {
                    break;
                }
            }
            let (rate, c, f) = got.ok_or_else(|| anyhow!("l'entrée « {} » n'accepte aucun format audio utilisable", device_name(&d)))?;
            if (c as usize) < need_in {
                in_l = 0;
                in_r = 0;
                notes.push(format!("L'entrée n'a que {c} canal(aux) : canal 1 utilisé"));
            }
            if rate != sample_rate {
                notes.push(format!("Entrée à {rate} Hz, sortie à {sample_rate} Hz : conversion automatique"));
            }
            in_rate = rate;
            in_device = Some(device_name(&d));
            in_channels = c;
            in_format = f;
            in_dev = Some(d);
        }

        let buffer = if s.buffer == 0 { cpal::BufferSize::Default } else { cpal::BufferSize::Fixed(s.buffer) };
        // Le pilote peut livrer des blocs plus grands que demandé : on découpe
        // de toute façon en morceaux de `max_block` au maximum.
        let max_block = (s.buffer.max(512) as usize).next_power_of_two().max(1024);
        Ok(Negotiated {
            out_dev: Some(out.clone()),
            in_dev,
            sample_rate,
            max_block,
            out_device: device_name(&out),
            out_channels,
            out_format,
            in_device,
            in_channels,
            in_format,
            in_rate,
            buffer,
            notes,
            routing: (in_l, in_r, out_l, out_r),
        })
    }

    /// Étape 2 : ouvre les flux avec la chaîne de plugins déjà activée.
    pub fn start(&mut self, n: Negotiated, s: &AudioSettings, slots: Vec<Box<AudioSlot>>) -> Result<()> {
        self.stop();
        *self.error.lock() = None;
        self.meters.in_callbacks.store(0, Ordering::Relaxed);
        self.meters.in_channels.store(0, Ordering::Relaxed);
        for a in &self.meters.in_ch {
            a.store(0, Ordering::Relaxed);
        }
        let out = n.out_dev.clone().ok_or_else(|| anyhow!("aucune sortie"))?;

        let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(256);
        let (garbage_tx, garbage_rx) = rtrb::RingBuffer::new(256);

        // Tampon entre entrée et sortie (les deux flux ont chacun leur callback).
        let ring_frames = n.max_block * 16;
        let (_, mut in_rx) = rtrb::RingBuffer::<f32>::new(1);
        let in_chunk = Arc::new(std::sync::atomic::AtomicUsize::new(0));

        let mut streams = Vec::new();
        let err_slot = self.error.clone();
        let meters = self.meters.clone();
        let mk_err = move |e: cpal::Error| {
            if !is_fatal(e.kind()) {
                // Micro-coupure ou avertissement : on compte, le flux continue.
                meters.xruns.fetch_add(1, Ordering::Relaxed);
                return;
            }
            log::error!("erreur de flux audio : {e}");
            *err_slot.lock() = Some(format!("{e}"));
        };

        let has_input = n.in_dev.is_some();
        if let Some(dev) = n.in_dev.clone() {
            let (cl, cr, nch) = (n.routing.0, n.routing.1, n.in_channels as usize);
            self.meters.in_channels.store(nch as u32, Ordering::Relaxed);
            // Un tampon imposé peut être refusé par un pilote d'entrée différent de la sortie :
            // on retente alors avec celui du pilote (chaque essai a sa propre file).
            let mut attempts = vec![n.buffer];
            if !matches!(n.buffer, cpal::BufferSize::Default) {
                attempts.push(cpal::BufferSize::Default);
            }
            let mut opened = None;
            let mut last_err = anyhow!("entrée non ouverte");
            for buffer in attempts {
                let (tx, rx) = rtrb::RingBuffer::<f32>::new(ring_frames * 2);
                let cfg = cpal::StreamConfig { channels: n.in_channels, sample_rate: n.in_rate, buffer_size: buffer };
                match build_input(&dev, cfg, n.in_format, nch, cl, cr, tx, in_chunk.clone(), self.meters.clone(), mk_err.clone()) {
                    Ok(st) => {
                        opened = Some((st, rx));
                        break;
                    }
                    Err(e) => last_err = e,
                }
            }
            let (stream, rx) = opened.ok_or(last_err).context("ouverture de l'entrée audio")?;
            in_rx = rx;
            streams.push(stream);
        }

        let mut chain: Vec<Box<AudioSlot>> = Vec::with_capacity(MAX_CHAIN);
        chain.extend(slots);
        let mut proc = Processor {
            chain,
            cmd_rx,
            garbage_tx,
            in_rx: if has_input { Some(in_rx) } else { None },
            l: vec![0.0; n.max_block],
            r: vec![0.0; n.max_block],
            meters: self.meters.clone(),
            controls: self.controls.clone(),
            max_block: n.max_block,
            sample_rate: n.sample_rate as f32,
            out_ch: n.out_channels as usize,
            out_l: n.routing.2,
            out_r: n.routing.3,
            in_chunk,
            // ASIO : entrée et sortie partagent la même horloge et le même cycle.
            stage: crate::input_stage::InputStage::new(n.in_rate, n.sample_rate, s.host.eq_ignore_ascii_case("asio")),
            tone_phase: 0.0,
        };
        let out_cfg = cpal::StreamConfig { channels: n.out_channels, sample_rate: n.sample_rate, buffer_size: n.buffer };
        let fmt = n.out_format;
        let err2 = mk_err.clone();
        let stream = out
            .build_output_stream_raw(
                out_cfg,
                fmt,
                move |data: &mut cpal::Data, _| proc.render(data),
                err2,
                None,
            )
            .context("ouverture de la sortie audio")?;
        streams.push(stream);

        for st in &streams {
            st.play().context("démarrage du flux audio")?;
        }
        self.streams = streams;
        self.cmd_tx = Some(cmd_tx);
        self.garbage_rx = Some(garbage_rx);
        self.running = Some(n);
        Ok(())
    }

    pub fn stop(&mut self) {
        // Détruire les flux arrête les callbacks ; la chaîne audio est libérée avec eux.
        self.streams.clear();
        self.cmd_tx = None;
        self.garbage_rx = None;
        self.running = None;
    }

    /// Envoie une commande au thread audio. Renvoie le slot si le moteur est arrêté.
    pub fn send(&mut self, cmd: Command) -> Result<(), Command> {
        match &mut self.cmd_tx {
            Some(tx) => tx.push(cmd).map_err(|rtrb::PushError::Full(c)| c),
            None => Err(cmd),
        }
    }

    /// Récupère les slots retirés de la chaîne par le thread audio.
    pub fn collect_garbage(&mut self) -> Vec<Box<AudioSlot>> {
        let mut v = Vec::new();
        if let Some(rx) = &mut self.garbage_rx {
            while let Ok(s) = rx.pop() {
                v.push(s);
            }
        }
        v
    }
}

#[allow(clippy::too_many_arguments)]
fn build_input(
    dev: &cpal::Device,
    cfg: cpal::StreamConfig,
    fmt: SampleFormat,
    nch: usize,
    cl: usize,
    cr: usize,
    mut tx: rtrb::Producer<f32>,
    in_chunk: Arc<std::sync::atomic::AtomicUsize>,
    meters: Arc<Meters>,
    err: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<cpal::Stream> {
    let mut seen = 0u32;
    let cb = move |data: &cpal::Data, _: &cpal::InputCallbackInfo| {
        if nch > 0 {
            // Les premiers paquets d'un flux sont souvent anormalement gros :
            // on ne les compte pas, et on plafonne l'estimation.
            if seen >= 8 {
                in_chunk.fetch_max((data.len() / nch).min(4096), Ordering::Relaxed);
            } else {
                seen += 1;
            }
        }
        macro_rules! go {
            ($t:ty) => {
                if let Some(buf) = data.as_slice::<$t>() {
                    push_input(buf, nch, cl, cr, &mut tx, &meters);
                }
            };
        }
        match data.sample_format() {
            SampleFormat::F32 => go!(f32),
            SampleFormat::F64 => go!(f64),
            SampleFormat::I16 => go!(i16),
            SampleFormat::I24 => go!(cpal::I24),
            SampleFormat::I32 => go!(i32),
            SampleFormat::U16 => go!(u16),
            SampleFormat::I8 => go!(i8),
            SampleFormat::U8 => go!(u8),
            SampleFormat::I64 => go!(i64),
            SampleFormat::U24 => go!(cpal::U24),
            SampleFormat::U32 => go!(u32),
            SampleFormat::U64 => go!(u64),
            _ => {}
        }
    };
    Ok(dev.build_input_stream_raw(cfg, fmt, cb, err, None)?)
}

/// Une erreur de flux est-elle une vraie panne (redémarrage nécessaire) ?
/// Les micro-coupures et le refus de priorité temps réel n'arrêtent pas le son.
pub fn is_fatal(k: cpal::ErrorKind) -> bool {
    !matches!(k, cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied)
}

fn push_input<T: SizedSample>(buf: &[T], nch: usize, cl: usize, cr: usize, tx: &mut rtrb::Producer<f32>, meters: &Meters)
where
    f32: FromSample<T>,
{
    if nch == 0 {
        return;
    }
    meters.in_callbacks.fetch_add(1, Ordering::Relaxed);
    let frames = buf.len() / nch;
    // Crête de chaque canal (pour trouver où arrive vraiment le micro).
    let mut peaks = [0f32; MAX_IN_CH];
    let watched = nch.min(MAX_IN_CH);
    for f in 0..frames {
        let base = f * nch;
        for (c, pk) in peaks.iter_mut().enumerate().take(watched) {
            let v = f32::from_sample(buf[base + c]).abs();
            if v > *pk {
                *pk = v;
            }
        }
    }
    for (c, pk) in peaks.iter().enumerate().take(watched) {
        store_max(&meters.in_ch[c], *pk);
    }
    // Si le tampon déborde (la sortie ne consomme plus), on jette l'excédent.
    let room = tx.slots() / 2;
    for f in 0..frames.min(room) {
        let base = f * nch;
        let l = f32::from_sample(buf[base + cl.min(nch - 1)]);
        let r = f32::from_sample(buf[base + cr.min(nch - 1)]);
        let _ = tx.push(l);
        let _ = tx.push(r);
    }
}

// ---------------------------------------------------------------------------
// Thread audio
// ---------------------------------------------------------------------------

struct Processor {
    chain: Vec<Box<AudioSlot>>,
    cmd_rx: rtrb::Consumer<Command>,
    garbage_tx: rtrb::Producer<Box<AudioSlot>>,
    in_rx: Option<rtrb::Consumer<f32>>,
    l: Vec<f32>,
    r: Vec<f32>,
    meters: Arc<Meters>,
    controls: Arc<Controls>,
    max_block: usize,
    sample_rate: f32,
    out_ch: usize,
    out_l: usize,
    out_r: usize,
    /// Plus gros paquet d'entrée observé (en trames).
    in_chunk: Arc<std::sync::atomic::AtomicUsize>,
    /// Liaison entrée → sortie (copie directe ou rééchantillonnage).
    stage: crate::input_stage::InputStage,
    /// Phase du signal de test.
    tone_phase: f32,
}

#[inline]
fn denormals_off() {
    #[cfg(target_arch = "x86_64")]
    #[allow(deprecated)]
    unsafe {
        use std::arch::x86_64::{_mm_getcsr, _mm_setcsr};
        // FTZ (bit 15) + DAZ (bit 6) : évite les pics CPU sur les sons très faibles.
        _mm_setcsr(_mm_getcsr() | 0x8040);
    }
}

impl Processor {
    fn handle_commands(&mut self) {
        while let Ok(cmd) = self.cmd_rx.pop() {
            match cmd {
                Command::Insert(slot) => {
                    if self.chain.len() < self.chain.capacity() {
                        self.chain.push(slot);
                    } else {
                        let _ = self.garbage_tx.push(slot);
                    }
                }
                Command::Remove(uid) => {
                    if let Some(i) = self.chain.iter().position(|s| s.uid == uid) {
                        let s = self.chain.remove(i);
                        if let Err(rtrb::PushError::Full(s)) = self.garbage_tx.push(s) {
                            // Ne devrait jamais arriver (file de 256) : on garde le slot
                            // désactivé plutôt que de libérer de la mémoire ici.
                            s.flags.bypass.store(true, Ordering::Relaxed);
                            self.chain.push(s);
                        }
                    }
                }
                Command::Order(order, len) => {
                    // Tri par sélection en place : pas d'allocation, chaîne courte.
                    let mut pos = 0;
                    for uid in &order[..len.min(MAX_CHAIN)] {
                        if let Some(i) = self.chain[pos..].iter().position(|s| s.uid == *uid) {
                            self.chain.swap(pos, pos + i);
                            pos += 1;
                        }
                    }
                }
            }
        }
    }

    fn render(&mut self, data: &mut cpal::Data) {
        let total = if self.out_ch == 0 { 0 } else { data.len() / self.out_ch };
        macro_rules! go {
            ($t:ty) => {
                if let Some(buf) = data.as_slice_mut::<$t>() {
                    self.callback(buf, total);
                }
            };
        }
        match data.sample_format() {
            SampleFormat::F32 => go!(f32),
            SampleFormat::F64 => go!(f64),
            SampleFormat::I16 => go!(i16),
            SampleFormat::I24 => go!(cpal::I24),
            SampleFormat::I32 => go!(i32),
            SampleFormat::U16 => go!(u16),
            SampleFormat::I8 => go!(i8),
            SampleFormat::U8 => go!(u8),
            SampleFormat::I64 => go!(i64),
            SampleFormat::U24 => go!(cpal::U24),
            SampleFormat::U32 => go!(u32),
            SampleFormat::U64 => go!(u64),
            _ => {}
        }
    }

    /// Tout le travail d'un callback de sortie (aussi utilisé tel quel par les tests).
    fn callback<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T], total: usize) {
        denormals_off();
        let t0 = Instant::now();
        self.handle_commands();
        self.render_typed(out, total);
        let budget = total as f32 / self.sample_rate;
        if budget > 0.0 {
            let load = t0.elapsed().as_secs_f32() / budget;
            let prev = load_f32(&self.meters.cpu);
            self.meters.cpu.store((prev * 0.9 + load * 0.1).to_bits(), Ordering::Relaxed);
        }
        self.meters.callbacks.fetch_add(1, Ordering::Relaxed);
    }

    fn render_typed<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T], total: usize) {
        let in_gain = load_f32(&self.controls.in_gain);
        let out_gain = load_f32(&self.controls.out_gain);
        let mute = self.controls.mute.load(Ordering::Relaxed);

        let use_input = match &mut self.in_rx {
            Some(rx) => {
                let chunk = self.in_chunk.load(Ordering::Relaxed);
                self.stage.begin(rx, chunk, total, &self.meters.underruns)
            }
            None => false,
        };

        let mut done = 0;
        while done < total {
            let n = (total - done).min(self.max_block);
            let (l, r) = (&mut self.l[..n], &mut self.r[..n]);

            match &mut self.in_rx {
                Some(rx) if use_input => {
                    self.stage.read(rx, l, r);
                    if in_gain != 1.0 {
                        for i in 0..n {
                            l[i] *= in_gain;
                            r[i] *= in_gain;
                        }
                    }
                }
                _ => {
                    l.fill(0.0);
                    r.fill(0.0);
                }
            }
            if self.controls.test_tone.load(Ordering::Relaxed) {
                let step = 440.0 / self.sample_rate;
                for i in 0..n {
                    let v = 0.25 * (self.tone_phase * std::f32::consts::TAU).sin() * in_gain;
                    self.tone_phase = (self.tone_phase + step).fract();
                    l[i] = v;
                    r[i] = v;
                }
            }
            store_max(&self.meters.in_l, peak(l));
            store_max(&self.meters.in_r, peak(r));

            for slot in self.chain.iter_mut() {
                slot.process(l, r, n);
            }

            for i in 0..n {
                let mut a = l[i] * out_gain;
                let mut b = r[i] * out_gain;
                if !a.is_finite() || mute {
                    a = 0.0;
                }
                if !b.is_finite() || mute {
                    b = 0.0;
                }
                // Limite dure de sécurité à +12 dBFS pour protéger le matériel.
                l[i] = a.clamp(-4.0, 4.0);
                r[i] = b.clamp(-4.0, 4.0);
            }
            store_max(&self.meters.out_l, peak(l));
            store_max(&self.meters.out_r, peak(r));

            let silence = T::EQUILIBRIUM;
            for i in 0..n {
                let frame = &mut out[(done + i) * self.out_ch..(done + i + 1) * self.out_ch];
                for (c, s) in frame.iter_mut().enumerate() {
                    *s = if c == self.out_l {
                        T::from_sample(l[i])
                    } else if c == self.out_r {
                        T::from_sample(r[i])
                    } else {
                        silence
                    };
                }
            }
            done += n;
        }
    }
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

/// Lit et remet à zéro un vu-mètre crête (côté interface).
pub fn take_peak(a: &AtomicU32) -> f32 {
    f32::from_bits(a.swap(0, Ordering::Relaxed))
}

pub fn cpu_load(m: &Meters) -> f32 {
    load_f32(&m.cpu)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vst::module;
    use crate::vst::plugin::PluginInstance;

    fn test_plugin() -> Option<crate::vst::module::ClassEntry> {
        let p = std::env::var("RACKLIVE_TEST_PLUGIN").ok()?;
        module::load(std::path::Path::new(&p)).ok()?.classes().into_iter().next()
    }

    fn processor(
        in_rx: Option<rtrb::Consumer<f32>>,
    ) -> (Processor, rtrb::Producer<Command>, rtrb::Consumer<Box<AudioSlot>>) {
        let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(64);
        let (garbage_tx, garbage_rx) = rtrb::RingBuffer::new(64);
        let p = Processor {
            chain: Vec::with_capacity(MAX_CHAIN),
            cmd_rx,
            garbage_tx,
            in_rx,
            l: vec![0.0; 1024],
            r: vec![0.0; 1024],
            meters: Arc::new(Meters::default()),
            controls: Arc::new(Controls::default()),
            max_block: 1024,
            sample_rate: 48_000.0,
            out_ch: 4,
            out_l: 2,
            out_r: 3,
            in_chunk: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            stage: crate::input_stage::InputStage::new(48_000, 48_000, true),
            tone_phase: 0.0,
        };
        (p, cmd_tx, garbage_rx)
    }

    #[test]
    fn routing_formats_and_chain_commands() {
        let Some(entry) = test_plugin() else {
            eprintln!("RACKLIVE_TEST_PLUGIN non défini : test ignoré");
            return;
        };
        // Entrée : 3000 trames constantes L=0.5 R=-0.25.
        let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(16384);
        for _ in 0..3000 {
            tx.push(0.5).unwrap();
            tx.push(-0.25).unwrap();
        }
        let (mut p, mut cmd, mut garbage) = processor(Some(rx));

        // Sans plugin, 4 canaux de sortie, routage sur 3/4, format f32 ; bloc > max_block (découpage).
        let mut out = vec![9.0f32; 4 * 1500];
        p.render_typed(&mut out, 1500);
        assert_eq!(out[0], 0.0);
        assert_eq!(out[1], 0.0);
        assert_eq!(out[2], 0.5);
        assert_eq!(out[3], -0.25);
        assert_eq!(out[4 * 1499 + 2], 0.5);

        // Deux plugins de gain dans la chaîne.
        let mut a = PluginInstance::load(&entry, 10).unwrap();
        let mut b = PluginInstance::load(&entry, 20).unwrap();
        let sa = a.activate(48_000.0, 1024).unwrap();
        let sb = b.activate(48_000.0, 1024).unwrap();
        assert!(cmd.push(Command::Insert(Box::new(sa))).is_ok());
        assert!(cmd.push(Command::Insert(Box::new(sb))).is_ok());
        // Paramètre « depuis l'interface » : gain 0.5 sur A.
        let _ = a.shared.to_audio.lock().push((0, 0.5));
        let mut out16 = vec![0i16; 4 * 256];
        for _ in 0..256 {
            tx.push(0.5).unwrap();
            tx.push(-0.25).unwrap();
        }
        p.handle_commands();
        p.render_typed(&mut out16, 256);
        assert_eq!(p.chain.len(), 2);
        let expect = (0.5f32 * 0.5 * i16::MAX as f32) as i32;
        assert!((out16[2] as i32 - expect).abs() <= 2, "i16 : {} vs {}", out16[2], expect);

        // Réordonnancement : B puis A.
        let mut order = [0u64; MAX_CHAIN];
        order[0] = 20;
        order[1] = 10;
        assert!(cmd.push(Command::Order(order, 2)).is_ok());
        p.handle_commands();
        assert_eq!(p.chain[0].uid, 20);
        assert_eq!(p.chain[1].uid, 10);

        // Bypass de A : signal intact. Format i32.
        a.flags.bypass.store(true, Ordering::Relaxed);
        let mut feed = |tx: &mut rtrb::Producer<f32>, n: usize| {
            for _ in 0..n {
                let _ = tx.push(0.5);
                let _ = tx.push(-0.25);
            }
        };
        feed(&mut tx, 64);
        let mut out32 = vec![0i32; 4 * 64];
        p.render_typed(&mut out32, 64);
        let v = out32[2] as f64 / i32::MAX as f64;
        assert!((v - 0.5).abs() < 1e-3, "i32 : {v}");
        a.flags.bypass.store(false, Ordering::Relaxed);

        // Suspension (utilisée pendant le rappel de snapshot) : passage direct + accusé de réception.
        a.flags.suspend_req.store(true, Ordering::Release);
        let mut outf = vec![0f32; 4 * 64];
        feed(&mut tx, 64);
        p.render_typed(&mut outf, 64);
        assert!(a.flags.suspend_ack.load(Ordering::Acquire));
        assert!((outf[2] - 0.5).abs() < 1e-6);
        a.flags.suspend_req.store(false, Ordering::Release);

        // Mute et protection NaN.
        p.controls.mute.store(true, Ordering::Relaxed);
        feed(&mut tx, 64);
        p.render_typed(&mut outf, 64);
        assert!(outf.iter().all(|&x| x == 0.0));
        p.controls.mute.store(false, Ordering::Relaxed);

        // Retrait : le slot revient par la file « garbage ».
        assert!(cmd.push(Command::Remove(10)).is_ok());
        p.handle_commands();
        assert_eq!(p.chain.len(), 1);
        let back = garbage.pop().expect("slot renvoyé");
        assert_eq!(back.uid, 10);
        drop(back);
        a.deactivate();

        // Sous-alimentation de l'entrée : silence + compteur, pas de plantage.
        let mut big = vec![0f32; 4 * 1024];
        for _ in 0..6 {
            p.render_typed(&mut big, 1024);
        }
        assert!(p.meters.underruns.load(Ordering::Relaxed) > 0);
        drop(p);
        b.deactivate();

        // Réglage fait pendant que l'audio est arrêté : appliqué au redémarrage.
        unsafe {
            use vst3::Steinberg::Vst::{IComponentHandler, IComponentHandlerTrait};
            let _ = (std::mem::size_of::<IComponentHandler>(),);
            let h = crate::vst::host_objects::ComponentHandler { shared: b.shared.clone() };
            h.performEdit(0, 0.25);
        }
        let mut slot = b.activate(48_000.0, 1024).unwrap();
        let mut l = vec![1.0f32; 64];
        let mut r = vec![1.0f32; 64];
        slot.process(&mut l, &mut r, 64);
        assert!((l[0] - 0.25).abs() < 1e-6, "réglage hors ligne non appliqué : {}", l[0]);
        drop(slot);
        b.deactivate();
    }

    #[test]
    fn only_real_failures_restart_audio() {
        use cpal::ErrorKind::*;
        assert!(!is_fatal(Xrun), "une micro-coupure ne doit jamais arrêter l'audio");
        assert!(!is_fatal(RealtimeDenied));
        for k in [DeviceNotAvailable, StreamInvalidated, DeviceChanged, BackendError] {
            assert!(is_fatal(k), "{k:?} doit relancer le flux");
        }
    }
}
