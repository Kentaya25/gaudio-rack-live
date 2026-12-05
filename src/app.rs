//! Interface graphique (egui). Toute la logique est dans `rack.rs` : ici on
//! dessine, on collecte les actions de l'utilisateur, puis on les applique.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use anyhow::{anyhow, Result};
use eframe::egui::{self, Color32, RichText, Stroke};

use crate::engine::{self, AudioSettings, DeviceInfo};
use crate::midi::{self, MidiIn};
use crate::rack::Rack;
use crate::session::{self, Session};
use crate::vst::module::ClassEntry;
use crate::vst::scan::{self, PluginCache, ScanEvent};

const ACCENT: Color32 = Color32::from_rgb(0xF2, 0x9D, 0x38);
const OK_GREEN: Color32 = Color32::from_rgb(0x4C, 0xC3, 0x6B);
const DANGER: Color32 = Color32::from_rgb(0xE5, 0x48, 0x4D);
const MUTED: Color32 = Color32::from_rgb(0x8A, 0x8F, 0x98);

pub fn run() -> Result<()> {
    // Beaucoup de plugins Windows utilisent COM sur le thread de l'interface.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Com::CoInitializeEx(std::ptr::null(), 2 /* COINIT_APARTMENTTHREADED */);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RackLive")
            .with_inner_size([1180.0, 720.0])
            .with_min_inner_size([860.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native("RackLive", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
        .map_err(|e| anyhow!("{e}"))
}

enum Action {
    Add(ClassEntry),
    Remove(usize),
    Move(usize, usize),
    Bypass(usize, bool),
    Editor(usize),
    ResetFault(usize),
    SnapNew,
    SnapRecall(usize),
    SnapUpdate(usize),
    SnapDelete(usize),
    SnapMove(usize, usize),
    StartAudio,
    StopAudio,
    ApplySettings(AudioSettings),
    Rescan(bool),
    Save,
    UseInputChannel(usize),
}

struct App {
    rack: Rack,
    cache: PluginCache,
    classes: Vec<ClassEntry>,
    scan_rx: Option<Receiver<ScanEvent>>,
    scan_ctl: Option<scan::ScanControl>,
    scan_since_save: usize,
    scan_progress: Option<(usize, usize, String)>,
    filter: String,
    open_vendors: std::collections::HashSet<String>,
    show_settings: bool,
    draft: AudioSettings,
    hosts: Vec<String>,
    devices: (Vec<DeviceInfo>, Vec<DeviceInfo>),
    devices_host: String,
    midi_ports: Vec<String>,
    midi: Option<MidiIn>,
    midi_tx: Sender<u8>,
    midi_rx: Receiver<u8>,
    meters: [f32; 4],
    owner: Option<isize>,
    renaming: Option<(usize, String)>,
    confirm_remove: Option<usize>,
    new_path: String,
    ctx: egui::Context,
    pending_autostart: bool,
    diag: crate::diag::Diag,
    show_diag: bool,
}

fn window_handle(cc: &eframe::CreationContext<'_>) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> App {
        setup_style(&cc.egui_ctx);
        let first_launch = !session::session_path().exists();
        let sess: Session = session::read_json(&session::session_path()).unwrap_or_default();
        let mut rack = Rack::new(sess);
        rack.begin_restore();

        let cache: PluginCache = session::read_json(&session::plugin_cache_path()).unwrap_or_default();
        let classes = cache.all_classes();
        let (midi_tx, midi_rx) = channel();
        let draft = rack.session.audio.clone();

        let mut app = App {
            rack,
            cache,
            classes,
            scan_rx: None,
            scan_ctl: None,
            scan_since_save: 0,
            scan_progress: None,
            filter: String::new(),
            open_vendors: Default::default(),
            show_settings: first_launch,
            draft,
            hosts: engine::host_names(),
            devices: (vec![], vec![]),
            devices_host: String::new(),
            midi_ports: midi::list_ports(),
            midi: None,
            midi_tx,
            midi_rx,
            meters: [0.0; 4],
            owner: window_handle(cc),
            renaming: None,
            confirm_remove: None,
            new_path: String::new(),
            ctx: cc.egui_ctx.clone(),
            pending_autostart: false,
            diag: Default::default(),
            show_diag: false,
        };
        app.start_scan(false);
        if let Some(port) = app.rack.session.midi_input.clone() {
            app.connect_midi(&port);
        }
        // L'audio démarre une fois la session rechargée (voir `ui`).
        app.pending_autostart = app.rack.session.audio.autostart && !first_launch;
        app
    }

    fn start_scan(&mut self, force: bool) {
        if self.scan_rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let ctl = scan::spawn_scan(self.cache.clone(), self.rack.session.extra_vst3_paths.clone(), force, tx, move || {
            ctx.request_repaint()
        });
        self.scan_ctl = Some(ctl);
        self.scan_rx = Some(rx);
    }

    fn connect_midi(&mut self, port: &str) {
        self.midi = None;
        let ctx = self.ctx.clone();
        match midi::connect(port, self.midi_tx.clone(), move || ctx.request_repaint()) {
            Ok(m) => {
                self.midi = Some(m);
                self.rack.info(format!("MIDI connecté : {port}"));
            }
            Err(e) => self.rack.info(format!("MIDI : {e:#}")),
        }
    }

    fn refresh_devices(&mut self) {
        self.devices = engine::list_devices(&self.draft.host);
        self.devices_host = self.draft.host.clone();
    }

    fn apply(&mut self, actions: Vec<Action>) {
        for a in actions {
            match a {
                Action::Add(e) => {
                    if let Err(err) = self.rack.add_plugin(&e) {
                        self.rack.info(format!("Impossible d'ajouter {} : {err:#}", e.name));
                    }
                }
                Action::Remove(i) => self.rack.remove_plugin(i),
                Action::Move(a, b) => self.rack.move_plugin(a, b),
                Action::Bypass(i, b) => self.rack.set_bypass(i, b),
                Action::Editor(i) => self.rack.toggle_editor(i, self.owner),
                Action::ResetFault(i) => self.rack.reset_fault(i),
                Action::SnapNew => self.rack.snapshot_new(),
                Action::SnapRecall(i) => self.rack.snapshot_recall(i),
                Action::SnapUpdate(i) => self.rack.snapshot_update(i),
                Action::SnapDelete(i) => self.rack.snapshot_delete(i),
                Action::SnapMove(a, b) => self.rack.snapshot_move(a, b),
                Action::StartAudio => {
                    if let Err(e) = self.rack.start_audio() {
                        self.rack.info(format!("Démarrage audio impossible : {e:#}"));
                    }
                }
                Action::StopAudio => {
                    self.rack.session.audio.autostart = false;
                    self.rack.stop_audio();
                }
                Action::ApplySettings(s) => match self.rack.set_audio_settings(s) {
                    Ok(()) => {
                        self.show_settings = false;
                        self.rack.save();
                    }
                    Err(e) => self.rack.info(format!("Réglages refusés : {e:#}")),
                },
                Action::Rescan(force) => self.start_scan(force),
                Action::Save => {
                    self.rack.save();
                    self.rack.info("Session enregistrée");
                }
                Action::UseInputChannel(c) => {
                    let mut a = self.rack.session.audio.clone();
                    a.in_l = c;
                    a.in_r = c;
                    self.draft = a.clone();
                    match self.rack.set_audio_settings(a) {
                        Ok(()) => self.rack.info(format!("Entrée : canal {} (mono)", c + 1)),
                        Err(e) => self.rack.info(format!("Changement de canal impossible : {e:#}")),
                    }
                    self.diag = Default::default();
                }
            }
        }
    }

    fn poll_background(&mut self) {
        if let Some(rx) = &self.scan_rx {
            let mut done = None;
            let mut changed = false;
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    ScanEvent::Progress { done: d, total, current } => self.scan_progress = Some((d, total, current)),
                    ScanEvent::Module(p, m) => {
                        // Les plugins apparaissent dans la liste au fur et à mesure.
                        self.cache.modules.insert(p, m);
                        self.scan_since_save += 1;
                        changed = true;
                    }
                    ScanEvent::Done(c) => done = Some(c),
                }
            }
            if changed {
                self.classes = self.cache.all_classes();
                if self.scan_since_save >= 10 {
                    let _ = session::write_json(&session::plugin_cache_path(), &self.cache);
                    self.scan_since_save = 0;
                }
            }
            if let Some(c) = done {
                let cancelled = self.scan_ctl.as_ref().is_some_and(|c| c.cancel.load(Ordering::Relaxed));
                self.scan_rx = None;
                self.scan_ctl = None;
                self.scan_progress = None;
                self.cache = c;
                self.classes = self.cache.all_classes();
                let fails = self.cache.failures().len();
                let _ = session::write_json(&session::plugin_cache_path(), &self.cache);
                let n = self.classes.len();
                self.rack.info(format!(
                    "{}{n} plugin{} disponible{}{}",
                    if cancelled { "Analyse arrêtée · " } else { "" },
                    if n > 1 { "s" } else { "" },
                    if n > 1 { "s" } else { "" },
                    if fails > 0 { format!(", {fails} fichier(s) ignoré(s)") } else { String::new() }
                ));
            }
        }
        while let Ok(pc) = self.midi_rx.try_recv() {
            if self.rack.session.midi_program_change && (pc as usize) < self.rack.session.snapshots.len() {
                self.rack.snapshot_recall(pc as usize);
            }
        }
    }
}

