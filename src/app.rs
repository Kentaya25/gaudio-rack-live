//! Interface graphique (egui). Toute la logique est dans `rack.rs` : ici on
//! dessine, on collecte les actions de l'utilisateur, puis on les applique.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use anyhow::{anyhow, Result};
use eframe::egui::{self, Color32, RichText};

use crate::engine::{self, AudioSettings, DeviceInfo};
use crate::control::{self, Target};
use crate::midi::{self, MidiIn};
use std::collections::HashMap;
use std::time::Instant;
use crate::rack::Rack;
use crate::session::{self, OutPair, Scope};
use crate::vst::module::ClassEntry;
use crate::vst::scan::{self, PluginCache, ScanEvent};

#[path = "ui/screens.rs"]
mod screens;
#[path = "ui/stage.rs"]
mod stage;
#[path = "ui/modifier.rs"]
mod modifier;
#[path = "ui/racks.rs"]
mod racks;
#[path = "ui/micros.rs"]
mod micros;
#[path = "ui/regie.rs"]
mod regie;
#[path = "ui/routage.rs"]
mod routage;
#[path = "ui/assign.rs"]
mod assign;
#[path = "ui/apprendre.rs"]
mod apprendre;
#[path = "ui/ua.rs"]
mod ua;
#[path = "ui/console.rs"]
mod console;
#[path = "ui/baie.rs"]
mod baie;
#[path = "ui/scenes.rs"]
mod scenes;
#[path = "ui/reglages.rs"]
mod reglages;
#[path = "ui/projets.rs"]
mod projets;

use crate::ui::theme;
use crate::ui::widgets::{self, Hint, MeterState};

const MUTED: Color32 = theme::INK_DIM;

/// Délai d'un double-clic (celui d'egui).
const DOUBLE_CLICK: f64 = 0.3;

pub fn run() -> Result<()> {
    // Beaucoup de plugins Windows utilisent COM sur le thread de l'interface.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Com::CoInitializeEx(std::ptr::null(), 2 /* COINIT_APARTMENTTHREADED */);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Gaudio Rack Live")
            // Ouverte en grand ; jamais plus petite que ce qu'il faut pour lire la Console.
            .with_inner_size([1440.0, 900.0])
            .with_maximized(true)
            .with_min_inner_size([1200.0, 640.0])
            .with_icon(egui::IconData { rgba: include_bytes!("../assets/gaudio-64.rgba").to_vec(), width: 64, height: 64 }),
        ..Default::default()
    };
    eframe::run_native("Gaudio Rack Live", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
        .map_err(|e| anyhow!("{e}"))
}

