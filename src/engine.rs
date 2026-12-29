//! Moteur audio : flux d'entrée/sortie (WASAPI ou ASIO via cpal), conversion
//! des formats d'échantillons, racks de plugins calculés dans le thread audio.
//!
//! Chaque rack lit un canal (ou une paire) parmi toutes les entrées de la carte,
//! traite sa chaîne, puis s'ajoute aux sorties choisies : une même entrée peut
//! alimenter plusieurs racks, plusieurs racks peuvent finir sur la même sortie.
//! Un retard par sortie de rack permet d'aligner les racks rapides sur les lents.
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
use gaudio_micro::lien::{Emetteur, Lien, RetourBrut};

pub const MAX_CHAIN: usize = 64;
/// Nombre de canaux d'entrée surveillés individuellement (diagnostic).
pub const MAX_IN_CH: usize = 64;
/// Racks calculés au plus.
pub const MAX_RACKS: usize = 64;
/// Paires de sortie par rack.
pub const MAX_OUTS: usize = 8;
/// Sorties « Micro Windows » au plus.
pub const MAX_MICROS: usize = gaudio_micro::installation::MAX;
/// Les canaux de sortie à partir d'ici ne sont pas ceux de la carte : le Micro Windows `k`
/// occupe les canaux `MICRO_BASE + 2k` et `MICRO_BASE + 2k + 1`.
pub const MICRO_BASE: usize = 10_000;
/// Retard d'alignement maximal, en échantillons (0,68 s à 48 kHz).
pub const MAX_DELAY: usize = 1 << 15;
/// Canaux de sortie de la carte réglables un par un (volume, muet, vu-mètre).
pub const MAX_CARD_OUT: usize = 128;
/// Places des réglages de sortie : les canaux de la carte, puis deux par Micro Windows.
pub const BUS_SLOTS: usize = MAX_CARD_OUT + 2 * MAX_MICROS;

/// Place d'un canal de sortie (numérotation des branchements) dans les réglages de sortie.
pub fn bus_slot(ch: usize) -> Option<usize> {
    if ch >= MICRO_BASE {
        let k = ch - MICRO_BASE;
        (k < 2 * MAX_MICROS).then_some(MAX_CARD_OUT + k)
    } else {
        (ch < MAX_CARD_OUT).then_some(ch)
    }
}

/// Gain linéaire d'un niveau en dB (−60 dB et moins : silence).
#[inline]
fn gain_of(db: f32) -> f32 {
    if db <= -59.95 {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AudioSettings {
    pub host: String,
    pub input: Option<String>,
    pub output: Option<String>,
    pub sample_rate: u32,
    /// 0 = taille par défaut du pilote.
    pub buffer: u32,
    /// Canaux de la version 0.6 (un seul rack) : repris par « Rack 1 » à l'ouverture.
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

/// Branchements d'un rack : canaux d'entrée (gauche, droite ; égaux = mono) et paires de sortie.
/// Une paire dont les deux canaux sont égaux est une sortie mono.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Route {
    pub in_l: usize,
    pub in_r: usize,
    pub outs: [(usize, usize); MAX_OUTS],
    pub n_outs: usize,
}

impl Route {
    pub fn new(in_l: usize, in_r: usize, outs: &[(usize, usize)]) -> Route {
        let mut r = Route { in_l, in_r, ..Default::default() };
        for (k, o) in outs.iter().take(MAX_OUTS).enumerate() {
            r.outs[k] = *o;
            r.n_outs = k + 1;
        }
        r
    }
}

pub enum Command {
    /// Ajoute un slot en fin de chaîne d'un rack.
    Insert(u64, Box<AudioSlot>),
    /// Retire un slot, quel que soit son rack (renvoyé par la file « garbage »).
    Remove(u64),
    /// Impose l'ordre de la chaîne d'un rack (liste d'identifiants, sans allocation).
    Order(u64, [u64; MAX_CHAIN], usize),
    /// Ajoute un rack déjà préparé (tampons alloués hors du thread audio).
    AddRack(Box<RackDsp>),
    /// Retire un rack (renvoyé par la file « garbage », avec ses slots).
    RemoveRack(u64),
    Route(u64, Route),
    /// Retard de chaque paire de sortie du rack (alignement), en échantillons.
    Delays(u64, [u32; MAX_OUTS]),
    /// Branche (ou débranche) un Micro Windows ; l'ancien est rendu par la file « garbage ».
    Micro(usize, Option<Box<Emetteur>>),
}

/// Ce que le thread audio rend à l'interface pour libération.
pub enum Garbage {
    Slot(Box<AudioSlot>),
    Rack(Box<RackDsp>),
    Micro(Box<Emetteur>),
}

pub struct Meters {
    /// Crêtes de l'ensemble des racks (mode scène).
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
    /// Crête de chaque canal de sortie après son volume et celui du maître (voir `bus_slot`).
    pub bus_peak: [AtomicU32; BUS_SLOTS],
    /// Erreur interne dans le fil audio : il joue du silence jusqu'au redémarrage du son.
    pub broken: AtomicBool,
}

impl Default for Meters {
    fn default() -> Self {
        Meters {
            in_l: AtomicU32::new(0),
            in_r: AtomicU32::new(0),
            out_l: AtomicU32::new(0),
            out_r: AtomicU32::new(0),
            cpu: AtomicU32::new(0),
            underruns: AtomicU32::new(0),
            xruns: AtomicU32::new(0),
            callbacks: AtomicU64::new(0),
            in_ch: std::array::from_fn(|_| AtomicU32::new(0)),
            in_callbacks: AtomicU64::new(0),
            in_channels: AtomicU32::new(0),
            bus_peak: std::array::from_fn(|_| AtomicU32::new(0)),
            broken: AtomicBool::new(false),
        }
    }
}

/// Commandes générales.
pub struct Controls {
    /// Coupe toutes les sorties.
    pub mute: AtomicBool,
    /// Remplace l'entrée de chaque rack par un signal de test (440 Hz, environ -12 dBFS).
    pub test_tone: AtomicBool,
    /// Volume général (dB, bits d'un f32), sur toutes les sorties.
    pub master_db: AtomicU32,
    /// Maître : chaque paire de sortie passe en mono (gauche + droite).
    pub mono: AtomicBool,
    /// Maître : tout baisse de 20 dB.
    pub dim: AtomicBool,
    /// Volume de chaque canal de sortie (dB, bits d'un f32 ; voir `bus_slot`).
    pub bus_db: [AtomicU32; BUS_SLOTS],
    /// Canal de sortie coupé.
    pub bus_mute: [AtomicBool; BUS_SLOTS],
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            mute: AtomicBool::new(false),
            test_tone: AtomicBool::new(false),
            master_db: AtomicU32::new(0.0f32.to_bits()),
            mono: AtomicBool::new(false),
            dim: AtomicBool::new(false),
            bus_db: std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits())),
            bus_mute: std::array::from_fn(|_| AtomicBool::new(false)),
        }
    }
}

/// Atténuation du bouton « Atténuer » du maître.
pub const DIM_DB: f32 = -20.0;

/// Commandes et mesures d'un rack, partagées entre l'interface et le thread audio.
pub struct RackControls {
    pub in_gain: AtomicU32,
    pub out_gain: AtomicU32,
    /// Éteint : la chaîne est contournée, le signal passe tel quel.
    pub on: AtomicBool,
    pub mute: AtomicBool,
    pub solo: AtomicBool,
    pub in_l: AtomicU32,
    pub in_r: AtomicU32,
    pub out_l: AtomicU32,
    pub out_r: AtomicU32,
    /// Part du temps disponible prise par ce rack (lissée).
    pub cpu: AtomicU32,
    /// Gain envoyé vers chaque sortie, dans l'ordre des branchements.
    pub send: [AtomicU32; MAX_OUTS],
}

