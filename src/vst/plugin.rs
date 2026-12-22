//! Une instance de plugin VST3 : côté interface (`PluginInstance`) et côté
//! thread audio (`AudioSlot`).

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use vst3::Steinberg::Vst::*;
use vst3::Steinberg::*;
use vst3::{ComPtr, ComWrapper};

use super::host_objects::*;
use super::module::{self, ClassEntry, Module};
use super::hex_to_tuid;

const STEREO: SpeakerArrangement = 0b11; // kSpeakerL | kSpeakerR
const MONO: SpeakerArrangement = 1 << 19; // kSpeakerM

/// Drapeaux partagés entre l'interface et le thread audio.
#[derive(Default)]
pub struct SlotFlags {
    pub bypass: AtomicBool,
    /// Part de son direct mélangée à la sortie (f32 ; 0 = tout traité).
    pub dry: AtomicU32,
    pub suspend_req: AtomicBool,
    pub suspend_ack: AtomicBool,
    pub faulted: AtomicBool,
    pub processing_started: AtomicBool,
    pub nan_events: AtomicU32,
    /// Nombre d'appels process() en échec.
    pub proc_errors: AtomicU32,
    /// Diagnostic : nombre d'appels process() réussis, crêtes avant/après le plugin.
    pub process_calls: std::sync::atomic::AtomicU64,
    pub peak_in: AtomicU32,
    pub peak_out: AtomicU32,
    /// Charge moyenne du plugin (f32, part du temps disponible pour un bloc).
    pub cpu: AtomicU32,
}

fn store_peak(a: &AtomicU32, x: &[f32]) {
    let p = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    if p > f32::from_bits(a.load(Ordering::Relaxed)) {
        a.store(p.to_bits(), Ordering::Relaxed);
    }
}

pub struct PluginInstance {
    pub entry: ClassEntry,
    pub uid: u64,
    pub flags: Arc<SlotFlags>,
    pub shared: Arc<SlotShared>,
    pub latency: u32,
    pub in_channels: usize,
    pub out_channels: usize,
    _module: Arc<Module>,
    _host: ComWrapper<HostApp>,
    handler: ComWrapper<ComponentHandler>,
    component: ComPtr<IComponent>,
    processor: ComPtr<IAudioProcessor>,
    controller: Option<ComPtr<IEditController>>,
    separate_controller: bool,
    connections: Option<(ComPtr<IConnectionPoint>, ComPtr<IConnectionPoint>)>,
    from_audio: Option<rtrb::Consumer<(ParamID, f64)>>,
    in_arrs: Vec<SpeakerArrangement>,
    out_arrs: Vec<SpeakerArrangement>,
    active: bool,
    pub editor: Option<crate::editor::EditorWindow>,
}

fn channel_count(a: SpeakerArrangement) -> usize {
    a.count_ones() as usize
}