enum Action {
    /// Monter un plugin dans le rack affiché, à cette place de la chaîne (trop loin : au bout).
    Add(ClassEntry, usize),
    /// Retirer un plugin introuvable (rack, identifiant).
    RemoveMissing(usize, u64),
    /// Déplacer un plugin, chargé ou introuvable, à cette place de la chaîne affichée.
    MoveTo(usize, u64, usize),
    /// Actions sur un plugin de n'importe quel rack (rack, position).
    Remove(usize, usize),
    Move(usize, usize, usize),
    ResetFault(usize, usize),
    Bypass(usize, usize, bool),
    /// Ouvrir l'interface d'un plugin (ou la ramener devant), la fermer.
    Editor(usize, usize),
    CloseEditor(usize, usize),
    // Racks
    AddRack,
    /// Nombre de racks de base du projet (Réglages).
    SetBaseRacks(usize),
    DuplicateRack(usize),
    RemoveRack(usize),
    MoveRack(usize, usize),
    SelectRack(usize),
    RackOn(usize, bool),
    RackMute(usize, bool),
    RackSolo(usize, bool),
    SetRoute(usize, (usize, usize), Vec<OutPair>),
    SetAlign(bool),
    /// Installer, réparer ou retirer un Micro Windows (Windows demande l'accord de l'utilisateur).
    Micro(gaudio_micro::installation::Demande),
    SnapNew,
    SnapRecall(usize),
    SnapUpdate(usize),
    SnapDelete(usize),
    SnapMove(usize, usize),
    /// Commande de jeu : GO, précédente, coupure, bypass.
    Run(Target),
    SetScope(usize, u64, Scope),
    /// Le même choix pour tous les plugins d'un rack (scène, identifiant du rack).
    SetRackScope(usize, u64, Scope),
    SetSafe(u64, bool),
    Learn(Target),
    EditScene(usize),
    StartAudio,
    StopAudio,
    ApplySettings(AudioSettings),
    Rescan(bool),
    Projet(projets::Geste),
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
    /// Entrées MIDI branchées (relues toutes les deux secondes), appareils ouverts,
    /// appareils qui ont refusé de s'ouvrir, dernière relecture.
    midi_ports: Vec<String>,
    midi_conns: Vec<MidiIn>,
    midi_failed: Vec<String>,
    midi_poll: Option<Instant>,
    midi_tx: Sender<midi::Msg>,
    midi_rx: Receiver<midi::Msg>,
    /// Dernier message de chaque appareil (témoins), journal « Ce qui arrive en ce moment ».
    midi_seen: HashMap<u64, Instant>,
    midi_log: apprendre::Log,
    /// Appareil choisi dans la page MIDI (`None` : le clavier de l'ordi).
    midi_sel: Option<String>,
    /// Commande en attente d'apprentissage : le prochain message MIDI lui est associé.
    learning: Option<Target>,
    /// Mode MIDI « Apprendre partout » (l'appli passe en ambre), dernière commande apprise.
    learn_all: bool,
    learn_done: Option<(String, Instant)>,
    /// Page MIDI : assignation en cours de modification, apprentissage de son déclencheur.
    midi_draft: Option<assign::Draft>,
    midi_learn_draft: bool,
    /// Scène ouverte dans « Modifier la scène » (page Scènes).
    editing_scene: Option<usize>,
    /// Mode scène verrouillé : impossible d'en sortir ou de fermer par erreur.
    stage_locked: bool,
    /// Scène en cours et depuis quand (page Show).
    scene_since: Option<(Option<usize>, std::time::Instant)>,
    /// Routage : câble en cours de tirage, câble choisi, entrées et sorties montrées en plus.
    route_drag: Option<routage::Port>,
    route_sel: Option<routage::Cable>,
    route_extra_in: Vec<(usize, usize)>,
    route_extra_out: Vec<session::OutPair>,
    route_all: bool,
    /// Défilement de côté de la grille : ses titres suivent.
    route_dx: f32,
    /// Partie de la page Réglages à l'écran (CARTE SON, AFFICHAGE, PLUGINS, DIAGNOSTIC).
    settings_part: usize,
    unlock_since: Option<std::time::Instant>,
    diag_tab: usize,
    /// Aide de l'élément survolé, affichée sur la ligne du bas.
    hint: Option<String>,
    meter_states: [MeterState; 4],
    owner: Option<isize>,
    renaming: Option<(usize, String)>,
    /// Plugin à retirer, en attente de confirmation : (identifiant du rack, identifiant du plugin).
    confirm_remove: Option<(u64, u64)>,
    new_path: String,
    ctx: egui::Context,
    pending_autostart: bool,
    diag: crate::diag::Diag,
    show_diag: bool,
    banner_details: bool,
    /// Mode scène : plein écran, commandes de jeu seulement.
    stage: bool,
    /// Jouer : la dernière scène en cours amenée en vue dans le conducteur.
    stage_seen: Option<Option<usize>>,
    /// Page affichée en mode réglages.
    view: View,
    /// Vu-mètres de chaque rack (entrée G/D, sortie G/D), par identifiant de rack.
    rack_meters: std::collections::HashMap<u64, [MeterState; 4]>,
    renaming_rack: Option<(usize, String)>,
    confirm_remove_rack: Option<usize>,
    /// Faire défiler la barre des onglets jusqu'au rack choisi.
    scroll_to_tab: bool,
    /// Console : décalage des tranches de racks (image précédente), et décalage voulu (banque, barre).
    ua_x_off: f32,
    /// Console : largeur d'une tranche, racks visibles et hauteur des tranches (image précédente), et la dernière partie
    /// ouverte à la main (trim, chaîne, départs), repliée en dernier quand la place manque.
    ua_strip_w: f32,
    ua_seen: usize,
    ua_strips_h: f32,
    ua_open: Option<usize>,
    ua_scroll_to: Option<f32>,
    /// Clic sur un plugin de la Console (rack, plugin, heure) : il contourne le plugin seulement
    /// si aucun second clic (double-clic : interface) ne suit.
    pub(crate) slot_click: Option<(u64, u64, f64)>,
    /// Scène dont la suppression, ou le remplacement par les réglages actuels, attend confirmation.
    confirm_scene_delete: Option<usize>,
    confirm_scene_update: Option<usize>,
    /// Page Scènes : la dernière scène en cours amenée en vue dans le conducteur.
    cues_seen: Option<Option<usize>>,
    micro: micros::EtatPage,
    /// Unité choisie dans la page Racks (identifiant du plugin).
    unit_sel: Option<u64>,
    /// Page Rack : amener le plugin choisi à l'écran (il vient d'être monté ou déplacé).
    scroll_to_unit: bool,
    /// Page Rack : sa largeur (image précédente), pour savoir quelles colonnes tiennent.
    baie_w: f32,
    /// Bibliothèque classée par marque (sinon par type).
    lib_by_vendor: bool,
    /// Console : vu-mètres de chaque sortie (après son volume) et du maître.
    out_meters: std::collections::HashMap<(usize, usize), [MeterState; 2]>,
    master_meters: [MeterState; 2],
    /// Réglages : un vu-mètre par canal d'entrée et de sortie de la carte.
    card_in: Vec<MeterState>,
    card_out: Vec<MeterState>,
    /// Page Rack : sortie de chaque plugin, par identifiant.
    plug_meters: std::collections::HashMap<u64, MeterState>,
    /// Canaux (entrée, sortie) de la carte la dernière fois que l'audio a tourné.
    card_channels: (usize, usize),
    /// Début du concert : premier rappel de scène de cette séance.
    show_start: Option<std::time::Instant>,
    show_seen: Option<Option<usize>>,
    projets: projets::EtatProjets,
}

