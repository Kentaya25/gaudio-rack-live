//! Interface graphique (egui). Toute la logique est dans `rack.rs` : ici on
//! dessine, on collecte les actions de l'utilisateur, puis on les applique.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use anyhow::{anyhow, Result};
use eframe::egui::{self, Color32, RichText};

use crate::engine::{self, AudioSettings, DeviceInfo};
use crate::control::{self, Incoming, Target};
use crate::midi::{self, MidiIn};
use crate::rack::Rack;
use crate::session::{self, Scope, Session};
use crate::vst::module::ClassEntry;
use crate::vst::scan::{self, PluginCache, ScanEvent};

#[path = "ui/screens.rs"]
mod screens;
#[path = "ui/stage.rs"]
mod stage;
#[path = "ui/live.rs"]
mod live;

use crate::ui::theme;
use crate::ui::widgets::{self, Icon, MeterState};

const ACCENT: Color32 = theme::LAMP;
const OK_GREEN: Color32 = theme::LED_GREEN;
const MUTED: Color32 = theme::INK_DIM;

pub fn run() -> Result<()> {
    // Beaucoup de plugins Windows utilisent COM sur le thread de l'interface.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Com::CoInitializeEx(std::ptr::null(), 2 /* COINIT_APARTMENTTHREADED */);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Gaudio Rack Live")
            .with_inner_size([1180.0, 720.0])
            .with_min_inner_size([860.0, 520.0])
            .with_icon(egui::IconData { rgba: include_bytes!("../assets/gaudio-64.rgba").to_vec(), width: 64, height: 64 }),
        ..Default::default()
    };
    eframe::run_native("Gaudio Rack Live", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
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
    /// Commande de jeu : GO, précédente, coupure, bypass.
    Run(Target),
    SetScope(usize, u64, Scope),
    SetSafe(u64, bool),
    Learn(Target),
    EditScene(usize),
    StartAudio,
    StopAudio,
    ApplySettings(AudioSettings),
    Rescan(bool),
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
    midi_tx: Sender<[u8; 3]>,
    midi_rx: Receiver<[u8; 3]>,
    /// Commande en attente d'apprentissage : le prochain message MIDI lui est associé.
    learning: Option<Target>,
    show_midi: bool,
    /// Scène ouverte dans la fenêtre de modification (portée, note).
    editing_scene: Option<usize>,
    /// Mode scène verrouillé : impossible d'en sortir ou de fermer par erreur.
    stage_locked: bool,
    unlock_since: Option<std::time::Instant>,
    diag_tab: usize,
    meter_states: [MeterState; 4],
    owner: Option<isize>,
    renaming: Option<(usize, String)>,
    confirm_remove: Option<usize>,
    new_path: String,
    ctx: egui::Context,
    pending_autostart: bool,
    diag: crate::diag::Diag,
    show_diag: bool,
    banner_details: bool,
    /// Mode scène : plein écran, commandes de jeu seulement.
    stage: bool,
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
        theme::install(&cc.egui_ctx);
        let first_launch = !session::session_path().exists();
        let sess: Session = session::read_json(&session::session_path()).unwrap_or_default();
        let mut rack = Rack::new(sess);
        let abrupt = crate::journal::previous_run_ended_abruptly();
        rack.info(format!("Démarrage de Gaudio Rack Live {}", env!("CARGO_PKG_VERSION")));
        if abrupt {
            rack.info("La séance précédente s'est arrêtée sans fermeture normale (plantage, fin de tâche ou coupure de courant)");
        }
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
            learning: None,
            show_midi: false,
            editing_scene: None,
            stage_locked: false,
            unlock_since: None,
            diag_tab: 0,
            meter_states: Default::default(),
            owner: window_handle(cc),
            renaming: None,
            confirm_remove: None,
            new_path: String::new(),
            ctx: cc.egui_ctx.clone(),
            pending_autostart: false,
            diag: Default::default(),
            show_diag: false,
            banner_details: false,
            stage: false,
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
                Action::SnapDelete(i) => {
                    self.rack.snapshot_delete(i);
                    self.editing_scene = None;
                }
                Action::SnapMove(a, b) => {
                    self.rack.snapshot_move(a, b);
                    self.editing_scene = None;
                }
                Action::Run(t) => self.rack.run(t),
                Action::SetScope(s, uid, scope) => self.rack.snapshot_set_scope(s, uid, scope),
                Action::SetSafe(uid, safe) => self.rack.set_recall_safe(uid, safe),
                Action::Learn(t) => self.start_learning(t),
                Action::EditScene(i) => self.editing_scene = Some(i),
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
                if n == 0 {
                    self.rack.info("Aucun plugin VST3 trouvé : la liste de gauche montre les dossiers parcourus");
                } else {
                self.rack.info(format!(
                    "{}{n} plugin{} disponible{}{}",
                    if cancelled { "Analyse arrêtée · " } else { "" },
                    if n > 1 { "s" } else { "" },
                    if n > 1 { "s" } else { "" },
                    if fails > 0 { format!(", {fails} fichier(s) ignoré(s)") } else { String::new() }
                ));
                }
            }
        }
        while let Ok(msg) = self.midi_rx.try_recv() {
            match control::decode(&msg) {
                Incoming::Program(pc) => {
                    if self.rack.session.midi_program_change && (pc as usize) < self.rack.session.snapshots.len() {
                        self.rack.snapshot_recall(pc as usize);
                    }
                }
                Incoming::Press(trigger) => {
                    if let Some(target) = self.learning.take() {
                        control::learn(&mut self.rack.session.midi_bindings, trigger, target);
                        let what = self.target_label(target);
                        self.rack.info(format!("MIDI appris : {} → {what}", trigger.label()));
                        self.rack.mark_dirty();
                    } else if let Some(target) = control::find(&self.rack.session.midi_bindings, trigger) {
                        self.rack.run(target);
                    }
                }
                Incoming::Other => {}
            }
        }
    }

    /// Nom lisible d'une commande (fenêtre MIDI, journal).
    fn target_label(&self, t: Target) -> String {
        match t {
            Target::Next => "Scène suivante (GO)".into(),
            Target::Previous => "Scène précédente".into(),
            Target::Mute => "Couper la sortie".into(),
            Target::Scene(k) => match self.rack.session.snapshots.get(k) {
                Some(s) => format!("Scène {} « {} »", k + 1, s.name),
                None => format!("Scène {}", k + 1),
            },
            Target::Bypass(uid) => match self.rack.plugins.iter().find(|p| p.uid == uid) {
                Some(p) => format!("Bypass de {}", p.entry.name),
                None => "Bypass d'un plugin retiré".into(),
            },
        }
    }

    /// Lance l'apprentissage MIDI d'une commande.
    fn start_learning(&mut self, t: Target) {
        if self.midi.is_none() {
            self.rack.info("Choisis d'abord ton contrôleur MIDI dans Réglages audio");
            self.show_settings = true;
            self.draft = self.rack.session.audio.clone();
            return;
        }
        let what = self.target_label(t);
        self.learning = Some(t);
        self.show_midi = true;
        self.rack.status(format!("Appuie sur la pédale ou la touche MIDI pour « {what} »"));
    }

    /// Raccourcis clavier de jeu (hors saisie de texte). Les touches sont consommées
    /// pour qu'un bouton qui a le focus ne les reçoive pas en plus.
    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        use egui::{Key, Modifiers};
        let n = self.rack.session.snapshots.len();
        ctx.input_mut(|i| {
            let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
            for (k, key) in digits.iter().enumerate() {
                if i.consume_key(Modifiers::NONE, *key) && k < n {
                    actions.push(Action::SnapRecall(k));
                }
            }
            // GO : Espace, Page suivante ou flèche droite (les télécommandes de présentation
            // envoient Page suivante / Page précédente : une pédale à petit prix).
            for key in [Key::Space, Key::PageDown, Key::ArrowRight] {
                if i.consume_key(Modifiers::NONE, key) {
                    actions.push(Action::Run(Target::Next));
                }
            }
            for key in [Key::PageUp, Key::ArrowLeft] {
                if i.consume_key(Modifiers::NONE, key) {
                    actions.push(Action::Run(Target::Previous));
                }
            }
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Rechargement progressif : la fenêtre reste réactive pendant le chargement.
        if self.rack.is_restoring() {
            let left = self.rack.restore_step();
            let total = self.rack.restore_total;
            self.rack.status(format!("Chargement de la session : {}/{total}", total - left));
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

        self.feed_meters();
        self.diag.update(&self.rack);

        let mut actions: Vec<Action> = Vec::new();

        // Raccourcis : 1 à 9 rappellent les scènes, Espace = GO.
        self.shortcuts(&ctx, &mut actions);

        // F11 : bascule mode scène / réglages ; Échap quitte le mode scène (ou annule l'apprentissage MIDI).
        let (f11, esc) = ctx.input(|i| (i.key_pressed(egui::Key::F11), i.key_pressed(egui::Key::Escape)));
        if esc && self.learning.is_some() {
            self.learning = None;
            self.rack.status("Apprentissage MIDI annulé");
        } else if (f11 || (esc && self.stage)) && !(self.stage && self.stage_locked) {
            self.set_stage(&ctx, !self.stage);
        } else if (f11 || esc) && self.stage {
            self.rack.status("Mode scène verrouillé : maintiens le bouton « Déverrouiller » pour en sortir");
        }
        // Verrouillé : la fenêtre ne se ferme pas par erreur (Alt+F4, croix).
        if self.stage && self.stage_locked && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.rack.info("Fermeture refusée : le mode scène est verrouillé");
        }

        if self.stage {
            self.stage_ui(ui, &mut actions);
            self.apply(actions);
            return;
        }
        self.top_bar(ui, &mut actions);
        self.status_bar(ui);
        self.scene_bar(ui, &mut actions);
        self.browser(ui, &mut actions);
        self.master(ui);
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.rack_bay(ui, &mut actions));
        if self.show_settings {
            self.settings_window(&ctx, &mut actions);
        }
        if self.show_diag {
            self.diag_window(&ctx);
        }
        if self.show_midi {
            self.midi_window(&ctx);
        }
        if self.editing_scene.is_some() {
            self.scene_window(&ctx, &mut actions);
        }
        self.apply(actions);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.rack.shutdown();
        self.rack.plugins.clear();
    }
}