impl Default for RackControls {
    fn default() -> Self {
        RackControls {
            in_gain: AtomicU32::new(1.0f32.to_bits()),
            out_gain: AtomicU32::new(1.0f32.to_bits()),
            on: AtomicBool::new(true),
            mute: AtomicBool::new(false),
            solo: AtomicBool::new(false),
            in_l: AtomicU32::new(0),
            in_r: AtomicU32::new(0),
            out_l: AtomicU32::new(0),
            out_r: AtomicU32::new(0),
            cpu: AtomicU32::new(0),
            send: std::array::from_fn(|_| AtomicU32::new(1.0f32.to_bits())),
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
    /// Identifiant Windows de l'entrée (« {…} »), hors ASIO.
    pub in_endpoint: Option<String>,
    pub in_channels: u16,
    pub in_format: SampleFormat,
    /// Fréquence du flux d'entrée (rééchantillonnée vers `sample_rate` si différente).
    pub in_rate: u32,
    pub buffer: cpal::BufferSize,
    /// Ajustements faits automatiquement, à montrer à l'utilisateur.
    pub notes: Vec<String>,
}

pub struct Engine {
    streams: Vec<cpal::Stream>,
    cmd_tx: Option<rtrb::Producer<Command>>,
    garbage_rx: Option<rtrb::Consumer<Garbage>>,
    pub meters: Arc<Meters>,
    pub controls: Arc<Controls>,
    pub error: Arc<Mutex<Option<String>>>,
    pub running: Option<Negotiated>,
    /// N'ouvrir que les canaux demandés par les racks (le pilote a refusé de tous les ouvrir).
    pub few_channels: bool,
    /// Redémarrage automatique : seulement la carte choisie, jamais une autre à sa place.
    pub exact_device: bool,
    /// Le dernier accord ouvre plus de canaux que les racks n'en demandent.
    pub extra_channels: bool,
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
fn find_device(host: &cpal::Host, name: Option<&str>, input: bool, exact: bool, notes: &mut Vec<String>) -> Result<cpal::Device> {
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
        if exact {
            bail!("{kind} « {want} » absente : Rack Live attend son retour");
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

/// Choisit le meilleur format pour une fréquence donnée et assez de canaux. Tous les canaux de la
/// carte sont ouverts (un pilote ASIO en propose de 1 à N) : chaque entrée et chaque sortie peut
/// être branchée sans relancer l'audio. `few` : seulement les canaux demandés.
fn pick_config(
    ranges: Vec<cpal::SupportedStreamConfigRange>,
    sr: u32,
    min_channels: usize,
    few: bool,
) -> Option<(u16, SampleFormat)> {
    ranges
        .into_iter()
        .filter(|r| r.min_sample_rate() <= sr && r.max_sample_rate() >= sr && r.channels() as usize >= min_channels)
        .filter(|r| format_rank(r.sample_format()) < 99)
        .min_by_key(|r| {
            let c = r.channels() as usize;
            // Au-delà de ce que l'on sait régler, le moins possible de canaux en trop.
            (format_rank(r.sample_format()), if c <= MAX_CARD_OUT && !few { (0, MAX_CARD_OUT - c) } else { (1, c) })
        })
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
            few_channels: false,
            exact_device: false,
            extra_channels: false,
            #[cfg(test)]
            fake: None,
        }
    }

    /// Tests : fait tourner les vrais racks dans un thread qui imite les callbacks
    /// d'une carte son (bloc de `block` trames, entrée stéréo sinusoïdale).
    #[cfg(test)]
    pub fn start_fake(&mut self, sample_rate: u32, block: usize, racks: Vec<Box<RackDsp>>) {
        self.stop();
        let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(256);
        let (garbage_tx, garbage_rx) = rtrb::RingBuffer::new(256);
        let (mut in_tx, in_rx) = rtrb::RingBuffer::<f32>::new(1 << 16);
        let mut proc = Processor::new(
            racks,
            cmd_rx,
            garbage_tx,
            Some(in_rx),
            2,
            2,
            4096,
            sample_rate,
            self.meters.clone(),
            self.controls.clone(),
            Arc::new(std::sync::atomic::AtomicUsize::new(block)),
            crate::input_stage::InputStage::new(sample_rate, sample_rate, true, 2),
        );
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
            in_endpoint: None,
            in_channels: 2,
            in_format: SampleFormat::F32,
            in_rate: sample_rate,
            buffer: cpal::BufferSize::Fixed(block as u32),
            notes: Vec::new(),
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
    /// `need_in` / `need_out` : nombre de canaux que les racks utilisent.
    pub fn negotiate(&mut self, s: &AudioSettings, need_in: usize, need_out: usize) -> Result<Negotiated> {
        let few = self.few_channels;
        self.extra_channels = false;
        let host = host_by_name(&s.host)?;
        let mut notes = Vec::new();
        let out = find_device(&host, s.output.as_deref(), false, self.exact_device, &mut notes)?;
        let need_out = need_out.max(1);
        let out_ranges: Vec<_> = out.supported_output_configs()?.collect();

        // Fréquence : celle demandée, sinon (ou en « Auto ») celle du périphérique.
        let native = out.default_output_config().ok().map(|c| c.sample_rate());
        let mut sample_rate = if s.sample_rate == 0 { native.unwrap_or(48_000) } else { s.sample_rate };
        let mut picked = pick_config(out_ranges.clone(), sample_rate, need_out, few);
        if picked.is_none() {
            if let Some(rate) = native.into_iter().chain(COMMON_RATES).find(|&r| pick_config(out_ranges.clone(), r, need_out, few).is_some()) {
                if s.sample_rate != 0 {
                    notes.push(format!("Fréquence imposée par la sortie : {rate} Hz au lieu de {} Hz", s.sample_rate));
                }
                sample_rate = rate;
                picked = pick_config(out_ranges.clone(), rate, need_out, few);
            }
        }
        // Sortie avec moins de canaux que les racks n'en demandent : ceux au-delà restent muets.
        if picked.is_none() {
            if let Some((c, f)) = pick_config(out_ranges.clone(), sample_rate, 1, false) {
                notes.push(format!("La sortie n'a que {c} canal(aux) : les racks branchés au-delà restent muets"));
                picked = Some((c, f));
            }
        }
        let (out_channels, out_format) =
            picked.ok_or_else(|| anyhow!("la sortie « {} » n'accepte aucun format audio utilisable", device_name(&out)))?;

        let mut in_dev = None;
        let mut in_endpoint = None;
        let (mut in_device, mut in_channels, mut in_format, mut in_rate) = (None, 0, SampleFormat::F32, sample_rate);
        if s.input.is_some() {
            // ASIO : un seul pilote à la fois, l'entrée vient forcément du pilote de sortie.
            let d = if host.id().name().eq_ignore_ascii_case("asio") {
                out.clone()
            } else {
                find_device(&host, s.input.as_deref(), true, self.exact_device, &mut notes)?
            };
            let ranges: Vec<_> = d.supported_input_configs()?.collect();
            let need_in = need_in.max(1);
            let in_native = d.default_input_config().ok().map(|c| c.sample_rate());
            // Même fréquence que la sortie si possible, sinon la sienne : RackLive rééchantillonne.
            let rates = std::iter::once(sample_rate).chain(in_native).chain(COMMON_RATES);
            let mut got = None;
            for need in [need_in, 1] {
                for rate in rates.clone() {
                    if let Some((c, f)) = pick_config(ranges.clone(), rate, need, few && need == need_in) {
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
                notes.push(format!("L'entrée n'a que {c} canal(aux) : les racks branchés au-delà reçoivent du silence"));
            }
            if rate != sample_rate {
                notes.push(format!("Entrée à {rate} Hz, sortie à {sample_rate} Hz : conversion automatique"));
            }
            in_rate = rate;
            in_device = Some(device_name(&d));
            if !host.id().name().eq_ignore_ascii_case("asio") {
                // « {0.0.1.00000000}.{xxxxxxxx-…} » : la deuxième partie désigne l'entrée.
                in_endpoint = d.id().ok().and_then(|i| i.id().rsplit_once('.').map(|(_, g)| g.to_lowercase()));
            }
            in_channels = c;
            in_format = f;
            in_dev = Some(d);
        }

        let buffer = if s.buffer == 0 { cpal::BufferSize::Default } else { cpal::BufferSize::Fixed(s.buffer) };
        // Le pilote peut livrer des blocs plus grands que demandé : on découpe
        // de toute façon en morceaux de `max_block` au maximum.
        let max_block = (s.buffer.max(512) as usize).next_power_of_two().max(1024);
        self.extra_channels = !few && (out_channels as usize > need_out || in_channels as usize > need_in.max(1));
        Ok(Negotiated {
            out_dev: Some(out.clone()),
            in_dev,
            sample_rate,
            max_block,
            out_device: device_name(&out),
            out_channels,
            out_format,
            in_device,
            in_endpoint,
            in_channels,
            in_format,
            in_rate,
            buffer,
            notes,
        })
    }

    /// Étape 2 : ouvre les flux avec les racks déjà préparés (plugins activés).
    /// `micros` : sorties Micro Windows à alimenter. `brut` : l'entrée ouverte porte aussi un Micro
    /// Windows, il faut y lire le micro brut et non notre propre son.
    pub fn start(&mut self, n: Negotiated, s: &AudioSettings, racks: Vec<Box<RackDsp>>, micros: Micros, brut: Option<Arc<Lien>>) -> Result<()> {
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
        // Il transporte tous les canaux de l'entrée : changer le branchement d'un rack
        // ne demande pas de rouvrir la carte.
        let ring_frames = n.max_block * 16;
        let in_ch = if n.in_dev.is_some() { n.in_channels as usize } else { 0 };
        let mut in_rx = None;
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
            *err_slot.lock() = Some(plain_kind(e.kind()).to_string());
        };

        if let Some(dev) = n.in_dev.clone() {
            self.meters.in_channels.store(in_ch as u32, Ordering::Relaxed);
            // Un tampon imposé peut être refusé par un pilote d'entrée différent de la sortie :
            // on retente alors avec celui du pilote (chaque essai a sa propre file).
            let mut attempts = vec![n.buffer];
            if !matches!(n.buffer, cpal::BufferSize::Default) {
                attempts.push(cpal::BufferSize::Default);
            }
            let mut opened = None;
            let mut last_err = anyhow!("entrée non ouverte");
            for buffer in attempts {
                let (tx, rx) = rtrb::RingBuffer::<f32>::new(ring_frames * in_ch.max(1));
                let cfg = cpal::StreamConfig { channels: n.in_channels, sample_rate: n.in_rate, buffer_size: buffer };
                let brut = brut.clone().map(|l| RetourBrut::nouveau(l, n.in_rate));
                match build_input(&dev, cfg, n.in_format, in_ch, tx, brut, in_chunk.clone(), self.meters.clone(), mk_err.clone()) {
                    Ok(st) => {
                        opened = Some((st, rx));
                        break;
                    }
                    Err(e) => last_err = e,
                }
            }
            let (stream, rx) = opened.ok_or(last_err).context("ouverture de l'entrée audio")?;
            in_rx = Some(rx);
            streams.push(stream);
        }

        let mut proc = Processor::new(
            racks,
            cmd_rx,
            garbage_tx,
            in_rx,
            in_ch,
            n.out_channels as usize,
            n.max_block,
            n.sample_rate,
            self.meters.clone(),
            self.controls.clone(),
            in_chunk,
            // ASIO : entrée et sortie partagent la même horloge et le même cycle.
            crate::input_stage::InputStage::new(n.in_rate, n.sample_rate, s.host.eq_ignore_ascii_case("asio"), in_ch),
        );
        proc.micros = micros;
        let out_cfg = cpal::StreamConfig { channels: n.out_channels, sample_rate: n.sample_rate, buffer_size: n.buffer };
        let fmt = n.out_format;
        let err2 = mk_err.clone();
        let stream = out
            .build_output_stream_raw(out_cfg, fmt, move |data: &mut cpal::Data, _| proc.render(data), err2, None)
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
        // Détruire les flux arrête les callbacks ; les racks sont libérés avec eux.
        self.streams.clear();
        self.meters.broken.store(false, Ordering::Release);
        self.cmd_tx = None;
        self.garbage_rx = None;
        self.running = None;
    }

    /// Envoie une commande au thread audio. Renvoie la commande si le moteur est arrêté ou saturé.
    pub fn send(&mut self, cmd: Command) -> Result<(), Command> {
        match &mut self.cmd_tx {
            Some(tx) => tx.push(cmd).map_err(|rtrb::PushError::Full(c)| c),
            None => Err(cmd),
        }
    }

    /// Récupère ce que le thread audio a rendu : les slots retirés (y compris ceux
    /// d'un rack retiré) et les identifiants des racks retirés.
    pub fn collect_garbage(&mut self) -> (Vec<Box<AudioSlot>>, Vec<u64>) {
        let (mut slots, mut racks) = (Vec::new(), Vec::new());
        if let Some(rx) = &mut self.garbage_rx {
            while let Ok(g) = rx.pop() {
                match g {
                    Garbage::Slot(s) => slots.push(s),
                    Garbage::Rack(mut r) => {
                        racks.push(r.id);
                        slots.extend(r.take_slots());
                    }
                    Garbage::Micro(m) => drop(m),
                }
            }
        }
        (slots, racks)
    }
}

#[allow(clippy::too_many_arguments)]
fn build_input(
    dev: &cpal::Device,
    cfg: cpal::StreamConfig,
    fmt: SampleFormat,
    nch: usize,
    mut tx: rtrb::Producer<f32>,
    mut brut: Option<RetourBrut>,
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
                    let frames = buf.len() / nch.max(1);
                    match brut.as_mut().and_then(|b| b.prendre(frames)) {
                        // Le son brut (stéréo) remplace ce que Windows nous donne : gauche et droite alternées.
                        Some(son) => push_stereo(son, nch, &mut tx, &meters),
                        None => push_input(buf, nch, &mut tx, &meters),
                    }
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
/// Panne de la carte son, dite simplement ; le détail technique va dans le journal du système.
pub fn plain(e: &anyhow::Error) -> String {
    match e.downcast_ref::<cpal::Error>() {
        Some(c) => {
            log::warn!("audio : {e:#}");
            plain_kind(c.kind()).to_string()
        }
        None => format!("{e:#}"),
    }
}

fn plain_kind(k: cpal::ErrorKind) -> &'static str {
    use cpal::ErrorKind as K;
    match k {
        K::DeviceNotAvailable => "la carte son ne répond plus : vérifie son câble et son alimentation",
        K::DeviceBusy => "un autre logiciel occupe la carte son : ferme-le, ou choisis une autre sortie",
        K::DeviceChanged | K::StreamInvalidated => "la carte son a changé de réglage",
        K::PermissionDenied => "le système refuse l'accès au micro : autorise Rack Live dans ses réglages de confidentialité",
        K::UnsupportedConfig | K::UnsupportedOperation | K::InvalidInput => "la carte son refuse ces réglages : essaie une autre fréquence, ou un buffer sur Auto",
        K::HostUnavailable => "ce pilote ne répond pas : choisis-en un autre",
        K::ResourceExhausted => "l'ordinateur manque de mémoire : ferme d'autres logiciels",
        _ => "la carte son ou son pilote a rencontré une erreur : rebranche-la, puis relance l'audio",
    }
}

pub fn is_fatal(k: cpal::ErrorKind) -> bool {
    !matches!(k, cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied)
}

/// Micro brut rendu par le module Micro Windows : deux voies, réparties sur les `nch` canaux de l'entrée.
fn push_stereo(son: &[f32], nch: usize, tx: &mut rtrb::Producer<f32>, meters: &Meters) {
    if nch == 0 {
        return;
    }
    meters.in_callbacks.fetch_add(1, Ordering::Relaxed);
    for side in 0..2 {
        let pk = son.iter().skip(side).step_by(2).fold(0f32, |m, v| m.max(v.abs()));
        for c in (side..nch.min(MAX_IN_CH)).step_by(2) {
            store_max(&meters.in_ch[c], pk);
        }
    }
    let k = (son.len() / 2).min(tx.slots() / nch) * nch;
    if let Ok(chunk) = tx.write_chunk_uninit(k) {
        chunk.fill_from_iter((0..k).map(|i| son[(i / nch) * 2 + (i % nch) % 2]));
    }
}

fn push_input<T: SizedSample>(buf: &[T], nch: usize, tx: &mut rtrb::Producer<f32>, meters: &Meters)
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
    // Tous les canaux, entrelacés. Si le tampon déborde (la sortie ne consomme plus), on jette l'excédent.
    let k = frames.min(tx.slots() / nch) * nch;
    if let Ok(chunk) = tx.write_chunk_uninit(k) {
        chunk.fill_from_iter(buf[..k].iter().map(|s| f32::from_sample(*s)));
    }
}

// ---------------------------------------------------------------------------
// Thread audio
// ---------------------------------------------------------------------------

/// Un rack dans le thread audio : sa chaîne, ses branchements et son historique
/// (pour retarder ses sorties quand on aligne les racks).
pub struct RackDsp {
    pub id: u64,
    chain: Vec<Box<AudioSlot>>,
    ctl: Arc<RackControls>,
    route: Route,
    delays: [u32; MAX_OUTS],
    l: Vec<f32>,
    r: Vec<f32>,
    hl: Vec<f32>,
    hr: Vec<f32>,
    hpos: usize,
}

impl RackDsp {
    /// Prépare un rack (allocations ici, jamais dans le thread audio).
    pub fn new(id: u64, ctl: Arc<RackControls>, route: Route, slots: Vec<Box<AudioSlot>>, max_block: usize) -> Box<RackDsp> {
        let mut chain = Vec::with_capacity(MAX_CHAIN.max(slots.len()));
        chain.extend(slots);
        let cap = MAX_DELAY + max_block;
        Box::new(RackDsp {
            id,
            chain,
            ctl,
            route,
            delays: [0; MAX_OUTS],
            l: vec![0.0; max_block],
            r: vec![0.0; max_block],
            hl: vec![0.0; cap],
            hr: vec![0.0; cap],
            hpos: 0,
        })
    }

    /// Les slots encore montés (rendus à l'interface quand le rack est retiré).
    pub fn take_slots(&mut self) -> Vec<Box<AudioSlot>> {
        std::mem::take(&mut self.chain)
    }

    /// Traite `n` trames et ajoute le résultat aux sorties choisies.
    #[allow(clippy::too_many_arguments)]
    fn run(
        &mut self,
        inbuf: &[Vec<f32>],
        tone: Option<&[f32]>,
        bus: &mut [Vec<f32>],
        n: usize,
        any_solo: bool,
        master_mute: bool,
        meters: &Meters,
        sample_rate: f32,
    ) {
        let t0 = Instant::now();
        let c = &*self.ctl;
        let gin = load_f32(&c.in_gain);
        let gout = load_f32(&c.out_gain);
        let (l, r) = (&mut self.l[..n], &mut self.r[..n]);
        match tone {
            Some(t) => {
                l.copy_from_slice(t);
                r.copy_from_slice(t);
            }
            None => {
                match inbuf.get(self.route.in_l) {
                    Some(b) => l.copy_from_slice(&b[..n]),
                    None => l.fill(0.0),
                }
                match inbuf.get(self.route.in_r) {
                    Some(b) => r.copy_from_slice(&b[..n]),
                    None => r.fill(0.0),
                }
            }
        }
        if gin != 1.0 {
            for i in 0..n {
                l[i] *= gin;
                r[i] *= gin;
            }
        }
        let (pl, pr) = (peak(l), peak(r));
        store_max(&c.in_l, pl);
        store_max(&c.in_r, pr);
        store_max(&meters.in_l, pl);
        store_max(&meters.in_r, pr);

        if c.on.load(Ordering::Relaxed) {
            let budget = n as f32 / sample_rate;
            for slot in self.chain.iter_mut() {
                let t = Instant::now();
                slot.process(l, r, n);
                if budget > 0.0 {
                    slot.note_load(t.elapsed().as_secs_f32() / budget);
                }
            }
        } else {
            for slot in self.chain.iter() {
                slot.idle();
            }
        }

        let silent = c.mute.load(Ordering::Relaxed) || (any_solo && !c.solo.load(Ordering::Relaxed));
        for i in 0..n {
            let (a, b) = (l[i] * gout, r[i] * gout);
            l[i] = if silent || !a.is_finite() { 0.0 } else { a };
            r[i] = if silent || !b.is_finite() { 0.0 } else { b };
        }
        let (ol, or) = (peak(l), peak(r));
        store_max(&c.out_l, ol);
        store_max(&c.out_r, or);
        if !master_mute {
            store_max(&meters.out_l, ol);
            store_max(&meters.out_r, or);
        }

        // Place d'un canal dans les bus : ceux de la carte, puis ceux des Micros Windows.
        let card = bus.len() - 2 * MAX_MICROS;
        let place = |c: usize| if c >= MICRO_BASE { card + c - MICRO_BASE } else if c < card { c } else { usize::MAX };

        // Historique (pour les sorties retardées), puis somme dans les sorties.
        let cap = self.hl.len();
        for i in 0..n {
            let k = (self.hpos + i) % cap;
            self.hl[k] = l[i];
            self.hr[k] = r[i];
        }
        for k in 0..self.route.n_outs {
            let (cl, cr) = self.route.outs[k];
            let (cl, cr) = (place(cl), place(cr));
            let d = (self.delays[k] as usize).min(MAX_DELAY);
            let g = load_f32(&c.send[k]);
            for i in 0..n {
                let (a, b) = if d == 0 {
                    (l[i], r[i])
                } else {
                    let j = (self.hpos + i + cap - d) % cap;
                    (self.hl[j], self.hr[j])
                };
                let (a, b) = (a * g, b * g);
                if cl == cr {
                    if let Some(o) = bus.get_mut(cl) {
                        o[i] += 0.5 * (a + b);
                    }
                } else {
                    if let Some(o) = bus.get_mut(cl) {
                        o[i] += a;
                    }
                    if let Some(o) = bus.get_mut(cr) {
                        o[i] += b;
                    }
                }
            }
        }
        self.hpos = (self.hpos + n) % cap;

        let budget = n as f32 / sample_rate;
        if budget > 0.0 {
            let load = t0.elapsed().as_secs_f32() / budget;
            let prev = load_f32(&c.cpu);
            c.cpu.store((prev * 0.9 + load * 0.1).to_bits(), Ordering::Relaxed);
        }
    }
}

/// Les Micros Windows branchés, par place.
pub type Micros = [Option<Box<Emetteur>>; MAX_MICROS];

struct Processor {
    racks: Vec<Box<RackDsp>>,
    cmd_rx: rtrb::Consumer<Command>,
    garbage_tx: rtrb::Producer<Garbage>,
    in_rx: Option<rtrb::Consumer<f32>>,
    /// Canaux d'entrée désentrelacés, un tampon par canal de la carte.
    inbuf: Vec<Vec<f32>>,
    tone: Vec<f32>,
    /// Sorties de la carte, puis deux canaux par Micro Windows : les racks s'y additionnent.
    bus: Vec<Vec<f32>>,
    /// Gain appliqué à chaque canal de sortie au bloc précédent (pour glisser sans clic).
    bus_prev: Vec<f32>,
    micros: Micros,
    meters: Arc<Meters>,
    controls: Arc<Controls>,
    max_block: usize,
    sample_rate: f32,
    out_ch: usize,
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
    // Puce M : le même réglage s'appelle FZ (bit 24 du registre FPCR).
    #[cfg(target_arch = "aarch64")]
    unsafe {
        let mut fpcr: u64;
        std::arch::asm!("mrs {}, fpcr", out(reg) fpcr, options(nomem, nostack, preserves_flags));
        fpcr |= 1 << 24;
        std::arch::asm!("msr fpcr, {}", in(reg) fpcr, options(nostack, preserves_flags));
    }
}

impl Processor {
    #[allow(clippy::too_many_arguments)]
    fn new(
        racks: Vec<Box<RackDsp>>,
        cmd_rx: rtrb::Consumer<Command>,
        garbage_tx: rtrb::Producer<Garbage>,
        in_rx: Option<rtrb::Consumer<f32>>,
        in_ch: usize,
        out_ch: usize,
        max_block: usize,
        sample_rate: u32,
        meters: Arc<Meters>,
        controls: Arc<Controls>,
        in_chunk: Arc<std::sync::atomic::AtomicUsize>,
        stage: crate::input_stage::InputStage,
    ) -> Processor {
        let mut rs = Vec::with_capacity(MAX_RACKS.max(racks.len()));
        rs.extend(racks);
        Processor {
            racks: rs,
            cmd_rx,
            garbage_tx,
            in_rx,
            inbuf: (0..in_ch).map(|_| vec![0.0; max_block]).collect(),
            tone: vec![0.0; max_block],
            bus: (0..out_ch + 2 * MAX_MICROS).map(|_| vec![0.0; max_block]).collect(),
            bus_prev: vec![1.0; out_ch + 2 * MAX_MICROS],
            micros: Default::default(),
            meters,
            controls,
            max_block,
            sample_rate: sample_rate as f32,
            out_ch,
            in_chunk,
            stage,
            tone_phase: 0.0,
        }
    }

    /// Rend quelque chose à l'interface, qui le libérera. File pleine (ne devrait jamais
    /// arriver) : on l'oublie, car libérer de la mémoire ici pourrait faire craquer le son.
    fn discard(&mut self, g: Garbage) {
        if let Err(rtrb::PushError::Full(g)) = self.garbage_tx.push(g) {
            std::mem::forget(g);
        }
    }

    fn handle_commands(&mut self) {
        while let Ok(cmd) = self.cmd_rx.pop() {
            match cmd {
                Command::Insert(id, slot) => {
                    match self.racks.iter_mut().find(|r| r.id == id) {
                        Some(r) if r.chain.len() < r.chain.capacity() => r.chain.push(slot),
                        _ => self.discard(Garbage::Slot(slot)),
                    }
                }
                Command::Remove(uid) => {
                    for r in self.racks.iter_mut() {
                        if let Some(i) = r.chain.iter().position(|s| s.uid == uid) {
                            let s = r.chain.remove(i);
                            if let Err(rtrb::PushError::Full(Garbage::Slot(s))) = self.garbage_tx.push(Garbage::Slot(s)) {
                                // Ne devrait jamais arriver (file de 256) : on garde le slot
                                // désactivé plutôt que de libérer de la mémoire ici.
                                s.flags.bypass.store(true, Ordering::Relaxed);
                                r.chain.push(s);
                            }
                            break;
                        }
                    }
                }
                Command::Order(id, order, len) => {
                    if let Some(r) = self.racks.iter_mut().find(|r| r.id == id) {
                        // Tri par sélection en place : pas d'allocation, chaîne courte.
                        let mut pos = 0;
                        for uid in &order[..len.min(MAX_CHAIN)] {
                            if let Some(i) = r.chain[pos..].iter().position(|s| s.uid == *uid) {
                                r.chain.swap(pos, pos + i);
                                pos += 1;
                            }
                        }
                    }
                }
                Command::AddRack(r) => {
                    if self.racks.len() < self.racks.capacity() {
                        self.racks.push(r);
                    } else {
                        self.discard(Garbage::Rack(r));
                    }
                }
                Command::RemoveRack(id) => {
                    if let Some(i) = self.racks.iter().position(|r| r.id == id) {
                        let r = self.racks.remove(i);
                        if let Err(rtrb::PushError::Full(Garbage::Rack(r))) = self.garbage_tx.push(Garbage::Rack(r)) {
                            r.ctl.mute.store(true, Ordering::Relaxed);
                            self.racks.push(r);
                        }
                    }
                }
                Command::Route(id, route) => {
                    if let Some(r) = self.racks.iter_mut().find(|r| r.id == id) {
                        r.route = route;
                    }
                }
                Command::Delays(id, d) => {
                    if let Some(r) = self.racks.iter_mut().find(|r| r.id == id) {
                        r.delays = d;
                    }
                }
                Command::Micro(k, m) => {
                    let Some(slot) = self.micros.get_mut(k) else { continue };
                    if let Some(old) = std::mem::replace(slot, m) {
                        self.discard(Garbage::Micro(old));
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

    /// Un callback de sortie (aussi utilisé tel quel par les tests). Une erreur de notre code
    /// donne du silence et prévient l'interface, qui relance le son : elle n'arrête pas l'appli.
    fn callback<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T], total: usize) {
        let broken = self.meters.clone();
        if !broken.broken.load(Ordering::Relaxed) {
            let work = std::panic::AssertUnwindSafe(|| self.work(out, total));
            if std::panic::catch_unwind(work).is_ok() {
                return;
            }
            broken.broken.store(true, Ordering::Release);
        }
        out.fill(T::EQUILIBRIUM);
    }

    fn work<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T], total: usize) {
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
        let master_mute = self.controls.mute.load(Ordering::Relaxed);
        let tone_on = self.controls.test_tone.load(Ordering::Relaxed);
        let use_input = match &mut self.in_rx {
            Some(rx) => {
                let chunk = self.in_chunk.load(Ordering::Relaxed);
                self.stage.begin(rx, chunk, total, &self.meters.underruns)
            }
            None => false,
        };
        for m in self.micros.iter().flatten() {
            m.bloc(total);
        }
        let any_solo = self.racks.iter().any(|r| r.ctl.solo.load(Ordering::Relaxed));

        let mut done = 0;
        while done < total {
            let n = (total - done).min(self.max_block);
            match &mut self.in_rx {
                Some(rx) if use_input => self.stage.read(rx, &mut self.inbuf, n),
                _ => {
                    for b in self.inbuf.iter_mut() {
                        b[..n].fill(0.0);
                    }
                }
            }
            if tone_on {
                let step = 440.0 / self.sample_rate;
                for v in self.tone[..n].iter_mut() {
                    *v = 0.25 * (self.tone_phase * std::f32::consts::TAU).sin();
                    self.tone_phase = (self.tone_phase + step).fract();
                }
            }
            for b in self.bus.iter_mut() {
                b[..n].fill(0.0);
            }
            let tone = if tone_on { Some(&self.tone[..n]) } else { None };
            for rack in self.racks.iter_mut() {
                rack.run(&self.inbuf, tone, &mut self.bus, n, any_solo, master_mute, &self.meters, self.sample_rate);
            }
            if self.controls.mono.load(Ordering::Relaxed) {
                mono_pairs(&self.racks, &mut self.bus, self.out_ch, n);
            }
            output_stage(&mut self.bus, &mut self.bus_prev, self.out_ch, n, &self.controls, &self.meters);

            // Micros Windows : copie pour les applis. « Tout couper » y envoie du silence, jamais le micro brut.
            for (k, m) in self.micros.iter().enumerate() {
                if let Some(m) = m {
                    let c = self.out_ch + 2 * k;
                    m.ecrire(&self.bus[c][..n], &self.bus[c + 1][..n], master_mute);
                }
            }

            // Coupure générale, protection NaN et limite dure à +12 dBFS pour protéger le matériel.
            let silence = T::EQUILIBRIUM;
            for i in 0..n {
                let frame = &mut out[(done + i) * self.out_ch..(done + i + 1) * self.out_ch];
                for (c, s) in frame.iter_mut().enumerate() {
                    let v = self.bus[c][i];
                    *s = if master_mute || !v.is_finite() { silence } else { T::from_sample(v.clamp(-4.0, 4.0)) };
                }
            }
            done += n;
        }
    }
}

/// Mono du maître : chaque sortie stéréo utilisée joue (gauche + droite) / 2 des deux côtés.
/// Une sortie mono l'est déjà : sa voisine ne reçoit rien.
fn mono_pairs(racks: &[Box<RackDsp>], bus: &mut [Vec<f32>], out_ch: usize, n: usize) {
    let mut done = [false; BUS_SLOTS];
    for rack in racks {
        for &(cl, cr) in &rack.route.outs[..rack.route.n_outs] {
            let (Some(sl), Some(sr)) = (bus_slot(cl), bus_slot(cr)) else { continue };
            if sl == sr || done[sl] || done[sr] {
                continue;
            }
            let place = |ch: usize| if ch >= MICRO_BASE { out_ch + ch - MICRO_BASE } else { ch };
            let (a, b) = (place(cl).min(place(cr)), place(cl).max(place(cr)));
            // Un canal absent de la carte ne doit pas tomber sur celui d'une sortie Windows.
            if b >= bus.len() || (cl < MICRO_BASE && b >= out_ch) {
                continue;
            }
            (done[sl], done[sr]) = (true, true);
            let (head, tail) = bus.split_at_mut(b);
            for (x, y) in head[a][..n].iter_mut().zip(tail[0][..n].iter_mut()) {
                let m = 0.5 * (*x + *y);
                (*x, *y) = (m, m);
            }
        }
    }
}

/// Étage de sortie : volume de chaque canal (muet compris) et volume général,
/// en glissant d'un bloc à l'autre pour éviter les clics ; mesure la crête de chaque canal.
fn output_stage(bus: &mut [Vec<f32>], prev: &mut [f32], out_ch: usize, n: usize, ctl: &Controls, meters: &Meters) {
    let master = gain_of(load_f32(&ctl.master_db)) * if ctl.dim.load(Ordering::Relaxed) { gain_of(DIM_DB) } else { 1.0 };
    for (c, buf) in bus.iter_mut().enumerate() {
        let slot = if c < out_ch { bus_slot(c) } else { bus_slot(MICRO_BASE + c - out_ch) };
        let target = match slot {
            Some(s) if ctl.bus_mute[s].load(Ordering::Relaxed) => 0.0,
            Some(s) => gain_of(load_f32(&ctl.bus_db[s])) * master,
            None => master,
        };
        let g0 = prev.get(c).copied().unwrap_or(target);
        let x = &mut buf[..n];
        if g0 == target {
            if target != 1.0 {
                for v in x.iter_mut() {
                    *v *= target;
                }
            }
        } else {
            let step = (target - g0) / n.max(1) as f32;
            for (i, v) in x.iter_mut().enumerate() {
                *v *= g0 + step * (i + 1) as f32;
            }
        }
        if let Some(p) = prev.get_mut(c) {
            *p = target;
        }
        if let Some(s) = slot {
            store_max(&meters.bus_peak[s], peak(x));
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

pub fn rack_cpu(c: &RackControls) -> f32 {
    load_f32(&c.cpu)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vst::essai;
    use crate::vst::plugin::PluginInstance;

    /// Un moteur sans carte son : `in_ch` canaux d'entrée entrelacés dans `rx`, `out_ch` sorties.
    fn processor(
        racks: Vec<Box<RackDsp>>,
        in_rx: Option<rtrb::Consumer<f32>>,
        in_ch: usize,
        out_ch: usize,
    ) -> (Processor, rtrb::Producer<Command>, rtrb::Consumer<Garbage>) {
        let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(64);
        let (garbage_tx, garbage_rx) = rtrb::RingBuffer::new(64);
        let p = Processor::new(
            racks,
            cmd_rx,
            garbage_tx,
            in_rx,
            in_ch,
            out_ch,
            1024,
            48_000,
            Arc::new(Meters::default()),
            Arc::new(Controls::default()),
            Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            crate::input_stage::InputStage::new(48_000, 48_000, true, in_ch),
        );
        (p, cmd_tx, garbage_rx)
    }

    fn feed(tx: &mut rtrb::Producer<f32>, frames: usize, values: &[f32]) {
        for _ in 0..frames {
            for v in values {
                tx.push(*v).unwrap();
            }
        }
    }

    /// Un rack vers la carte et un Micro Windows à la fois ; l'un ne change rien à l'autre.
    #[test]
    fn rack_feeds_card_and_windows_mic() {
        use gaudio_micro::lien::{Etat, Lecteur, Sens};
        let dir = std::env::temp_dir().join(format!("grl-micro-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lien = Lien::creer(&dir.join("essai.lien")).unwrap();
        let mut reader = Lecteur::nouveau(lien.clone(), Sens::Traite, 48_000.0);
        let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(1 << 16);
        let mic = (MICRO_BASE + 2, MICRO_BASE + 3);
        let a = RackDsp::new(1, Default::default(), Route::new(0, 1, &[(0, 1), mic]), vec![], 1024);
        let b = RackDsp::new(2, Default::default(), Route::new(0, 0, &[mic]), vec![], 1024);
        let (mut p, mut cmd, mut garbage) = processor(vec![a, b], Some(rx), 2, 2);
        let mut turn = |p: &mut Processor| {
            feed(&mut tx, 480, &[0.25, -0.25]);
            let mut out = vec![9.0f32; 2 * 480];
            p.callback(&mut out, 480);
            let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
            (out[0], out[1], reader.lire(&mut l, &mut r), l[479], r[479])
        };
        // Micro visé mais pas installé : la carte joue normalement.
        assert_eq!(turn(&mut p), (0.25, -0.25, Etat::Absent, 0.0, 0.0));
        assert!(cmd.push(Command::Micro(1, Some(Box::new(Emetteur::exclusif(lien.clone(), 48_000).unwrap())))).is_ok());
        for _ in 0..8 {
            turn(&mut p);
        }
        assert_eq!(turn(&mut p), (0.25, -0.25, Etat::Son, 0.5, 0.0), "deux racks additionnés dans le micro, un seul sur la carte");
        p.controls.mute.store(true, Ordering::Relaxed);
        for _ in 0..8 {
            turn(&mut p);
        }
        assert_eq!(turn(&mut p), (0.0, 0.0, Etat::Son, 0.0, 0.0), "tout couper : silence, mais toujours présent");
        assert!(cmd.push(Command::Micro(1, None)).is_ok());
        turn(&mut p);
        assert!(matches!(garbage.pop(), Ok(Garbage::Micro(_))), "rendu à l'interface");
        assert!(Emetteur::exclusif(lien, 48_000).is_ok(), "verrou libéré");
    }

    /// Le pilote ASIO propose de 1 à N canaux : on les ouvre tous, même si les racks en utilisent moins.
    #[test]
    fn every_channel_of_the_card_is_opened() {
        let range = |c: u16, f: SampleFormat| cpal::SupportedStreamConfigRange::new(c, 48_000, 48_000, cpal::SupportedBufferSize::Unknown, f);
        let asio: Vec<_> = (1..=32).map(|c| range(c, SampleFormat::I32)).collect();
        assert_eq!(pick_config(asio.clone(), 48_000, 6, false), Some((32, SampleFormat::I32)));
        assert_eq!(pick_config(asio.clone(), 48_000, 33, false), None, "pas assez de canaux");
        assert_eq!(pick_config(asio.clone(), 44_100, 2, false), None);
        assert_eq!(pick_config(asio, 48_000, 6, true), Some((6, SampleFormat::I32)), "secours : seulement les canaux demandés");
        let huge: Vec<_> = (1..=400).map(|c| range(c, SampleFormat::F32)).collect();
        assert_eq!(pick_config(huge.clone(), 48_000, 2, false), Some((128, SampleFormat::F32)));
        assert_eq!(pick_config(huge, 48_000, 130, false), Some((130, SampleFormat::F32)));
        let mixed = vec![range(8, SampleFormat::I16), range(2, SampleFormat::F32)];
        assert_eq!(pick_config(mixed, 48_000, 2, false), Some((2, SampleFormat::F32)), "le format d'abord");
    }

    /// Une sortie mono reçoit (gauche + droite) / 2 sur son seul canal, Mono du maître compris.
    #[test]
    fn mono_output_never_reaches_its_neighbour() {
        let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(1 << 16);
        let a = RackDsp::new(1, Arc::new(RackControls::default()), Route::new(0, 1, &[(4, 4), (0, 1)]), vec![], 1024);
        let (mut p, _cmd, _garbage) = processor(vec![a], Some(rx), 2, 6);
        let near = |x: f32, y: f32| (x - y).abs() < 1e-4;
        let mut out = vec![0.0f32; 6 * 64];
        for mono in [false, true] {
            p.controls.mono.store(mono, Ordering::Relaxed);
            for _ in 0..2 {
                feed(&mut tx, 64, &[0.5, 0.1]);
                p.callback(&mut out, 64);
            }
            assert!(near(out[4], 0.3), "sortie 5 : {}", out[4]);
            assert_eq!(out[5], 0.0, "la sortie 6 reste muette (mono du maître : {mono})");
            assert!(near(out[0], if mono { 0.3 } else { 0.5 }) && near(out[1], if mono { 0.3 } else { 0.1 }));
        }
    }

    #[test]
    fn raw_mic_is_spread_on_input_channels() {
        let (mut tx, mut rx) = rtrb::RingBuffer::<f32>::new(64);
        let m = Meters::default();
        push_stereo(&[0.1, -0.2, 0.3, -0.4], 1, &mut tx, &m);
        push_stereo(&[0.1, -0.2], 3, &mut tx, &m);
        let got: Vec<f32> = std::iter::from_fn(|| rx.pop().ok()).collect();
        assert_eq!(got, [0.1, 0.3, 0.1, -0.2, 0.1]);
        assert_eq!(load_f32(&m.in_ch[0]), 0.3);
        assert_eq!(load_f32(&m.in_ch[1]), 0.2);
    }

    /// Une réverbe qui s'éteint finit sur des nombres minuscules, très lents à calculer : ils valent zéro.
    #[test]
    fn vanishing_sounds_count_as_silence() {
        std::thread::spawn(|| {
            let tiny = || std::hint::black_box(f32::MIN_POSITIVE) / std::hint::black_box(4.0);
            assert_ne!(tiny(), 0.0);
            denormals_off();
            assert_eq!(tiny(), 0.0);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn racks_share_inputs_and_sum_on_outputs() {
        // Trois canaux d'entrée constants, quatre sorties.
        let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(1 << 16);
        let ctl = || Arc::new(RackControls::default());
        let (ca, cb, cc) = (ctl(), ctl(), ctl());
        let a = RackDsp::new(1, ca.clone(), Route::new(0, 0, &[(2, 3)]), vec![], 1024);
        let b = RackDsp::new(2, cb.clone(), Route::new(1, 2, &[(2, 3)]), vec![], 1024);
        // La même entrée (canal 3) alimente aussi un rack mono vers la sortie 1.
        let c = RackDsp::new(3, cc.clone(), Route::new(2, 2, &[(0, 0)]), vec![], 1024);
        let (mut p, mut cmd, mut garbage) = processor(vec![a, b, c], Some(rx), 3, 4);
        let input = [0.5, -0.25, 0.1];

        feed(&mut tx, 64, &input);
        let mut out = vec![9.0f32; 4 * 64];
        p.callback(&mut out, 64);
        let near = |x: f32, y: f32| (x - y).abs() < 1e-6;
        assert!(near(out[2], 0.25), "deux racks additionnés à gauche : {}", out[2]);
        assert!(near(out[3], 0.6), "deux racks additionnés à droite : {}", out[3]);
        assert!(near(out[0], 0.1), "rack mono : {}", out[0]);
        assert_eq!(out[1], 0.0, "sortie non branchée");

        // Solo : seuls les racks en solo sonnent.
        cb.solo.store(true, Ordering::Relaxed);
        feed(&mut tx, 64, &input);
        p.callback(&mut out, 64);
        assert!(near(out[2], -0.25) && near(out[3], 0.1) && out[0] == 0.0);
        cb.solo.store(false, Ordering::Relaxed);

        // Gain de sortie et coupure d'un rack.
        ca.out_gain.store(0.5f32.to_bits(), Ordering::Relaxed);
        cb.mute.store(true, Ordering::Relaxed);
        feed(&mut tx, 64, &input);
        p.callback(&mut out, 64);
        assert!(near(out[2], 0.25) && near(out[3], 0.25), "{} {}", out[2], out[3]);
        cb.mute.store(false, Ordering::Relaxed);
        ca.out_gain.store(1.0f32.to_bits(), Ordering::Relaxed);

        // Niveau par destination : le rack A envoie moitié moins vers sa sortie.
        ca.send[0].store(0.5f32.to_bits(), Ordering::Relaxed);
        cb.mute.store(true, Ordering::Relaxed);
        feed(&mut tx, 64, &input);
        p.callback(&mut out, 64);
        assert!(near(out[2], 0.25) && near(out[3], 0.25), "départ à -6 dB : {} {}", out[2], out[3]);
        cb.mute.store(false, Ordering::Relaxed);
        ca.send[0].store(1.0f32.to_bits(), Ordering::Relaxed);

        // Rebranchement en direct : le rack A part sur la sortie 1-2.
        assert!(cmd.push(Command::Route(1, Route::new(0, 0, &[(0, 1)]))).is_ok());
        feed(&mut tx, 64, &input);
        p.callback(&mut out, 64);
        assert!(near(out[0], 0.6) && near(out[1], 0.5) && near(out[2], -0.25));

        // Retrait d'un rack : il revient par la file « garbage ».
        assert!(cmd.push(Command::RemoveRack(3)).is_ok());
        feed(&mut tx, 64, &input);
        p.callback(&mut out, 64);
        assert!(near(out[0], 0.5), "rack 3 retiré : {}", out[0]);
        assert!(matches!(garbage.pop(), Ok(Garbage::Rack(r)) if r.id == 3));

        // Coupure générale.
        p.controls.mute.store(true, Ordering::Relaxed);
        feed(&mut tx, 64, &input);
        p.callback(&mut out, 64);
        assert!(out.iter().all(|&x| x == 0.0));
    }

    /// Étage de sortie : volume et muet par canal, volume général, Atténuer et Mono.
    #[test]
    fn output_volumes_master_mono_dim() {
        let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(1 << 16);
        // Entrée 1 = 0,5 et entrée 2 = 0,1, en stéréo vers la sortie 1-2 ; entrée 1 en mono vers la 3.
        let a = RackDsp::new(1, Arc::new(RackControls::default()), Route::new(0, 1, &[(0, 1)]), vec![], 1024);
        let b = RackDsp::new(2, Arc::new(RackControls::default()), Route::new(0, 0, &[(2, 2)]), vec![], 1024);
        let (mut p, _cmd, _garbage) = processor(vec![a, b], Some(rx), 2, 3);
        let near = |x: f32, y: f32| (x - y).abs() < 1e-4;
        let mut out = vec![0.0f32; 3 * 64];
        // Deux blocs : le premier glisse vers le nouveau gain, le second est stable.
        let run = |p: &mut Processor, out: &mut Vec<f32>, tx: &mut rtrb::Producer<f32>| {
            for _ in 0..2 {
                feed(tx, 64, &[0.5, 0.1]);
                p.callback(out, 64);
            }
        };
        let set = |a: &AtomicU32, db: f32| a.store(db.to_bits(), Ordering::Relaxed);

        run(&mut p, &mut out, &mut tx);
        assert!(near(out[0], 0.5) && near(out[1], 0.1) && near(out[2], 0.5), "au repos : {:?}", &out[..3]);

        // Sortie 1 à −6 dB, sortie 3 coupée.
        set(&p.controls.bus_db[0], -6.0206);
        p.controls.bus_mute[2].store(true, Ordering::Relaxed);
        run(&mut p, &mut out, &mut tx);
        take_peak(&p.meters.bus_peak[0]);
        feed(&mut tx, 64, &[0.5, 0.1]);
        p.callback(&mut out, 64);
        assert!(near(out[0], 0.25) && near(out[1], 0.1) && out[2] == 0.0, "par canal : {:?}", &out[..3]);
        assert!(near(take_peak(&p.meters.bus_peak[0]), 0.25), "vu-mètre après le volume");
        set(&p.controls.bus_db[0], 0.0);
        p.controls.bus_mute[2].store(false, Ordering::Relaxed);

        // Volume général et Atténuer s'ajoutent sur toutes les sorties.
        set(&p.controls.master_db, -6.0206);
        run(&mut p, &mut out, &mut tx);
        assert!(near(out[0], 0.25) && near(out[2], 0.25), "maître : {:?}", &out[..3]);
        p.controls.dim.store(true, Ordering::Relaxed);
        run(&mut p, &mut out, &mut tx);
        assert!(near(out[0], 0.025), "atténuer −20 dB : {}", out[0]);
        p.controls.dim.store(false, Ordering::Relaxed);
        set(&p.controls.master_db, 0.0);

        // Mono : la paire 1-2 devient (G + D) / 2 des deux côtés.
        p.controls.mono.store(true, Ordering::Relaxed);
        run(&mut p, &mut out, &mut tx);
        assert!(near(out[0], 0.3) && near(out[1], 0.3), "mono : {:?}", &out[..2]);
        p.controls.mono.store(false, Ordering::Relaxed);

        // Volume tout en bas : silence.
        set(&p.controls.bus_db[1], -60.0);
        run(&mut p, &mut out, &mut tx);
        assert_eq!(out[1], 0.0);
        assert_eq!(bus_slot(MICRO_BASE + 1), Some(MAX_CARD_OUT + 1));
        assert_eq!(bus_slot(MAX_CARD_OUT), None);
    }

    #[test]
    fn aligned_outputs_are_delayed() {
        let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(1 << 16);
        let a = RackDsp::new(1, Arc::new(RackControls::default()), Route::new(0, 0, &[(0, 1)]), vec![], 1024);
        let (mut p, mut cmd, _g) = processor(vec![a], Some(rx), 1, 2);
        // Retard de 100 échantillons, plus long que le bloc de 64 : l'impulsion traverse deux blocs.
        let mut d = [0u32; MAX_OUTS];
        d[0] = 100;
        assert!(cmd.push(Command::Delays(1, d)).is_ok());
        let mut heard = Vec::new();
        for block in 0..4 {
            for i in 0..64 {
                tx.push(if block == 0 && i == 5 { 1.0 } else { 0.0 }).unwrap();
            }
            let mut out = vec![0f32; 2 * 64];
            p.callback(&mut out, 64);
            heard.extend(out.chunks(2).map(|f| f[0]));
        }
        let pos = heard.iter().position(|&v| v == 1.0).expect("impulsion perdue");
        assert_eq!(pos, 105, "retard d'alignement");
    }

    /// Un plugin plante en plein concert : il est contourné, les autres continuent, le son aussi.
    #[test]
    fn crashing_plugin_is_bypassed_and_the_others_go_on() {
        for kind in [essai::NULL_READ, essai::CPP_THROW, essai::DIVIDE, essai::STACK] {
            let entry = essai::gain();
            let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(16384);
            let rack = RackDsp::new(1, Arc::new(RackControls::default()), Route::new(0, 1, &[(0, 1)]), vec![], 1024);
            let (mut p, mut cmd, mut garbage) = processor(vec![rack], Some(rx), 2, 2);
            let mut good = PluginInstance::load(&entry, 10).unwrap();
            let mut bad = PluginInstance::load(&entry, 20).unwrap();
            for i in [&mut good, &mut bad] {
                let _ = i.shared.pending.lock().push((0, 0.5));
                assert!(cmd.push(Command::Insert(1, Box::new(i.activate(48_000.0, 1024).unwrap()))).is_ok());
            }
            let mut turn = || {
                feed(&mut tx, 256, &[0.8, -0.8]);
                let mut out = vec![9.0f32; 2 * 256];
                p.callback(&mut out, 256);
                out[2 * 200]
            };
            assert!((turn() - 0.2).abs() < 1e-6, "les deux plugins travaillent");
            let _ = bad.shared.to_audio.lock().push((essai::TRAP_PARAM, essai::trap_value(kind)));
            assert!((turn() - 0.4).abs() < 1e-6, "le bloc du plantage sort sans le plugin fautif, mais il sort");
            assert!((turn() - 0.4).abs() < 1e-6, "et le son continue");
            assert!(bad.flags.faulted.load(Ordering::Relaxed), "signalé en erreur");
            assert!(!good.flags.faulted.load(Ordering::Relaxed), "l'autre n'y est pour rien");
            // On le retire et on le libère sans jamais le rappeler.
            assert!(cmd.push(Command::Remove(20)).is_ok());
            assert!((turn() - 0.4).abs() < 1e-6);
            drop(garbage.pop());
            drop(bad);
            assert_eq!(essai::calls_after_crash(), 0, "un plugin qui a planté n'est plus jamais appelé (plantage {kind})");
            drop(p);
            good.deactivate();
        }
    }

    /// Redémarrage automatique : jamais sur une autre carte (le micro partirait dans les
    /// haut-parleurs de l'ordinateur), on attend le retour de la bonne.
    #[test]
    fn automatic_restart_waits_for_the_right_card() {
        let host = host_names().into_iter().find(|h| !h.eq_ignore_ascii_case("asio")).unwrap();
        let s = AudioSettings { host, output: Some("Carte de tournée 9000".into()), input: None, ..Default::default() };
        let mut e = Engine::new();
        e.exact_device = true;
        let err = e.negotiate(&s, 0, 2).err().expect("refusé").to_string();
        assert!(err.contains("Carte de tournée 9000") && err.contains("attend"), "{err}");
    }

    /// Compte ce que chaque fil demande ou rend à la mémoire de l'ordinateur : dans le son,
    /// ce doit être zéro (une demande peut attendre un autre programme, et le son craque).
    mod memory {
        use std::alloc::{GlobalAlloc, Layout, System};
        use std::cell::Cell;
        thread_local!(static CALLS: Cell<u64> = const { Cell::new(0) });
        struct Counting;
        fn count() {
            let _ = CALLS.try_with(|c| c.set(c.get() + 1));
        }
        unsafe impl GlobalAlloc for Counting {
            unsafe fn alloc(&self, l: Layout) -> *mut u8 {
                count();
                System.alloc(l)
            }
            unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
                count();
                System.dealloc(p, l)
            }
        }
        #[global_allocator]
        static A: Counting = Counting;
        /// Nombre d'appels faits par `f` sur ce fil.
        pub fn used(f: impl FnOnce()) -> u64 {
            let before = CALLS.with(|c| c.get());
            f();
            CALLS.with(|c| c.get()) - before
        }
    }

    /// Une erreur de Rack Live lui-même dans le fil audio : du silence et un redémarrage
    /// du son, pas la fin du programme.
    #[test]
    fn an_internal_error_in_the_sound_gives_silence_and_a_restart() {
        let mut route = Route::new(0, 1, &[(0, 1)]);
        route.n_outs = MAX_OUTS + 1; // impossible en vrai : provoque l'erreur
        let rack = RackDsp::new(1, Arc::new(RackControls::default()), route, vec![], 1024);
        let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(16384);
        let (mut p, _cmd, _garbage) = processor(vec![rack], Some(rx), 2, 2);
        for _ in 0..3 {
            feed(&mut tx, 128, &[0.5, 0.5]);
            let mut out = vec![9.0f32; 256];
            p.callback(&mut out, 128);
            assert!(out.iter().all(|v| *v == 0.0), "silence");
        }
        assert!(p.meters.broken.load(Ordering::Relaxed), "l'interface est prévenue");
    }

    /// File de retour pleine (interface figée) : rien n'est libéré dans le fil audio.
    #[test]
    fn a_full_return_queue_never_frees_memory_in_the_sound() {
        let entry = essai::gain();
        let rack = RackDsp::new(1, Arc::new(RackControls::default()), Route::new(0, 1, &[(0, 1)]), vec![], 1024);
        let (mut p, mut cmd, garbage) = processor(vec![rack], None, 0, 2);
        while p.garbage_tx.push(Garbage::Rack(RackDsp::new(9, Default::default(), Route::new(0, 1, &[]), vec![], 1024))).is_ok() {}
        let mut inst = PluginInstance::load(&entry, 5).unwrap();
        // Rack inconnu : le plugin doit repartir, mais la file est pleine.
        assert!(cmd.push(Command::Insert(404, Box::new(inst.activate(48_000.0, 1024).unwrap()))).is_ok());
        let extra = RackDsp::new(2, Default::default(), Route::new(0, 1, &[]), vec![], 1024);
        while p.racks.len() < p.racks.capacity() {
            p.racks.push(RackDsp::new(3, Default::default(), Route::new(0, 1, &[]), vec![], 1024));
        }
        assert!(cmd.push(Command::AddRack(extra)).is_ok());
        assert!(cmd.push(Command::RemoveRack(1)).is_ok());
        let mut out = vec![0f32; 256];
        assert_eq!(memory::used(|| p.callback(&mut out, 128)), 0);
        drop(garbage);
    }

    /// Longue séance simulée, plus vite que le temps réel : micro et carte sur deux horloges qui
    /// dérivent, plugins, réglages qui bougent. Ni trou, ni valeur folle, ni mémoire demandée.
    /// Dix minutes par défaut ; RACKLIVE_ENDURANCE_HEURES=12 pour une journée de festival.
    #[test]
    fn endurance() {
        let hours: f64 = std::env::var("RACKLIVE_ENDURANCE_HEURES").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0 / 6.0);
        let entry = essai::gain();
        let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(1 << 15);
        let racks = (1..=2).map(|id| RackDsp::new(id, Default::default(), Route::new(0, 1, &[(0, 1)]), vec![], 1024)).collect();
        let (mut p, mut cmd, _garbage) = processor(racks, Some(rx), 2, 2);
        // Micro à 44,1 kHz qui avance de 60 millionièmes, carte à 48 kHz.
        p.stage = crate::input_stage::InputStage::new(44_100, 48_000, false, 2);
        p.in_chunk.store(448, Ordering::Relaxed);
        let mut insts: Vec<PluginInstance> = (0..4).map(|k| PluginInstance::load(&entry, 10 + k).unwrap()).collect();
        for (k, i) in insts.iter_mut().enumerate() {
            assert!(cmd.push(Command::Insert(1 + k as u64 % 2, Box::new(i.activate(48_000.0, 1024).unwrap()))).is_ok());
        }
        const BLOCK: usize = 128;
        let blocks = (hours * 3600.0 * 48_000.0 / BLOCK as f64) as u64;
        let mut out = vec![0f32; 2 * BLOCK];
        let (mut owed, mut mem, mut worst, mut quiet) = (0f64, 0u64, 0f32, 0u64);
        let mut settled = 0;
        for b in 0..blocks {
            owed += BLOCK as f64 * 44_100.0 / 48_000.0 * 1.000_06;
            while owed >= 448.0 {
                owed -= 448.0;
                if tx.slots() >= 2 * 448 {
                    feed(&mut tx, 448, &[0.25, 0.25]);
                }
            }
            if b % 5_000 == 0 {
                // Un bouton tourne, une scène change le gain d'un rack.
                let v = 0.5 + 0.5 * ((b / 5_000 % 10) as f64 / 10.0);
                let _ = insts[(b / 5_000 % 4) as usize].shared.to_audio.lock().push((0, v));
            }
            mem += memory::used(|| p.callback(&mut out, BLOCK));
            for v in &out {
                worst = worst.max(if v.is_finite() { v.abs() } else { f32::INFINITY });
            }
            if b == 2_000 {
                settled = p.meters.underruns.load(Ordering::Relaxed);
            }
            if b > 2_000 && out[0].abs() < 0.01 {
                quiet += 1;
            }
        }
        let holes = p.meters.underruns.load(Ordering::Relaxed) - settled;
        eprintln!("endurance : {hours:.2} h simulées, {blocks} blocs, {holes} trou, {quiet} bloc muet, crête {worst:.3}, mémoire {mem}");
        assert_eq!((holes, quiet, mem), (0, 0, 0));
        assert!(worst > 0.1 && worst < 0.6, "crête {worst}");
        drop(p);
        insts.iter_mut().for_each(|i| i.deactivate());
    }

    #[test]
    fn plugins_in_a_rack() {
        let entry = essai::gain();
        let (mut tx, rx) = rtrb::RingBuffer::<f32>::new(16384);
        let rack = RackDsp::new(1, Arc::new(RackControls::default()), Route::new(0, 1, &[(2, 3)]), vec![], 1024);
        let (mut p, mut cmd, mut garbage) = processor(vec![rack], Some(rx), 2, 4);

        // Sans plugin, sortie sur 3/4, bloc > max_block (découpage).
        feed(&mut tx, 1500, &[0.5, -0.25]);
        let mut out = vec![9.0f32; 4 * 1500];
        p.render_typed(&mut out, 1500);
        assert_eq!((out[0], out[1], out[2], out[3]), (0.0, 0.0, 0.5, -0.25));
        assert_eq!(out[4 * 1499 + 2], 0.5);

        // Deux plugins de gain dans la chaîne.
        let mut a = PluginInstance::load(&entry, 10).unwrap();
        let mut b = PluginInstance::load(&entry, 20).unwrap();
        let sa = a.activate(48_000.0, 1024).unwrap();
        let sb = b.activate(48_000.0, 1024).unwrap();
        assert!(cmd.push(Command::Insert(1, Box::new(sa))).is_ok());
        assert!(cmd.push(Command::Insert(1, Box::new(sb))).is_ok());
        let _ = a.shared.to_audio.lock().push((0, 0.5));
        feed(&mut tx, 256, &[0.5, -0.25]);
        let mut out16 = vec![0i16; 4 * 256];
        p.handle_commands();
        p.render_typed(&mut out16, 256);
        assert_eq!(p.racks[0].chain.len(), 2);
        let expect = (0.5f32 * 0.5 * i16::MAX as f32) as i32;
        assert!((out16[2] as i32 - expect).abs() <= 2, "i16 : {} vs {}", out16[2], expect);

        // Réordonnancement : B puis A.
        let mut order = [0u64; MAX_CHAIN];
        order[0] = 20;
        order[1] = 10;
        assert!(cmd.push(Command::Order(1, order, 2)).is_ok());
        p.handle_commands();
        assert_eq!((p.racks[0].chain[0].uid, p.racks[0].chain[1].uid), (20, 10));

        // Rack éteint : signal intact, et la suspension reçoit quand même sa réponse.
        p.racks[0].ctl.on.store(false, Ordering::Relaxed);
        a.flags.suspend_req.store(true, Ordering::Release);
        feed(&mut tx, 64, &[0.5, -0.25]);
        let mut outf = vec![0f32; 4 * 64];
        p.render_typed(&mut outf, 64);
        assert!((outf[2] - 0.5).abs() < 1e-6);
        assert!(a.flags.suspend_ack.load(Ordering::Acquire));
        a.flags.suspend_req.store(false, Ordering::Release);
        p.racks[0].ctl.on.store(true, Ordering::Relaxed);

        // Retrait : le slot revient par la file « garbage ».
        assert!(cmd.push(Command::Remove(10)).is_ok());
        p.handle_commands();
        assert_eq!(p.racks[0].chain.len(), 1);
        match garbage.pop() {
            Ok(Garbage::Slot(s)) => assert_eq!(s.uid, 10),
            _ => panic!("slot non renvoyé"),
        }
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
            use vst3::Steinberg::Vst::IComponentHandlerTrait;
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

#[cfg(test)]
mod pannes {
    use super::plain;
    use anyhow::Context;

    #[test]
    fn a_sound_card_failure_is_told_in_french() {
        for k in [cpal::ErrorKind::DeviceNotAvailable, cpal::ErrorKind::DeviceBusy, cpal::ErrorKind::UnsupportedConfig, cpal::ErrorKind::BackendError] {
            let e = Err::<(), _>(cpal::Error::new(k)).context("ouverture de la sortie audio").unwrap_err();
            let t = plain(&e);
            assert!(!t.contains(&k.to_string()) && t.contains("arte son"), "{k:?} : {t}");
        }
        assert_eq!(plain(&anyhow::anyhow!("aucune sortie")), "aucune sortie");
    }
}