fn setup_style(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        for (ts, font) in s.text_styles.iter_mut() {
            font.size = match ts {
                egui::TextStyle::Heading => 20.0,
                egui::TextStyle::Body | egui::TextStyle::Button => 15.0,
                egui::TextStyle::Small => 12.0,
                egui::TextStyle::Monospace => 14.0,
                _ => font.size,
            };
        }
        s.visuals.selection.bg_fill = ACCENT.linear_multiply(0.6);
    });
}

#[derive(Clone, Copy)]
enum Icon {
    Up,
    Down,
    Close,
}

/// Petit bouton avec une icône dessinée (indépendant des polices installées).
fn icon_button(ui: &mut egui::Ui, icon: Icon, enabled: bool) -> egui::Response {
    let r = ui.add_enabled(enabled, egui::Button::new("").min_size(egui::vec2(26.0, 24.0)));
    let c = r.rect.center();
    let col = if enabled { ui.visuals().text_color() } else { Color32::from_gray(80) };
    let p = ui.painter();
    let s = 5.0;
    match icon {
        Icon::Up => {
            p.add(egui::Shape::convex_polygon(
                vec![egui::pos2(c.x, c.y - s), egui::pos2(c.x + s, c.y + s * 0.6), egui::pos2(c.x - s, c.y + s * 0.6)],
                col,
                Stroke::NONE,
            ));
        }
        Icon::Down => {
            p.add(egui::Shape::convex_polygon(
                vec![egui::pos2(c.x - s, c.y - s * 0.6), egui::pos2(c.x + s, c.y - s * 0.6), egui::pos2(c.x, c.y + s)],
                col,
                Stroke::NONE,
            ));
        }
        Icon::Close => {
            let st = Stroke::new(1.8, col);
            p.line_segment([egui::pos2(c.x - s, c.y - s), egui::pos2(c.x + s, c.y + s)], st);
            p.line_segment([egui::pos2(c.x + s, c.y - s), egui::pos2(c.x - s, c.y + s)], st);
        }
    };
    r
}