impl PluginInstance {
    /// Instancie et initialise le plugin. Thread interface uniquement.
    pub fn load(entry: &ClassEntry, uid: u64) -> Result<PluginInstance> {
        let module = module::load(&entry.path)?;
        let cid = hex_to_tuid(&entry.cid).ok_or_else(|| anyhow!("identifiant de classe invalide"))?;
        let component: ComPtr<IComponent> = module
            .create(&cid)
            .or_else(|| module.create(&super::com_swapped(&cid)))
            .ok_or_else(|| anyhow!("le plugin refuse de s'instancier"))?;

        let host = ComWrapper::new(HostApp);
        let host_ptr = host.as_com_ref::<IHostApplication>().unwrap().as_ptr() as *mut FUnknown;

        unsafe {
            if component.initialize(host_ptr) != vst3::Steinberg::kResultOk {
                bail!("échec de l'initialisation du plugin");
            }
        }

        let (dummy_tx, _) = rtrb::RingBuffer::new(1);
        let shared = Arc::new(SlotShared {
            to_audio: Mutex::new(dummy_tx),
            active: AtomicBool::new(false),
            pending: Mutex::new(Vec::new()),
            restart_flags: AtomicI32::new(0),
            edits: AtomicUsize::new(0),
        });
        let handler = ComWrapper::new(ComponentHandler { shared: shared.clone() });

        // Contrôleur d'édition : séparé (cas général) ou intégré au composant.
        let mut separate_controller = false;
        let mut controller: Option<ComPtr<IEditController>> = None;
        unsafe {
            let mut ccid: TUID = [0; 16];
            if component.getControllerClassId(&mut ccid) == vst3::Steinberg::kResultOk && ccid.iter().any(|&b| b != 0) {
                if let Some(c) = module.create::<IEditController>(&ccid) {
                    if c.initialize(host_ptr) == vst3::Steinberg::kResultOk {
                        controller = Some(c);
                        separate_controller = true;
                    }
                }
            }
            if controller.is_none() {
                controller = component.cast::<IEditController>();
            }
        }

        // Connexion directe processeur <-> contrôleur.
        let mut connections = None;
        if separate_controller {
            if let Some(ctrl) = &controller {
                if let (Some(a), Some(b)) = (component.cast::<IConnectionPoint>(), ctrl.cast::<IConnectionPoint>()) {
                    unsafe {
                        a.connect(b.as_ptr());
                        b.connect(a.as_ptr());
                    }
                    connections = Some((a, b));
                }
            }
        }

        if let Some(ctrl) = &controller {
            unsafe {
                let h = handler.as_com_ref::<IComponentHandler>().unwrap().as_ptr();
                ctrl.setComponentHandler(h);
                // Synchronise le contrôleur avec l'état initial du processeur.
                let s = MemoryStream::empty();
                let sp = s.as_com_ref::<IBStream>().unwrap().as_ptr();
                if component.getState(sp) == vst3::Steinberg::kResultOk {
                    s.rewind();
                    ctrl.setComponentState(sp);
                }
            }
        }

        let processor = component
            .cast::<IAudioProcessor>()
            .ok_or_else(|| anyhow!("ce plugin n'est pas un processeur audio"))?;

        let mut inst = PluginInstance {
            entry: entry.clone(),
            uid,
            flags: Arc::new(SlotFlags::default()),
            shared,
            latency: 0,
            in_channels: 0,
            out_channels: 0,
            _module: module,
            _host: host,
            handler,
            component,
            processor,
            controller,
            separate_controller,
            connections,
            from_audio: None,
            in_arrs: Vec::new(),
            out_arrs: Vec::new(),
            active: false,
            editor: None,
        };
        inst.configure_buses();
        Ok(inst)
    }