impl App {
    fn settings_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if self.devices_host != self.draft.host {
            self.refresh_devices();
        }
        let mut open = true;
        egui::Window::new("Réglages audio").collapsible(false).resizable(false).open(&mut open).show(ctx, |ui| {
            egui::Grid::new("audio_grid").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                ui.label("Pilote");
                let before = self.draft.host.clone();
                egui::ComboBox::from_id_salt("host").selected_text(self.draft.host.clone()).width(260.0).show_ui(ui, |ui| {
                    for h in &self.hosts {
                        ui.selectable_value(&mut self.draft.host, h.clone(), h);
                    }
                });
                if self.draft.host != before {
                    // Les périphériques d'un pilote n'existent pas dans un autre :
                    // on repart des périphériques par défaut du nouveau pilote.
                    self.draft.output = None;
                    self.draft.input = Some(String::new());
                    self.draft.in_l = 0;
                    self.draft.in_r = 0;
                    self.draft.out_l = 0;
                    self.draft.out_r = 1;
                }
                ui.end_row();

                let (ins, outs) = self.devices.clone();
                let asio = self.draft.host.eq_ignore_ascii_case("asio");
                ui.label("Entrée");
                if asio {
                    // Un seul pilote ASIO à la fois : l'entrée vient forcément du même pilote.
                    let mut use_in = self.draft.input.is_some();
                    if ui.checkbox(&mut use_in, "Utiliser les entrées du pilote ASIO choisi en sortie").changed() {
                        self.draft.input = if use_in { Some(String::new()) } else { None };
                    }
                } else {
                    let shown = match self.draft.input.as_deref() {
                        None => "Aucune".to_string(),
                        Some("") => "Par défaut".to_string(),
                        Some(n) => n.to_string(),
                    };
                    egui::ComboBox::from_id_salt("in")
                        .selected_text(shown)
                        .width(260.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.draft.input, None, "Aucune");
                            ui.selectable_value(&mut self.draft.input, Some(String::new()), "Par défaut");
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
                let sr_label = |sr: u32| if sr == 0 { "Auto (celle du périphérique)".to_string() } else { format!("{sr} Hz") };
                egui::ComboBox::from_id_salt("sr").selected_text(sr_label(self.draft.sample_rate)).width(260.0).show_ui(ui, |ui| {
                    for sr in [0, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 32_000] {
                        ui.selectable_value(&mut self.draft.sample_rate, sr, sr_label(sr));
                    }
                });
                ui.end_row();

                ui.label("Tampon");
                let label = |b: u32, sr: u32| {
                    if b == 0 {
                        "Auto (pilote)".to_string()
                    } else {
                        format!("{b} échantillons ({:.1} ms)", b as f32 * 1000.0 / if sr == 0 { 48_000 } else { sr } as f32).replace('.', ",")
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
            ui.label(RichText::new("Contrôleur MIDI").strong());
            ui.horizontal(|ui| {
                let cur = self.midi.as_ref().map(|m| m.port_name.clone());
                let mut chosen: Option<Option<String>> = None;
                egui::ComboBox::from_id_salt("midi")
                    .selected_text(cur.clone().unwrap_or_else(|| "Aucun".into()))
                    .width(240.0)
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
                if ui.button("Actualiser").clicked() {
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
                .checkbox(&mut self.rack.session.midi_program_change, "Un Program Change n rappelle la scène n+1")
                .changed()
            {
                self.rack.mark_dirty();
            }
            if ui.button("Commandes MIDI (pédalier, GO, bypass)…").clicked() {
                self.show_midi = true;
            }
            ui.separator();
            ui.label(RichText::new("Dossiers VST3 supplémentaires").strong());
            let mut remove = None;
            for (k, p) in self.rack.session.extra_vst3_paths.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(p.display().to_string());
                    if widgets::icon_button(ui, Icon::Close, true).clicked() {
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
                if widgets::hw_button(ui, "Appliquer et démarrer", Some(theme::LED_GREEN)).clicked() {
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
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.diag_tab, 0, "Trajet du signal");
                ui.selectable_value(&mut self.diag_tab, 1, "Journal");
            });
            ui.separator();
            if self.diag_tab == 1 {
                ui.label("Ce qui s'est passé depuis le lancement : scènes, coupures, pannes. Tout est aussi gardé dans journal.txt.");
                ui.horizontal(|ui| {
                    if ui.button("Montrer le fichier").clicked() {
                        #[cfg(windows)]
                        let _ = std::process::Command::new("explorer")
                            .arg(format!("/select,{}", session::config_dir().join("journal.txt").display()))
                            .spawn();
                    }
                    if ui.button("Copier").clicked() {
                        let text: String = self.rack.journal.iter().map(|(t, m)| format!("{t}  {m}\n")).collect();
                        ui.ctx().copy_text(text);
                    }
                });
                egui::ScrollArea::vertical().max_height(380.0).stick_to_bottom(true).show(ui, |ui| {
                    for (t, m) in &self.rack.journal {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(t).monospace().color(MUTED));
                            ui.label(m);
                        });
                    }
                });
                return;
            }
            ui.label("Ce texte décrit le trajet du signal. Copie-le et colle-le dans la conversation d'assistance.");
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Copier le diagnostic").strong()).clicked() {
                    ui.ctx().copy_text(report.clone());
                    self.rack.info("Diagnostic copié : colle-le avec Ctrl+V");
                }
                if ui
                    .button("Enregistrer sur le Bureau")
                    .on_hover_text("Crée Gaudio-Rack-Live-diagnostic.txt, à glisser dans la conversation")
                    .clicked()
                {
                    let dir = dirs::desktop_dir().unwrap_or_else(session::config_dir);
                    let path = dir.join("Gaudio-Rack-Live-diagnostic.txt");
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