fn status_dot(ui: &mut egui::Ui, col: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 5.0, col);
}

fn db(v: f32) -> f32 {
    if v <= 1e-6 {
        -90.0
    } else {
        20.0 * v.log10()
    }
}

/// Vu-mètre horizontal en dBFS (-60 → 0).
fn meter(ui: &mut egui::Ui, label: &str, value: f32, width: f32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).small().color(MUTED));
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 10.0), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 2.0, Color32::from_gray(35));
        let d = db(value);
        let frac = ((d + 60.0) / 60.0).clamp(0.0, 1.0);
        let col = if d > -1.0 {
            DANGER
        } else if d > -9.0 {
            Color32::from_rgb(0xE8, 0xC5, 0x47)
        } else {
            OK_GREEN
        };
        let mut r = rect;
        r.set_width(rect.width() * frac);
        p.rect_filled(r, 2.0, col);
        // Repère -18 dBFS (niveau nominal).
        let x = rect.left() + rect.width() * (42.0 / 60.0);
        p.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], Stroke::new(1.0, Color32::from_gray(90)));
        ui.label(RichText::new(if d < -89.0 { "  -inf".into() } else { format!("{d:6.1}") }).small().monospace());
    });
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Rechargement progressif : la fenêtre reste réactive pendant le chargement.
        if self.rack.is_restoring() {
            let left = self.rack.restore_step();
            let total = self.rack.restore_total;
            self.rack.info(format!("Chargement de la session : {}/{total}", total - left));
            ui.ctx().request_repaint();
        } else if self.pending_autostart {
            self.pending_autostart = false;
            if let Err(e) = self.rack.start_audio() {
                self.rack.info(format!("Démarrage audio impossible : {e:#}"));
                self.rack.schedule_restart();
            }
        }
        self.rack.tick();
        self.poll_background();
        let ctx = ui.ctx().clone();
        ctx.request_repaint_after(Duration::from_millis(33));

        // Vu-mètres avec retombée.
        let m = &self.rack.engine.meters;
        let now = [
            engine::take_peak(&m.in_l),
            engine::take_peak(&m.in_r),
            engine::take_peak(&m.out_l),
            engine::take_peak(&m.out_r),
        ];
        for (d, n) in self.meters.iter_mut().zip(now) {
            *d = n.max(*d * 0.85);
        }
        self.diag.update(&self.rack);

        let mut actions: Vec<Action> = Vec::new();

        // Raccourcis : 1 à 9 rappellent les snapshots (hors saisie de texte).
        if ctx.memory(|m| m.focused().is_none()) {
            ctx.input(|i| {
                let keys = [
                    egui::Key::Num1,
                    egui::Key::Num2,
                    egui::Key::Num3,
                    egui::Key::Num4,
                    egui::Key::Num5,
                    egui::Key::Num6,
                    egui::Key::Num7,
                    egui::Key::Num8,
                    egui::Key::Num9,
                ];
                for (k, key) in keys.iter().enumerate() {
                    if i.key_pressed(*key) && k < self.rack.session.snapshots.len() {
                        actions.push(Action::SnapRecall(k));
                    }
                }
            });
        }

        self.top_bar(ui, &mut actions);
        self.log_bar(ui);
        self.plugin_browser(ui, &mut actions);
        self.snapshot_panel(ui, &mut actions);
        egui::CentralPanel::default().show(ui, |ui| self.chain_view(ui, &mut actions));
        if self.show_settings {
            self.settings_window(&ctx, &mut actions);
        }
        if self.show_diag {
            self.diag_window(&ctx);
        }
        self.apply(actions);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.rack.shutdown();
        self.rack.plugins.clear();
    }
}