/// Pages du mode réglages.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    /// Le rack choisi : sa chaîne, ses niveaux.
    Rack,
    /// Page Console : tous les racks en tranches (entrée, chaîne, départs, volume).
    Overview,
    /// Entrées et sorties de chaque rack.
    Routing,
    /// Conducteur des scènes, GO et accès direct aux racks (aussi en plein écran, F11).
    Show,
    /// Assignations MIDI : qui déclenche quoi.
    Midi,
    /// Projet ouvert, et les autres (`ui/projets.rs`).
    Projects,
    /// Carte son, affichage, plugins, diagnostic.
    Settings,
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
        let saved = session::load_session();
        let first_launch = saved.is_none();
        let mut sess = saved.unwrap_or_default();
        sess.migrate_midi();
        let cache: PluginCache = session::read_json(&session::plugin_cache_path()).unwrap_or_default();
        let classes = cache.all_classes();
        let (sess, notes) = crate::projet::au_lancement(sess, &classes, crate::gardien::resumed().is_some());
        let mut rack = Rack::new(sess);
        let abrupt = crate::journal::previous_run_ended_abruptly();
        rack.info(format!("Démarrage de Gaudio Rack Live {}", env!("CARGO_PKG_VERSION")));
        if let Some(r) = crate::gardien::resumed() {
            rack.info(format!("Rack Live s'est arrêté brutalement ({}) et s'est relancé tout seul", r.cause()));
        } else if abrupt {
            match crate::gardien::previous().filter(|r| r.crash.is_some()) {
                Some(r) => rack.info(format!("La séance précédente s'est arrêtée brutalement ({})", r.cause())),
                None => rack.info("La séance précédente s'est arrêtée sans fermeture normale (fin de tâche ou coupure de courant)"),
            }
        }
        for n in notes {
            rack.info(n);
        }
        rack.begin_restore();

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
            midi_ports: Vec::new(),
            midi_conns: Vec::new(),
            midi_failed: Vec::new(),
            midi_poll: None,
            midi_tx,
            midi_rx,
            midi_seen: HashMap::new(),
            midi_log: Default::default(),
            midi_sel: None,
            learning: None,
            learn_all: false,
            learn_done: None,
            midi_draft: None,
            midi_learn_draft: false,
            editing_scene: None,
            stage_locked: false,
            scene_since: None,
            route_drag: None,
            route_sel: None,
            route_extra_in: Vec::new(),
            route_extra_out: Vec::new(),
            route_all: false,
            route_dx: 0.0,
            settings_part: 0,
            unlock_since: None,
            diag_tab: 0,
            hint: None,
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
            stage_seen: None,
            view: View::Overview,
            rack_meters: Default::default(),
            renaming_rack: None,
            confirm_remove_rack: None,
            scroll_to_tab: false,
            ua_x_off: 0.0,
            ua_strip_w: 142.0,
            ua_seen: 1,
            ua_strips_h: 800.0,
            ua_open: None,
            ua_scroll_to: None,
            slot_click: None,
            confirm_scene_delete: None,
            confirm_scene_update: None,
            cues_seen: None,
            micro: Default::default(),
            unit_sel: None,
            scroll_to_unit: false,
            baie_w: 1440.0,
            lib_by_vendor: false,
            out_meters: Default::default(),
            master_meters: Default::default(),
            card_in: Vec::new(),
            card_out: Vec::new(),
            plug_meters: Default::default(),
            card_channels: (0, 0),
            show_start: None,
            show_seen: None,
            projets: Default::default(),
        };
        app.start_scan(false);
        app.midi_sync(true);
        app.midi_sel = app.rack.session.midi_devices.first().map(|d| d.name.clone()).or_else(|| app.midi_ports.first().cloned());
        // L'audio démarre une fois la session rechargée (voir `ui`).
        // Relancé après un plantage : le son repart s'il tournait.
        let sounded = crate::gardien::resumed().is_some_and(|r| r.doing.audio);
        app.pending_autostart = sounded || (app.rack.session.audio.autostart && !first_launch);
        app.rack.audio_wanted = app.pending_autostart;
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

    fn refresh_devices(&mut self) {
        self.devices = engine::list_devices(&self.draft.host);
        self.devices_host = self.draft.host.clone();
    }

    fn apply(&mut self, actions: Vec<Action>) {
        for a in actions {
            match a {
                Action::Add(e, at) => match self.rack.add_plugin_at(&e, at) {
                    // Le plugin monté est choisi, et amené à l'écran.
                    Ok(uid) => {
                        self.unit_sel = Some(uid);
                        self.scroll_to_unit = true;
                    }
                    Err(err) => self.rack.info(format!("Impossible d'ajouter {} : {err:#}", e.name)),
                },
                Action::Remove(k, i) => {
                    self.rack.remove_plugin(k, i);
                    self.confirm_remove = None;
                }
                Action::RemoveMissing(k, uid) => {
                    self.rack.remove_missing(k, uid);
                    self.confirm_remove = None;
                }
                Action::Move(k, a, b) => self.rack.move_plugin(k, a, b),
                Action::MoveTo(k, uid, to) => {
                    self.rack.move_to(k, uid, to);
                    self.unit_sel = Some(uid);
                    self.scroll_to_unit = true;
                }
                Action::ResetFault(k, i) => self.rack.reset_fault(k, i),
                Action::Bypass(k, i, b) => self.rack.set_bypass(k, i, b),
                Action::Editor(k, i) => self.rack.open_editor(k, i, self.owner),
                Action::CloseEditor(k, i) => self.rack.close_editor(k, i),
                Action::SetBaseRacks(n) => {
                    self.rack.set_base_racks(n);
                    self.confirm_remove = None;
                    self.unit_sel = None;
                }
                Action::AddRack => match self.rack.add_rack() {
                    Ok(_) => {
                        self.view = View::Rack;
                        self.scroll_to_tab = true;
                    }
                    Err(e) => self.rack.info(format!("Impossible d'ajouter un rack : {e:#}")),
                },
                Action::DuplicateRack(k) => match self.rack.duplicate_rack(k) {
                    Ok(_) => {
                        self.view = View::Rack;
                        self.scroll_to_tab = true;
                    }
                    Err(e) => self.rack.info(format!("Copie impossible : {e:#}")),
                },
                Action::RemoveRack(k) => {
                    if let Err(e) = self.rack.remove_rack(k) {
                        self.rack.info(format!("Rack non retiré : {e:#}"));
                    }
                    self.confirm_remove_rack = None;
                }
                Action::MoveRack(a, b) => self.rack.move_rack(a, b),
                Action::SelectRack(k) => {
                    self.rack.set_current(k);
                    self.view = View::Rack;
                    self.scroll_to_tab = true;
                    self.confirm_remove = None;
                }
                Action::RackOn(k, b) => self.rack.set_rack_on(k, b),
                Action::RackMute(k, b) => self.rack.set_rack_mute(k, b),
                Action::RackSolo(k, b) => self.rack.set_rack_solo(k, b),
                Action::SetRoute(k, input, outs) => self.rack.set_rack_route(k, input, outs),
                Action::SetAlign(b) => self.rack.set_align(b),
                Action::Micro(d) => self.lancer_micro(d),
                Action::SnapNew => self.rack.snapshot_new(),
                Action::SnapRecall(i) => self.rack.snapshot_recall(i),
                Action::SnapUpdate(i) => self.rack.snapshot_update(i),
                Action::SnapDelete(i) => {
                    self.rack.snapshot_delete(i);
                    self.scenes_renumbered(|k| (k != i).then_some(if k > i { k - 1 } else { k }));
                }
                Action::SnapMove(a, b) => {
                    self.rack.snapshot_move(a, b);
                    self.scenes_renumbered(|k| Some(control::moved(k, a, b)));
                }
                Action::Run(t) => self.rack.run(t),
                Action::SetScope(s, uid, scope) => self.rack.snapshot_set_scope(s, uid, scope),
                Action::SetRackScope(s, rack, scope) => self.rack.snapshot_set_rack_scope(s, rack, scope),
                Action::SetSafe(uid, safe) => self.rack.set_recall_safe(uid, safe),
                Action::Learn(t) => self.start_learning(t),
                Action::EditScene(i) => {
                    self.close_scene_editor();
                    self.view = View::Show;
                    self.editing_scene = Some(i);
                }
                Action::StartAudio => {
                    if let Err(e) = self.rack.start_audio() {
                        self.rack.info(format!("Démarrage audio impossible : {e:#}"));
                        // Comme au lancement : le bandeau le dit, et l'essai suivant part tout seul.
                        self.rack.schedule_restart();
                    }
                }
                Action::StopAudio => self.rack.stop_by_user(),
                Action::ApplySettings(s) => match self.rack.set_audio_settings(s) {
                    Ok(()) => {
                        self.show_settings = false;
                        self.rack.save();
                    }
                    Err(e) => self.rack.info(format!("Réglages refusés : {e:#}")),
                },
                Action::Rescan(force) => self.start_scan(force),
                Action::Projet(g) => self.geste_projet(g),
            }
        }
    }

    fn poll_background(&mut self) {
        self.suivre_micro();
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
                self.rack.retrouver(&self.classes);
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
        self.midi_sync(false);
        self.midi_receive();
    }

    /// Nom lisible d'une commande (fenêtre MIDI, journal).
    fn target_label(&self, t: Target) -> String {
        match t {
            Target::Next => "Scène suivante (GO)".into(),
            Target::Previous => "Scène précédente".into(),
            Target::Mute => "Couper tout".into(),
            Target::Scene(k) => match self.rack.session.snapshots.get(k) {
                Some(s) => format!("Scène {} « {} »", k + 1, s.name),
                None => format!("Scène {}", k + 1),
            },
            Target::Bypass(uid) => match self.rack.locate(uid) {
                Some((k, i)) if self.rack.chains.len() > 1 => {
                    format!("Bypass de {} ({})", self.rack.chains[k].plugins[i].entry.name, self.rack.session.racks[k].name)
                }
                Some((k, i)) => format!("Bypass de {}", self.rack.chains[k].plugins[i].entry.name),
                None => "Bypass d'un plugin retiré".into(),
            },
            Target::RackOn(id) => match self.rack.rack_index(id) {
                Some(k) => format!("Allumer ou éteindre {}", self.rack.session.racks[k].name),
                None => "Rack retiré".into(),
            },
            Target::RackMute(id) => match self.rack.rack_index(id) {
                Some(k) => format!("Couper ou rétablir {}", self.rack.session.racks[k].name),
                None => "Rack retiré".into(),
            },
            Target::RackSolo(id) => match self.rack.rack_index(id) {
                Some(k) => format!("Solo de {}", self.rack.session.racks[k].name),
                None => "Rack retiré".into(),
            },
        }
    }

    /// Lance l'apprentissage MIDI d'une commande.
    fn start_learning(&mut self, t: Target) {
        if self.midi_conns.is_empty() && !self.rack.session.keys_on {
            self.rack.info("Allume d'abord un appareil dans la page MIDI");
            self.view = View::Midi;
            return;
        }
        let what = self.target_label(t);
        self.learning = Some(t);
        self.learn_done = None;
        self.rack.status(format!("Touche ta pédale, ton contrôleur ou une touche du clavier pour « {what} »"));
    }

    /// Raccourcis clavier de jeu (hors saisie de texte). Les touches sont consommées
    /// pour qu'un bouton qui a le focus ne les reçoive pas en plus.
    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        // Une confirmation ou un menu est ouvert, une scène se modifie : les touches de jeu
        // ne partent pas en douce derrière (Espace ne lance pas GO).
        let editing = self.editing_scene.is_some();
        if ctx.memory(|m| m.top_modal_layer()).is_some() || egui::Popup::is_any_open(ctx) || (editing && self.learning.is_none()) {
            return;
        }
        self.midi_keys(ctx);
        // Mode MIDI : les touches de jeu ne jouent pas, on est en train d'assigner.
        if self.learn_all || editing {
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
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Rechargement progressif : la fenêtre reste réactive pendant le chargement.
        if self.rack.is_restoring() {
            let left = self.rack.restore_step();
            let total = self.rack.restore_total;
            self.rack.status(format!("Chargement de la session : {}/{total}", total - left));
            ui.ctx().request_repaint();
        } else if self.pending_autostart {
            self.pending_autostart = false;
            self.rack.audio_wanted = false;
            if let Err(e) = self.rack.start_audio() {
                self.rack.info(format!("Démarrage audio impossible : {e:#}"));
                self.rack.schedule_restart();
            }
        }
        self.rack.tick();
        self.poll_background();
        let ctx = ui.ctx().clone();
        // Aide posée par l'élément survolé à l'image précédente.
        self.hint = widgets::take_hint(&ctx);
        ctx.request_repaint_after(Duration::from_millis(33));

        self.diag.update(&self.rack);
        self.feed_meters();
        self.feed_output_meters();
        self.track_show();

        let mut actions: Vec<Action> = Vec::new();
        self.suivre_projets(frame, &mut actions);

        // Simple clic sur un plugin de la Console, sans second clic : contourner / rallumer.
        if let Some((rid, uid, t0)) = self.slot_click {
            if ctx.input(|i| i.time) - t0 > DOUBLE_CLICK {
                self.slot_click = None;
                if let Some(k) = self.rack.rack_index(rid) {
                    if let Some(i) = self.rack.chains[k].plugins.iter().position(|p| p.uid == uid) {
                        let b = self.rack.chains[k].plugins[i].flags.bypass.load(std::sync::atomic::Ordering::Relaxed);
                        actions.push(Action::Bypass(k, i, !b));
                    }
                }
            }
        }

        // Raccourcis : 1 à 9 rappellent les scènes, Espace = GO.
        self.shortcuts(&ctx, &mut actions);

        // F11 : bascule mode scène / réglages ; Échap quitte le mode scène (ou annule l'apprentissage MIDI).
        let (f11, esc) = ctx.input(|i| (i.key_pressed(egui::Key::F11), i.key_pressed(egui::Key::Escape)));
        if esc && self.learn_all && self.learning.is_none() && !self.midi_learn_draft {
            self.set_learn_all(false);
            self.rack.status("Mode MIDI terminé");
        } else if esc && (self.learning.is_some() || self.midi_learn_draft) {
            self.learning = None;
            self.midi_learn_draft = false;
            self.rack.status("Apprentissage MIDI annulé");
        } else if (f11 || (esc && self.stage)) && !(self.stage && self.stage_locked) {
            self.set_stage(&ctx, !self.stage);
        } else if (f11 || esc) && self.stage {
            self.rack.status("Mode scène verrouillé : garde « Maintenir pour déverrouiller » enfoncé pour en sortir");
        }
        // Verrouillé : la fenêtre ne se ferme pas par erreur (Alt+F4, croix).
        if self.stage && self.stage_locked && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.rack.info("Fermeture refusée : le mode scène est verrouillé");
        }

        if self.stage {
            // Jouer : les commandes du concert seulement ; rien ne s'y modifie.
            self.stage_ui(ui, &mut actions);
        } else {
            self.page_keys(&ctx);
            self.confirm_rack_removal(ui.ctx(), &mut actions);
            self.confirm_plugin_removal(ui.ctx(), &mut actions);
            self.confirm_scenes(ui.ctx(), &mut actions);
            self.projet_fenetres(ui.ctx(), &mut actions);
            if self.show_settings {
                // Les anciens boutons « Réglages audio » mènent à la page Réglages.
                self.show_settings = false;
                self.open_audio_settings();
            }
            if matches!(self.view, View::Overview | View::Rack | View::Show | View::Routing | View::Midi | View::Projects | View::Settings) {
                // Pages façon UA : leur propre barre de titre, leur menu et leur barre d'infos.
                self.ua_page(ui, &mut actions);
            } else {
                self.nav_rail(ui);
                self.regie_bar(ui, &mut actions);
                self.status_bar(ui);
            }
            if self.show_diag {
                self.diag_window(&ctx);
            }
        }
        // Page quittée : « Modifier la scène » se referme, les touches de jeu reviennent.
        if self.view != View::Show {
            self.close_scene_editor();
        }
        self.learn_overlay(&ctx);
        self.apply(actions);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        crate::gardien::closing();
        self.rack.shutdown();
        for ch in self.rack.chains.iter_mut() {
            ch.plugins.clear();
        }
        crate::vst::module::exit_all();
        if self.rack.had_crash {
            // Un plugin planté est encore en mémoire : Windows le ferait replanter en le déchargeant.
            crate::gardien::stop_now(0);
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
                    .hint("Crée Gaudio-Rack-Live-diagnostic.txt, à glisser dans la conversation")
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