    /// Négocie une configuration stéréo (ou mono) sur le bus principal.
    fn configure_buses(&mut self) {
        unsafe {
            let c = &self.component;
            let n_in = c.getBusCount(MediaTypes_::kAudio as MediaType, BusDirections_::kInput as BusDirection).max(0) as usize;
            let n_out = c.getBusCount(MediaTypes_::kAudio as MediaType, BusDirections_::kOutput as BusDirection).max(0) as usize;

            let current = |dir: BusDirection, n: usize| -> Vec<SpeakerArrangement> {
                (0..n)
                    .map(|i| {
                        let mut a: SpeakerArrangement = 0;
                        self.processor.getBusArrangement(dir, i as int32, &mut a);
                        a
                    })
                    .collect()
            };
            let mut ins = current(BusDirections_::kInput as BusDirection, n_in);
            let mut outs = current(BusDirections_::kOutput as BusDirection, n_out);

            for main in [STEREO, MONO] {
                let mut ti = ins.clone();
                let mut to = outs.clone();
                if let Some(f) = ti.first_mut() {
                    *f = main;
                }
                if let Some(f) = to.first_mut() {
                    *f = main;
                }
                let r = self.processor.setBusArrangements(
                    ti.as_mut_ptr(),
                    ti.len() as int32,
                    to.as_mut_ptr(),
                    to.len() as int32,
                );
                if r == vst3::Steinberg::kResultOk {
                    break;
                }
            }
            // Relit ce que le plugin a réellement accepté.
            ins = current(BusDirections_::kInput as BusDirection, n_in);
            outs = current(BusDirections_::kOutput as BusDirection, n_out);

            if n_in > 0 {
                c.activateBus(MediaTypes_::kAudio as MediaType, BusDirections_::kInput as BusDirection, 0, 1);
            }
            if n_out > 0 {
                c.activateBus(MediaTypes_::kAudio as MediaType, BusDirections_::kOutput as BusDirection, 0, 1);
            }
            self.in_channels = ins.first().map(|&a| channel_count(a)).unwrap_or(0);
            self.out_channels = outs.first().map(|&a| channel_count(a)).unwrap_or(0);
            self.in_arrs = ins;
            self.out_arrs = outs;
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Prépare le plugin pour le traitement et renvoie la partie temps réel.
    pub fn activate(&mut self, sample_rate: f64, max_block: usize) -> Result<AudioSlot> {
        if self.active {
            self.deactivate();
        }
        unsafe {
            if self.processor.canProcessSampleSize(SymbolicSampleSizes_::kSample32 as int32) != vst3::Steinberg::kResultOk {
                bail!("le plugin ne gère pas l'audio 32 bits flottant");
            }
            let mut setup = ProcessSetup {
                processMode: ProcessModes_::kRealtime as int32,
                symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
                maxSamplesPerBlock: max_block as int32,
                sampleRate: sample_rate,
            };
            if self.processor.setupProcessing(&mut setup) != vst3::Steinberg::kResultOk {
                bail!("le plugin refuse la configuration {sample_rate} Hz / {max_block} échantillons");
            }
            if self.component.setActive(1) != vst3::Steinberg::kResultOk {
                bail!("le plugin refuse de s'activer");
            }
            self.latency = self.processor.getLatencySamples();
        }
        self.active = true;
        self.flags.processing_started.store(false, Ordering::SeqCst);
        self.flags.faulted.store(false, Ordering::SeqCst);

        let (mut tx, rx) = rtrb::RingBuffer::new(2048);
        for change in self.shared.pending.lock().drain(..) {
            let _ = tx.push(change);
        }
        *self.shared.to_audio.lock() = tx;
        self.shared.active.store(true, Ordering::Release);
        let (otx, orx) = rtrb::RingBuffer::new(2048);
        self.from_audio = Some(orx);

        Ok(AudioSlot::new(
            self.uid,
            self._module.clone(),
            self.processor.clone(),
            self.flags.clone(),
            rx,
            otx,
            &self.in_arrs,
            &self.out_arrs,
            max_block,
            sample_rate,
            self.latency,
        ))
    }

    /// À n'appeler que lorsque l'`AudioSlot` correspondant a quitté le thread audio.
    pub fn deactivate(&mut self) {
        if !self.active {
            return;
        }
        self.shared.active.store(false, Ordering::Release);
        unsafe {
            if self.flags.processing_started.swap(false, Ordering::SeqCst) {
                self.processor.setProcessing(0);
            }
            self.component.setActive(0);
        }
        self.active = false;
    }

    /// Lit les états (processeur, contrôleur) pour la sauvegarde.
    pub fn get_states(&self) -> (Vec<u8>, Vec<u8>) {
        unsafe {
            let s = MemoryStream::empty();
            let sp = s.as_com_ref::<IBStream>().unwrap().as_ptr();
            let comp = if self.component.getState(sp) == vst3::Steinberg::kResultOk { s.data() } else { Vec::new() };
            let mut ctrl = Vec::new();
            if self.separate_controller {
                if let Some(c) = &self.controller {
                    let s2 = MemoryStream::empty();
                    let sp2 = s2.as_com_ref::<IBStream>().unwrap().as_ptr();
                    if c.getState(sp2) == vst3::Steinberg::kResultOk {
                        ctrl = s2.data();
                    }
                }
            }
            (comp, ctrl)
        }
    }

    /// Restaure les états. L'appelant doit avoir suspendu le slot audio.
    pub fn set_states(&self, comp: &[u8], ctrl: &[u8]) {
        unsafe {
            if !comp.is_empty() {
                let s = MemoryStream::with_data(comp.to_vec());
                let sp = s.as_com_ref::<IBStream>().unwrap().as_ptr();
                self.component.setState(sp);
                if let Some(c) = &self.controller {
                    s.rewind();
                    c.setComponentState(sp);
                }
            }
            if !ctrl.is_empty() && self.separate_controller {
                if let Some(c) = &self.controller {
                    let s = MemoryStream::with_data(ctrl.to_vec());
                    let sp = s.as_com_ref::<IBStream>().unwrap().as_ptr();
                    c.setState(sp);
                }
            }
        }
    }

    pub fn controller(&self) -> Option<&ComPtr<IEditController>> {
        self.controller.as_ref()
    }

    pub fn has_editor(&self) -> bool {
        self.controller.is_some()
    }

    /// Travail périodique côté interface : remonte les paramètres de sortie
    /// (vu-mètres, réduction de gain…) vers le contrôleur, et renvoie les
    /// drapeaux restartComponent en attente.
    pub fn poll(&mut self) -> i32 {
        if let (Some(rx), Some(ctrl)) = (self.from_audio.as_mut(), self.controller.as_ref()) {
            while let Ok((id, v)) = rx.pop() {
                unsafe {
                    ctrl.setParamNormalized(id, v);
                }
            }
        }
        self.shared.restart_flags.swap(0, Ordering::AcqRel)
    }

    /// Dosage : 1 = tout traité, 0 = son direct.
    pub fn mix(&self) -> f32 {
        1.0 - f32::from_bits(self.flags.dry.load(Ordering::Relaxed))
    }

    pub fn set_mix(&self, mix: f32) {
        self.flags.dry.store((1.0 - mix.clamp(0.0, 1.0)).to_bits(), Ordering::Relaxed);
    }

    pub fn refresh_latency(&mut self) {
        unsafe {
            self.latency = self.processor.getLatencySamples();
        }
    }
}

impl Drop for PluginInstance {
    fn drop(&mut self) {
        // Ordre important : fermer l'éditeur, désactiver, déconnecter, terminer.
        self.editor = None;
        self.deactivate();
        unsafe {
            if let Some((a, b)) = self.connections.take() {
                a.disconnect(b.as_ptr());
                b.disconnect(a.as_ptr());
            }
            if let Some(c) = &self.controller {
                c.setComponentHandler(std::ptr::null_mut());
                if self.separate_controller {
                    c.terminate();
                }
            }
            self.controller = None;
            self.component.terminate();
        }
        let _ = &self.handler;
    }
}

// ---------------------------------------------------------------------------
// Partie temps réel
// ---------------------------------------------------------------------------

struct Bus {
    bufs: Vec<Vec<f32>>,
    ptrs: Vec<*mut f32>,
}

impl Bus {
    fn new(channels: usize, max_block: usize) -> Bus {
        let mut bufs: Vec<Vec<f32>> = (0..channels).map(|_| vec![0.0; max_block]).collect();
        let ptrs = bufs.iter_mut().map(|b| b.as_mut_ptr()).collect();
        Bus { bufs, ptrs }
    }
}

pub struct AudioSlot {
    pub uid: u64,
    pub flags: Arc<SlotFlags>,
    /// Garde le module chargé tant que le processeur vit (voir `module::exit_all`).
    _module: Arc<Module>,
    processor: ComPtr<IAudioProcessor>,
    param_rx: rtrb::Consumer<(ParamID, f64)>,
    param_out: rtrb::Producer<(ParamID, f64)>,
    in_changes: ComWrapper<ParamChanges>,
    out_changes: ComWrapper<ParamChanges>,
    events_in: ComWrapper<EmptyEvents>,
    events_out: ComWrapper<EmptyEvents>,
    ins: Vec<Bus>,
    outs: Vec<Bus>,
    in_abb: Vec<AudioBusBuffers>,
    out_abb: Vec<AudioBusBuffers>,
    ctx: ProcessContext,
    max_block: usize,
    errors: u32,
    /// Son direct retardé de la latence du plugin (pour le dosage sans effet de peigne).
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    dry_pos: usize,
    lat: usize,
}

// Le processeur VST3 est conçu pour être appelé depuis le thread audio ;
// toutes les autres données sont propres à ce slot.
unsafe impl Send for AudioSlot {}

impl AudioSlot {
    #[allow(clippy::too_many_arguments)]
    fn new(
        uid: u64,
        module: Arc<Module>,
        processor: ComPtr<IAudioProcessor>,
        flags: Arc<SlotFlags>,
        param_rx: rtrb::Consumer<(ParamID, f64)>,
        param_out: rtrb::Producer<(ParamID, f64)>,
        in_arrs: &[SpeakerArrangement],
        out_arrs: &[SpeakerArrangement],
        max_block: usize,
        sample_rate: f64,
        latency: u32,
    ) -> AudioSlot {
        let mut ins: Vec<Bus> = in_arrs.iter().map(|&a| Bus::new(channel_count(a), max_block)).collect();
        let mut outs: Vec<Bus> = out_arrs.iter().map(|&a| Bus::new(channel_count(a), max_block)).collect();
        let mk = |b: &mut Bus| {
            let mut abb: AudioBusBuffers = unsafe { std::mem::zeroed() };
            abb.numChannels = b.bufs.len() as int32;
            abb.silenceFlags = 0;
            abb.__field0.channelBuffers32 = if b.ptrs.is_empty() { std::ptr::null_mut() } else { b.ptrs.as_mut_ptr() };
            abb
        };
        let in_abb = ins.iter_mut().map(mk).collect();
        let out_abb = outs.iter_mut().map(mk).collect();

        let mut ctx: ProcessContext = unsafe { std::mem::zeroed() };
        ctx.sampleRate = sample_rate;
        ctx.tempo = 120.0;
        ctx.timeSigNumerator = 4;
        ctx.timeSigDenominator = 4;
        ctx.state = (ProcessContext_::StatesAndFlags_::kTempoValid
            | ProcessContext_::StatesAndFlags_::kTimeSigValid
            | ProcessContext_::StatesAndFlags_::kContTimeValid) as u32;

        AudioSlot {
            uid,
            flags,
            _module: module,
            processor,
            param_rx,
            param_out,
            in_changes: ParamChanges::new(),
            out_changes: ParamChanges::new(),
            events_in: ComWrapper::new(EmptyEvents),
            events_out: ComWrapper::new(EmptyEvents),
            ins,
            outs,
            in_abb,
            out_abb,
            ctx,
            max_block,
            errors: 0,
            dry_l: vec![0.0; latency as usize + max_block + 1],
            dry_r: vec![0.0; latency as usize + max_block + 1],
            dry_pos: 0,
            lat: latency as usize,
        }
    }

    /// Rack éteint : le plugin n'est pas appelé, mais une demande de suspension
    /// (rappel de scène) reçoit sa réponse. Les réglages restent en file pour la reprise.
    pub fn idle(&self) {
        let f = &*self.flags;
        f.suspend_ack.store(f.suspend_req.load(Ordering::Acquire), Ordering::Release);
        f.cpu.store(0, Ordering::Relaxed);
    }

    /// Note la charge d'un bloc (temps passé / temps disponible), lissée. Thread audio.
    pub fn note_load(&self, load: f32) {
        let c = &self.flags.cpu;
        let prev = f32::from_bits(c.load(Ordering::Relaxed));
        c.store((prev * 0.9 + load * 0.1).to_bits(), Ordering::Relaxed);
    }

    /// Traite `n` échantillons de `l`/`r` sur place. Thread audio.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        let f = &*self.flags;
        if f.suspend_req.load(Ordering::Acquire) {
            f.suspend_ack.store(true, Ordering::Release);
            return;
        }
        f.suspend_ack.store(false, Ordering::Release);
        if f.bypass.load(Ordering::Relaxed) || f.faulted.load(Ordering::Relaxed) {
            // On vide quand même la file pour ne pas la saturer.
            while self.param_rx.pop().is_ok() {}
            return;
        }
        let n = n.min(self.max_block);
        if n == 0 {
            return;
        }

        store_peak(&f.peak_in, &l[..n]);
        store_peak(&f.peak_in, &r[..n]);
        let cap = self.dry_l.len();
        for i in 0..n {
            let k = (self.dry_pos + i) % cap;
            self.dry_l[k] = l[i];
            self.dry_r[k] = r[i];
        }
        unsafe {
            if !f.processing_started.load(Ordering::Relaxed) {
                self.processor.setProcessing(1);
                f.processing_started.store(true, Ordering::Release);
            }

            self.in_changes.clear();
            while let Ok((id, v)) = self.param_rx.pop() {
                self.in_changes.push(id, 0, v);
            }
            self.out_changes.clear();

            // Entrées : bus principal alimenté par L/R, bus auxiliaires en silence.
            for (bi, bus) in self.ins.iter_mut().enumerate() {
                let nch = bus.bufs.len();
                for (ch, buf) in bus.bufs.iter_mut().enumerate() {
                    let dst = &mut buf[..n];
                    if bi == 0 {
                        match (nch, ch) {
                            (1, 0) => {
                                for i in 0..n {
                                    dst[i] = 0.5 * (l[i] + r[i]);
                                }
                            }
                            (_, 0) => dst.copy_from_slice(&l[..n]),
                            (_, 1) => dst.copy_from_slice(&r[..n]),
                            _ => dst.fill(0.0),
                        }
                    } else {
                        dst.fill(0.0);
                    }
                }
            }
            for bus in self.outs.iter_mut() {
                for buf in bus.bufs.iter_mut() {
                    buf[..n].fill(0.0);
                }
            }
            for a in self.in_abb.iter_mut().chain(self.out_abb.iter_mut()) {
                a.silenceFlags = 0;
            }

            let mut data = ProcessData {
                processMode: ProcessModes_::kRealtime as int32,
                symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
                numSamples: n as int32,
                numInputs: self.in_abb.len() as int32,
                numOutputs: self.out_abb.len() as int32,
                inputs: if self.in_abb.is_empty() { std::ptr::null_mut() } else { self.in_abb.as_mut_ptr() },
                outputs: if self.out_abb.is_empty() { std::ptr::null_mut() } else { self.out_abb.as_mut_ptr() },
                inputParameterChanges: self.in_changes.as_com_ref::<IParameterChanges>().unwrap().as_ptr(),
                outputParameterChanges: self.out_changes.as_com_ref::<IParameterChanges>().unwrap().as_ptr(),
                inputEvents: self.events_in.as_com_ref::<IEventList>().unwrap().as_ptr(),
                outputEvents: self.events_out.as_com_ref::<IEventList>().unwrap().as_ptr(),
                processContext: &mut self.ctx,
            };

            let res = self.processor.process(&mut data);
            self.ctx.continousTimeSamples += n as i64;
            self.ctx.projectTimeSamples += n as i64;

            if res != vst3::Steinberg::kResultOk {
                f.proc_errors.fetch_add(1, Ordering::Relaxed);
                self.errors += 1;
                if self.errors > 200 {
                    // Le plugin échoue en continu : on le contourne pour garder le son.
                    f.faulted.store(true, Ordering::Release);
                }
                return;
            }
            self.errors = 0;

            // Sortie : bus principal vers L/R, avec protection contre les NaN/Inf.
            if let Some(bus) = self.outs.first() {
                let nch = bus.bufs.len();
                let mut bad = false;
                for b in &bus.bufs {
                    if b[..n].iter().any(|x| !x.is_finite()) {
                        bad = true;
                    }
                }
                if bad {
                    f.nan_events.fetch_add(1, Ordering::Relaxed);
                } else if nch == 1 {
                    l[..n].copy_from_slice(&bus.bufs[0][..n]);
                    r[..n].copy_from_slice(&bus.bufs[0][..n]);
                } else if nch >= 2 {
                    l[..n].copy_from_slice(&bus.bufs[0][..n]);
                    r[..n].copy_from_slice(&bus.bufs[1][..n]);
                }
            }

            let dry = f32::from_bits(f.dry.load(Ordering::Relaxed)).clamp(0.0, 1.0);
            if dry > 0.0 {
                let wet = 1.0 - dry;
                for i in 0..n {
                    let k = (self.dry_pos + i + cap - self.lat.min(cap - 1)) % cap;
                    l[i] = wet * l[i] + dry * self.dry_l[k];
                    r[i] = wet * r[i] + dry * self.dry_r[k];
                }
            }
            self.dry_pos = (self.dry_pos + n) % cap;
            f.process_calls.fetch_add(1, Ordering::Relaxed);
            store_peak(&f.peak_out, &l[..n]);
            store_peak(&f.peak_out, &r[..n]);

            if !self.out_changes.is_empty() {
                let tx = &mut self.param_out;
                self.out_changes.for_each_last(|id, v| {
                    let _ = tx.push((id, v));
                });
            }
        }
    }
}