impl App {
    fn top_bar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading(RichText::new("RackLive").strong().color(ACCENT));
                ui.separator();
                match &self.rack.engine.running {
                    Some(n) => {
                        status_dot(ui, OK_GREEN);
                        let ms = match n.buffer {
                            cpal::BufferSize::Fixed(b) => format!("{:.1} ms", b as f32 * 1000.0 / n.sample_rate as f32),
                            cpal::BufferSize::Default => "auto".into(),
                        };
                        ui.label(format!("{} Hz · tampon {}", n.sample_rate, ms));
                        let cpu = engine::cpu_load(&self.rack.engine.meters) * 100.0;
                        let col = if cpu > 80.0 { DANGER } else if cpu > 50.0 { ACCENT } else { MUTED };
                        ui.label(RichText::new(format!("CPU {cpu:.0} %")).color(col));
                        let u = self.rack.engine.meters.underruns.load(Ordering::Relaxed);
                        let x = self.rack.engine.meters.xruns.load(Ordering::Relaxed);
                        if u + x > 0 {
                            ui.label(RichText::new(format!("coupures {}", u + x)).color(ACCENT)).on_hover_text(format!(
                                "{u} trou(s) dans le tampon d'entrée, {x} signalé(s) par le pilote.\n\
                                 Quelques-uns au démarrage, c'est normal. S'ils augmentent régulièrement, \
                                 monte la taille du tampon ou passe en ASIO."
                            ));
                        }
                        if ui.button("Arrêter").clicked() {
                            actions.push(Action::StopAudio);
                        }
                    }
                    None => {
                        status_dot(ui, DANGER);
                        ui.label("Audio arrêté");
                        if ui.button("Démarrer").clicked() {
                            self.rack.session.audio.autostart = true;
                            actions.push(Action::StartAudio);
                        }
                    }
                }
                if ui.button("Réglages audio").clicked() {
                    self.draft = self.rack.session.audio.clone();
                    self.show_settings = true;
                }
                if ui.button("Diagnostic").on_hover_text("Montre où passe le signal ; texte à copier pour l'assistance").clicked() {
                    self.show_diag = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let muted = self.rack.engine.controls.mute.load(Ordering::Relaxed);
                    let b = egui::Button::new(RichText::new(if muted { "  MUET  " } else { " Couper " }).strong())
                        .fill(if muted { DANGER } else { Color32::from_gray(50) });
                    if ui.add(b).on_hover_text("Coupe immédiatement toute la sortie").clicked() {
                        self.rack.engine.controls.mute.store(!muted, Ordering::Relaxed);
                    }
                    if ui.button("Enregistrer").clicked() {
                        actions.push(Action::Save);
                    }
                });
            });
            ui.add_space(4.0);
        });
    }

    fn log_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("log").show(ui, |ui| {
            if let Some((t, m)) = self.rack.log.last() {
                let fresh = t.elapsed() < Duration::from_secs(8);
                ui.label(RichText::new(m).small().color(if fresh { Color32::from_gray(220) } else { MUTED }));
            } else {
                ui.label(RichText::new("Prêt").small().color(MUTED));
            }
        });
    }

    fn plugin_browser(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::Panel::left("browser").resizable(true).default_size(290.0).show(ui, |ui| {
            ui.add_space(6.0);
            ui.heading("Plugins");
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Rechercher…").desired_width(f32::INFINITY));
            if let Some((d, t, name)) = &self.scan_progress {
                // Barre seule sur sa ligne : elle ne doit jamais élargir le panneau.
                ui.add(egui::ProgressBar::new(if *t > 0 { *d as f32 / *t as f32 } else { 0.0 }).text(format!("{d}/{t} {name}")));
                if ui.small_button("Arrêter l'analyse").on_hover_text("Les plugins déjà trouvés restent disponibles").clicked() {
                    if let Some(c) = &self.scan_ctl {
                        c.cancel.store(true, Ordering::Relaxed);
                    }
                }
            }
            ui.separator();
            let f = self.filter.to_lowercase();
            let list: Vec<&ClassEntry> = self
                .classes
                .iter()
                .filter(|c| f.is_empty() || c.name.to_lowercase().contains(&f) || c.vendor.to_lowercase().contains(&f))
                .collect();
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 70.0).show(ui, |ui| {
                if self.classes.is_empty() && self.scan_rx.is_none() {
                    ui.label(RichText::new("Aucun plugin VST3 trouvé.").color(MUTED));
                }
                let mut vendor: Option<String> = None;
                let mut open = false;
                for c in list {
                    if vendor.as_deref() != Some(c.vendor.as_str()) {
                        vendor = Some(c.vendor.clone());
                        open = !f.is_empty() || self.open_vendors.contains(&c.vendor);
                        let title = format!("{} {}", if open { "–" } else { "+" }, if c.vendor.is_empty() { "?" } else { &c.vendor });
                        if ui.add(egui::Button::selectable(false, RichText::new(title).strong()).frame(false)).clicked() && f.is_empty() {
                            if !self.open_vendors.remove(&c.vendor) {
                                self.open_vendors.insert(c.vendor.clone());
                            }
                        }
                    }
                    if open {
                        let r = ui
                            .add(egui::Button::selectable(false, format!("    {}", c.name)).frame(false))
                            .on_hover_text(format!("{}\nDouble-clic pour l'ajouter à la chaîne", c.sub_categories));
                        if r.double_clicked() {
                            actions.push(Action::Add(c.clone()));
                        }
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.add_enabled(self.scan_rx.is_none(), egui::Button::new("Rechercher les nouveaux")).clicked() {
                    actions.push(Action::Rescan(false));
                }
                if ui
                    .add_enabled(self.scan_rx.is_none(), egui::Button::new("Tout réanalyser"))
                    .on_hover_text("Réanalyse tous les fichiers, même déjà connus")
                    .clicked()
                {
                    actions.push(Action::Rescan(true));
                }
            });
            let fails = self.cache.failures();
            if !fails.is_empty() {
                ui.collapsing(RichText::new(format!("{} fichier(s) ignoré(s)", fails.len())).small().color(MUTED), |ui| {
                    for (p, e) in fails {
                        ui.label(RichText::new(format!("{} — {e}", p.file_name().unwrap_or_default().to_string_lossy())).small());
                    }
                });
            }
        });
    }

    fn snapshot_panel(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::Panel::right("snapshots").resizable(true).default_size(300.0).show(ui, |ui| {
            ui.add_space(6.0);
            ui.heading("Snapshots");
            if ui
                .add(egui::Button::new(RichText::new("+ Capturer l'état actuel").strong()).min_size(egui::vec2(ui.available_width(), 30.0)))
                .on_hover_text("Enregistre les réglages de tous les plugins et leur bypass")
                .clicked()
            {
                actions.push(Action::SnapNew);
            }
            ui.add_space(4.0);
            let active = self.rack.session.active_snapshot;
            let n = self.rack.session.snapshots.len();
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 120.0).show(ui, |ui| {
                for i in 0..n {
                    let is_active = active == Some(i);
                    let frame = egui::Frame::group(ui.style())
                        .fill(if is_active { ACCENT.linear_multiply(0.25) } else { Color32::from_gray(32) })
                        .stroke(Stroke::new(1.0, if is_active { ACCENT } else { Color32::from_gray(55) }));
                    frame.show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("{}", i + 1)).monospace().color(if i < 9 { ACCENT } else { MUTED }));
                            if let Some((ri, text)) = &mut self.renaming {
                                if *ri == i {
                                    let r = ui.text_edit_singleline(text);
                                    if r.lost_focus() || ui.input(|x| x.key_pressed(egui::Key::Enter)) {
                                        let t = text.trim().to_string();
                                        if !t.is_empty() {
                                            self.rack.session.snapshots[i].name = t;
                                            self.rack.mark_dirty();
                                        }
                                        self.renaming = None;
                                    } else {
                                        r.request_focus();
                                    }
                                    return;
                                }
                            }
                            let name = self.rack.session.snapshots[i].name.clone();
                            let r = ui.add(egui::Button::selectable(is_active, RichText::new(&name).strong()).frame(false));
                            if r.clicked() {
                                actions.push(Action::SnapRecall(i));
                            }
                            if r.double_clicked() {
                                self.renaming = Some((i, name));
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui.small_button("Rappeler").clicked() {
                                actions.push(Action::SnapRecall(i));
                            }
                            if ui.small_button("Mettre à jour").on_hover_text("Remplace par les réglages actuels").clicked() {
                                actions.push(Action::SnapUpdate(i));
                            }
                            if icon_button(ui, Icon::Up, i > 0).clicked() {
                                actions.push(Action::SnapMove(i, i - 1));
                            }
                            if icon_button(ui, Icon::Down, i + 1 < n).clicked() {
                                actions.push(Action::SnapMove(i, i + 1));
                            }
                            if icon_button(ui, Icon::Close, true).on_hover_text("Supprimer (double-clic)").double_clicked() {
                                actions.push(Action::SnapDelete(i));
                            }
                        });
                    });
                }
                if n == 0 {
                    ui.label(RichText::new("Règle tes plugins, puis capture l'état pour pouvoir le rappeler d'un clic.").small().color(MUTED));
                }
            });
            ui.separator();
            ui.label(RichText::new("Touches 1–9 · double-clic sur un nom pour le renommer").small().color(MUTED));
            ui.horizontal(|ui| {
                ui.label("MIDI");
                let cur = self.midi.as_ref().map(|m| m.port_name.clone());
                let mut chosen: Option<Option<String>> = None;
                egui::ComboBox::from_id_salt("midi")
                    .selected_text(cur.clone().unwrap_or_else(|| "Aucun".into()))
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(cur.is_none(), "Aucun").clicked() {
                            chosen = Some(None);
                        }
                        for p in &self.midi_ports {
                            if ui.selectable_label(cur.as_deref() == Some(p), p).clicked() {
                                chosen = Some(Some(p.clone()));
                            }
                        }
                    });
                if ui.small_button("Actualiser").on_hover_text("Actualiser la liste MIDI").clicked() {
                    self.midi_ports = midi::list_ports();
                }
                if let Some(c) = chosen {
                    self.rack.session.midi_input = c.clone();
                    self.rack.mark_dirty();
                    match c {
                        Some(p) => self.connect_midi(&p),
                        None => self.midi = None,
                    }
                }
            });
            if ui
                .checkbox(&mut self.rack.session.midi_program_change, "Program Change n = snapshot n+1")
                .changed()
            {
                self.rack.mark_dirty();
            }
        });
    }

    fn chain_view(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.add_space(6.0);
        let w = (ui.available_width() - 120.0).clamp(120.0, 420.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("ENTRÉE").strong());
            if ui
                .add(egui::Slider::new(&mut self.rack.session.in_gain_db, -24.0..=24.0).suffix(" dB").text("gain"))
                .changed()
            {
                self.rack.apply_gains();
                self.rack.mark_dirty();
            }
        });
        meter(ui, "L", self.meters[0], w);
        meter(ui, "R", self.meters[1], w);
        if let Some(problem) = self.diag.problem(&self.rack) {
            egui::Frame::group(ui.style()).stroke(Stroke::new(1.0, ACCENT)).fill(ACCENT.linear_multiply(0.12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(problem.message(&self.rack)).color(Color32::from_gray(235)));
                ui.horizontal(|ui| {
                    if let crate::diag::Problem::WrongChannel(c) = problem {
                        if ui.button(RichText::new(format!("Utiliser le canal {}", c + 1)).strong()).clicked() {
                            actions.push(Action::UseInputChannel(c));
                        }
                    }
                    if ui.button("Réglages audio").clicked() {
                        self.draft = self.rack.session.audio.clone();
                        self.show_settings = true;
                    }
                });
            });
        }
        ui.add_space(6.0);
        ui.separator();

        let n = self.rack.plugins.len();
        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 90.0).show(ui, |ui| {
            if n == 0 {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("La chaîne est vide").heading().color(MUTED));
                    ui.label(RichText::new("Double-clique sur un plugin dans la liste de gauche pour l'ajouter.").color(MUTED));
                });
            }
            for i in 0..n {
                let p = &self.rack.plugins[i];
                let bypass = p.flags.bypass.load(Ordering::Relaxed);
                let faulted = p.flags.faulted.load(Ordering::Relaxed);
                let nans = p.flags.nan_events.load(Ordering::Relaxed);
                let editor_open = p.editor.is_some();
                let frame = egui::Frame::group(ui.style())
                    .fill(if bypass { Color32::from_gray(28) } else { Color32::from_gray(38) })
                    .stroke(Stroke::new(1.0, if faulted { DANGER } else { Color32::from_gray(60) }))
                    .inner_margin(egui::Margin::symmetric(10, 8));
                frame.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{:>2}", i + 1)).monospace().color(MUTED));
                        ui.vertical(|ui| {
                            let title = RichText::new(&p.entry.name).strong().size(16.0);
                            ui.label(if bypass { title.color(MUTED).strikethrough() } else { title });
                            let mut info = format!("{} · entrée {} / sortie {} canaux", p.entry.vendor, p.in_channels, p.out_channels);
                            if p.latency > 0 {
                                if let Some(nn) = &self.rack.engine.running {
                                    info += &format!(" · latence {:.1} ms", p.latency as f32 * 1000.0 / nn.sample_rate as f32);
                                }
                            }
                            ui.label(RichText::new(info).small().color(MUTED));
                            if self.rack.engine.is_running() && !bypass {
                                let (pi, po) = self.diag.plug.get(&p.uid).copied().unwrap_or((0.0, 0.0));
                                if p.flags.process_calls.load(Ordering::Relaxed) == 0 {
                                    ui.label(RichText::new("ne traite pas encore le son").small().color(DANGER));
                                } else {
                                    let f = |v: f32| if v <= 1e-6 { "-inf".to_string() } else { format!("{:.1}", 20.0 * v.log10()) };
                                    ui.label(RichText::new(format!("niveau {} > {} dBFS", f(pi), f(po))).monospace().size(11.0).color(MUTED));
                                }
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if self.confirm_remove == Some(i) {
                                if ui.button("Annuler").clicked() {
                                    self.confirm_remove = None;
                                }
                                if ui.button(RichText::new("Retirer").color(DANGER)).clicked() {
                                    actions.push(Action::Remove(i));
                                    self.confirm_remove = None;
                                }
                                ui.label(RichText::new("Retirer ce plugin ?").color(DANGER));
                                return;
                            }
                            if icon_button(ui, Icon::Close, true).on_hover_text("Retirer de la chaîne").clicked() {
                                self.confirm_remove = Some(i);
                            }
                            if icon_button(ui, Icon::Down, i + 1 < n).on_hover_text("Descendre").clicked() {
                                actions.push(Action::Move(i, i + 1));
                            }
                            if icon_button(ui, Icon::Up, i > 0).on_hover_text("Monter").clicked() {
                                actions.push(Action::Move(i, i - 1));
                            }
                            if ui
                                .add_enabled(p.has_editor(), egui::Button::selectable(editor_open, "Interface"))
                                .clicked()
                            {
                                actions.push(Action::Editor(i));
                            }
                            let bp = egui::Button::new(if bypass { "Bypass" } else { "Actif" })
                                .fill(if bypass { Color32::from_gray(55) } else { OK_GREEN.linear_multiply(0.45) });
                            if ui.add(bp).on_hover_text("Contourne le plugin sans le retirer").clicked() {
                                actions.push(Action::Bypass(i, !bypass));
                            }
                            if faulted || nans > 0 {
                                let msg = if faulted { "EN ERREUR" } else { "NaN" };
                                if ui
                                    .button(RichText::new(msg).color(DANGER))
                                    .on_hover_text("Le plugin a produit des erreurs ou des valeurs invalides : il est contourné pour protéger la sortie. Clic pour réessayer.")
                                    .clicked()
                                {
                                    actions.push(Action::ResetFault(i));
                                }
                            }
                        });
                    });
                });
                ui.add_space(2.0);
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new("SORTIE").strong());
            if ui
                .add(egui::Slider::new(&mut self.rack.session.out_gain_db, -60.0..=12.0).suffix(" dB").text("volume"))
                .changed()
            {
                self.rack.apply_gains();
                self.rack.mark_dirty();
            }
        });
        meter(ui, "L", self.meters[2], w);
        meter(ui, "R", self.meters[3], w);
    }

    fn settings_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if self.devices_host != self.draft.host {
            self.refresh_devices();
        }
        let mut open = true;
        egui::Window::new("Réglages audio").collapsible(false).resizable(false).open(&mut open).show(ctx, |ui| {
            egui::Grid::new("audio_grid").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                ui.label("Pilote");
                egui::ComboBox::from_id_salt("host").selected_text(self.draft.host.clone()).width(260.0).show_ui(ui, |ui| {
                    for h in &self.hosts {
                        ui.selectable_value(&mut self.draft.host, h.clone(), h);
                    }
                });
                ui.end_row();

                let (ins, outs) = self.devices.clone();
                let asio = self.draft.host.eq_ignore_ascii_case("asio");
                ui.label("Entrée");
                if asio {
                    // Un seul pilote ASIO à la fois : l'entrée vient forcément du même pilote.
                    let mut use_in = self.draft.input.is_some();
                    if ui.checkbox(&mut use_in, "Utiliser les entrées du pilote ASIO choisi en sortie").changed() || use_in {
                        self.draft.input = if use_in { self.draft.output.clone() } else { None };
                    }
                } else {
                    egui::ComboBox::from_id_salt("in")
                        .selected_text(self.draft.input.clone().unwrap_or_else(|| "Aucune".into()))
                        .width(260.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.draft.input, None, "Aucune");
                            for d in &ins {
                                ui.selectable_value(&mut self.draft.input, Some(d.name.clone()), format!("{} ({} can.)", d.name, d.channels));
                            }
                        });
                }
                ui.end_row();

                let in_list = if asio { &outs } else { &ins };
                let in_ch = in_list
                    .iter()
                    .find(|d| Some(&d.name) == self.draft.input.as_ref())
                    .map(|d| d.channels as usize)
                    .unwrap_or(2)
                    .max(1);
                ui.label("Canaux d'entrée");
                ui.horizontal(|ui| {
                    chan_combo(ui, "inl", "G", &mut self.draft.in_l, in_ch);
                    chan_combo(ui, "inr", "D", &mut self.draft.in_r, in_ch);
                    if ui.small_button("Mono").on_hover_text("Même canal à gauche et à droite (micro)").clicked() {
                        self.draft.in_r = self.draft.in_l;
                    }
                });
                ui.end_row();

                ui.label(if asio { "Pilote ASIO" } else { "Sortie" });
                egui::ComboBox::from_id_salt("out")
                    .selected_text(self.draft.output.clone().unwrap_or_else(|| if asio { "Choisir…".into() } else { "Par défaut".into() }))
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.draft.output, None, "Par défaut");
                        for d in &outs {
                            ui.selectable_value(&mut self.draft.output, Some(d.name.clone()), format!("{} ({} can.)", d.name, d.channels));
                        }
                    });
                ui.end_row();

                let out_ch = outs
                    .iter()
                    .find(|d| Some(&d.name) == self.draft.output.as_ref())
                    .map(|d| d.channels as usize)
                    .unwrap_or(2)
                    .max(1);
                ui.label("Canaux de sortie");
                ui.horizontal(|ui| {
                    chan_combo(ui, "outl", "G", &mut self.draft.out_l, out_ch);
                    chan_combo(ui, "outr", "D", &mut self.draft.out_r, out_ch);
                });
                ui.end_row();

                ui.label("Fréquence");
                egui::ComboBox::from_id_salt("sr").selected_text(format!("{} Hz", self.draft.sample_rate)).show_ui(ui, |ui| {
                    for sr in [44_100, 48_000, 88_200, 96_000] {
                        ui.selectable_value(&mut self.draft.sample_rate, sr, format!("{sr} Hz"));
                    }
                });
                ui.end_row();

                ui.label("Tampon");
                let label = |b: u32, sr: u32| {
                    if b == 0 {
                        "Auto (pilote)".to_string()
                    } else {
                        format!("{b} échantillons ({:.1} ms)", b as f32 * 1000.0 / sr as f32)
                    }
                };
                egui::ComboBox::from_id_salt("buf")
                    .selected_text(label(self.draft.buffer, self.draft.sample_rate))
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        for b in [0, 32, 64, 128, 256, 512, 1024, 2048] {
                            ui.selectable_value(&mut self.draft.buffer, b, label(b, self.draft.sample_rate));
                        }
                    });
                ui.end_row();

                ui.label("");
                ui.checkbox(&mut self.draft.autostart, "Démarrer l'audio automatiquement (et relancer après une coupure)");
                ui.end_row();
            });
            if self.draft.host.eq_ignore_ascii_case("asio") {
                ui.label(
                    RichText::new("ASIO : latence minimale. La fréquence et la taille de tampon proposées par le pilote sont prioritaires ; règle-les aussi dans le panneau de ta carte son si besoin.")
                        .small()
                        .color(MUTED),
                );
            } else if cfg!(windows) && !self.hosts.iter().any(|h| h.eq_ignore_ascii_case("asio")) {
                ui.label(RichText::new("Pilote ASIO non inclus dans cet exécutable.").small().color(MUTED));
            }
            let nch = self.rack.engine.meters.in_channels.load(Ordering::Relaxed) as usize;
            if self.rack.engine.is_running() && nch > 0 {
                ui.separator();
                let a = &self.rack.session.audio;
                channel_meters(ui, &self.diag, nch, (a.in_l, a.in_r));
            }
            ui.separator();
            ui.label(RichText::new("Dossiers VST3 supplémentaires").strong());
            let mut remove = None;
            for (k, p) in self.rack.session.extra_vst3_paths.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(p.display().to_string());
                    if icon_button(ui, Icon::Close, true).clicked() {
                        remove = Some(k);
                    }
                });
            }
            if let Some(k) = remove {
                self.rack.session.extra_vst3_paths.remove(k);
                self.rack.mark_dirty();
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.new_path).hint_text(r"D:\Plugins\VST3").desired_width(260.0));
                if ui.button("Ajouter").clicked() && !self.new_path.trim().is_empty() {
                    self.rack.session.extra_vst3_paths.push(self.new_path.trim().into());
                    self.new_path.clear();
                    self.rack.mark_dirty();
                    actions.push(Action::Rescan(false));
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Appliquer et démarrer").strong()).clicked() {
                    actions.push(Action::ApplySettings(self.draft.clone()));
                }
                if ui.button("Actualiser les périphériques").clicked() {
                    self.refresh_devices();
                }
            });
        });
        if !open {
            self.show_settings = false;
        }
    }
}

impl App {
    fn diag_window(&mut self, ctx: &egui::Context) {
        let report = self.diag.report(&self.rack);
        let mut open = true;
        egui::Window::new("Diagnostic").open(&mut open).default_width(640.0).show(ctx, |ui| {
            ui.label("Ce texte décrit le trajet du signal. Copie-le et colle-le dans la conversation d'assistance.");
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Copier le diagnostic").strong()).clicked() {
                    ui.ctx().copy_text(report.clone());
                    self.rack.info("Diagnostic copié : colle-le avec Ctrl+V");
                }
                if ui
                    .button("Enregistrer sur le Bureau")
                    .on_hover_text("Crée RackLive-diagnostic.txt, à glisser dans la conversation")
                    .clicked()
                {
                    let dir = dirs::desktop_dir().unwrap_or_else(session::config_dir);
                    let path = dir.join("RackLive-diagnostic.txt");
                    match std::fs::write(&path, &report) {
                        Ok(()) => {
                            self.rack.info(format!("Diagnostic enregistré : {}", path.display()));
                            // Ouvre l'explorateur sur le fichier, prêt à être glissé.
                            #[cfg(windows)]
                            let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
                        }
                        Err(e) => self.rack.info(format!("Enregistrement impossible : {e}")),
                    }
                }
            });
            egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&report).monospace().size(12.0)).wrap());
            });
        });
        if !open {
            self.show_diag = false;
        }
    }
}

/// Vu-mètres de tous les canaux d'entrée de la carte (pour trouver le micro).
fn channel_meters(ui: &mut egui::Ui, diag: &crate::diag::Diag, nch: usize, chosen: (usize, usize)) {
    ui.label(RichText::new("Signal reçu par canal (parle ou joue pour repérer le tien)").strong());
    egui::Grid::new("ch_meters").num_columns(2).spacing([8.0, 2.0]).show(ui, |ui| {
        for c in 0..nch.min(crate::engine::MAX_IN_CH) {
            let sel = c == chosen.0 || c == chosen.1;
            ui.label(RichText::new(format!("{:>2}", c + 1)).monospace().color(if sel { ACCENT } else { MUTED }));
            let (rect, _) = ui.allocate_exact_size(egui::vec2(220.0, 8.0), egui::Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect, 2.0, Color32::from_gray(35));
            let v = diag.ch_hold[c];
            let frac = if v <= 1e-6 { 0.0 } else { ((20.0 * v.log10() + 60.0) / 60.0).clamp(0.0, 1.0) };
            let mut r = rect;
            r.set_width(rect.width() * frac);
            p.rect_filled(r, 2.0, if sel { ACCENT } else { OK_GREEN });
            ui.end_row();
        }
    });
}

fn chan_combo(ui: &mut egui::Ui, id: &str, label: &str, value: &mut usize, count: usize) {
    if *value >= count {
        *value = count - 1;
    }
    egui::ComboBox::from_id_salt(id).selected_text(format!("{label} : {}", *value + 1)).width(80.0).show_ui(ui, |ui| {
        for c in 0..count {
            ui.selectable_value(value, c, format!("{}", c + 1));
        }
    });
}
