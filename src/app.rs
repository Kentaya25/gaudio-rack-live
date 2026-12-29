//! Interface graphique (egui). Toute la logique est dans `rack.rs` : ici on
//! dessine, on collecte les actions de l'utilisateur, puis on les applique.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use anyhow::{anyhow, Result};
use eframe::egui;

use crate::engine::{self, AudioSettings, DeviceInfo};
use crate::control::{self, Target};
use crate::midi::{self, MidiIn};
use std::collections::HashMap;
use std::time::Instant;
use crate::rack::{Cure, Rack, Switch};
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
use crate::ui::widgets::{self, MeterState};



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

/// La touche des raccourcis, comme elle est écrite sur le clavier.
pub(crate) const CTRL: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };

enum Action {
    /// Monter un plugin dans le rack affiché, à cette place de la chaîne (trop loin : au bout).
    Add(ClassEntry, usize),
    /// Retirer un plugin introuvable (rack, identifiant).
    RemoveMissing(usize, u64),
    /// Déplacer un plugin, chargé ou introuvable, à cette place de la chaîne affichée.
    MoveTo(usize, u64, usize),
    /// Actions sur un plugin de n'importe quel rack (rack, position).
    Remove(usize, usize),
    ResetFault(usize, usize),
    /// Charger maintenant un plugin mis de côté.
    Reload(u64),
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
    /// Le même choix pour ce plugin dans toutes les scènes.
    SetScopeAll(u64, Scope),
    SetSafe(u64, bool),
    Learn(Target),
    EditScene(usize),
    StartAudio,
    StopAudio,
    ApplySettings(AudioSettings),
    Rescan(bool),
    Projet(projets::Geste),
    /// Annuler le dernier geste (vrai), ou le rétablir (faux).
    Step(bool),
}

struct App {
    rack: Rack,
    cache: PluginCache,
    classes: Vec<ClassEntry>,
    /// Change à chaque nouvelle liste de plugins ; `lib_list` : la bibliothèque rangée pour (recherche, par marque, liste).
    classes_gen: u64,
    lib_list: ((String, bool, u64), std::rc::Rc<[baie::Family]>),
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
    /// Dernière commande apprise qui vient de jouer, et quand.
    midi_hit: Option<(control::Trigger, Target, Instant)>,
    /// Page MIDI : assignation en cours de modification, apprentissage de son déclencheur.
    midi_draft: Option<assign::Draft>,
    midi_learn_draft: bool,
    /// Scène ouverte dans « Modifier la scène » (page Scènes).
    editing_scene: Option<usize>,
    /// Mode scène verrouillé : impossible d'en sortir ou de fermer par erreur.
    stage_locked: bool,
    /// Scène en cours et depuis quand (page Show).
    scene_since: Option<(Option<usize>, std::time::Instant)>,
    /// La scène en cours ne correspond plus à ce qu'on entend, et quand on l'a regardé.
    scene_moved: (bool, std::time::Instant),
    /// Routage : câble en cours de tirage, câble choisi, entrées et sorties montrées en plus.
    route_drag: Option<routage::Port>,
    /// Entrée ou sortie prise d'un clic : le rack cliqué ensuite s'y branche.
    route_hold: Option<routage::Port>,
    route_sel: Option<routage::Cable>,
    route_extra_in: Vec<(usize, usize)>,
    route_extra_out: Vec<session::OutPair>,
    route_all: bool,
    /// Défilement de côté de la grille : ses titres suivent.
    route_dx: f32,
    /// Partie de la page Réglages à l'écran (CARTE SON, AFFICHAGE, PLUGINS, DIAGNOSTIC).
    settings_part: usize,
    unlock_since: Option<std::time::Instant>,
    /// Aide de l'élément survolé, affichée sur la ligne du bas.
    hint: Option<String>,
    meter_states: [MeterState; 4],
    owner: Option<isize>,
    renaming: Option<(usize, String)>,
    /// Plugin à retirer, en attente de confirmation : (identifiant du rack, identifiant du plugin).
    confirm_remove: Option<(u64, u64)>,
    new_path: String,
    /// Pourquoi le dernier dossier de plugins n'a pas été ajouté.
    path_wrong: Option<String>,
    ctx: egui::Context,
    pending_autostart: bool,
    diag: crate::diag::Diag,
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
    /// Largeur de tous les racks à la dernière image : la zone qui défile ne connaît la nouvelle qu'ensuite.
    ua_racks_w: f32,
    /// Console : largeur d'une tranche, racks visibles et hauteur des tranches (image précédente), et la dernière partie
    /// ouverte à la main (trim, chaîne, départs), repliée en dernier quand la place manque.
    ua_strip_w: f32,
    ua_seen: usize,
    ua_strips_h: f32,
    ua_open: Option<usize>,
    ua_scroll_to: Option<f32>,
    /// Rack à amener à l'écran sur la Console (il vient d'être créé).
    ua_show_rack: Option<usize>,
    /// « Lancer le signal de test ? » est à l'écran.
    confirm_tone: bool,
    confirm_stop: bool,
    /// Coupures du son déjà comptées, et l'heure de la dernière.
    drops_seen: Option<u64>,
    drop_at: Option<(Instant, String)>,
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
            classes_gen: 0,
            lib_list: ((String::new(), false, u64::MAX), Vec::new().into()),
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
            midi_hit: None,
            midi_draft: None,
            midi_learn_draft: false,
            editing_scene: None,
            stage_locked: false,
            scene_since: None,
            scene_moved: (false, std::time::Instant::now()),
            route_drag: None,
            route_hold: None,
            route_sel: None,
            route_extra_in: Vec::new(),
            route_extra_out: Vec::new(),
            route_all: false,
            route_dx: 0.0,
            settings_part: 0,
            unlock_since: None,
            hint: None,
            meter_states: Default::default(),
            owner: window_handle(cc),
            renaming: None,
            confirm_remove: None,
            new_path: String::new(),
            path_wrong: None,
            ctx: cc.egui_ctx.clone(),
            pending_autostart: false,
            diag: Default::default(),
            banner_details: false,
            stage: false,
            stage_seen: None,
            view: View::Overview,
            rack_meters: Default::default(),
            renaming_rack: None,
            confirm_remove_rack: None,
            scroll_to_tab: false,
            ua_x_off: 0.0,
            ua_racks_w: 0.0,
            ua_strip_w: 142.0,
            ua_seen: 1,
            ua_strips_h: 800.0,
            ua_open: None,
            ua_scroll_to: None,
            ua_show_rack: None,
            confirm_tone: false,
            confirm_stop: false,
            drops_seen: None,
            drop_at: None,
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
                    Err(err) => self.rack.fail(format!("Impossible d'ajouter {} : {err:#}", e.name)),
                },
                Action::Remove(k, i) => {
                    self.rack.remove_plugin(k, i);
                    self.confirm_remove = None;
                }
                Action::RemoveMissing(k, uid) => {
                    self.rack.remove_missing(k, uid);
                    self.confirm_remove = None;
                }
                Action::MoveTo(k, uid, to) => {
                    self.rack.move_to(k, uid, to);
                    self.unit_sel = Some(uid);
                    self.scroll_to_unit = true;
                }
                Action::ResetFault(k, i) => self.rack.reset_fault(k, i),
                Action::Reload(uid) => self.rack.reload_aside(uid),
                Action::Bypass(k, i, b) => {
                    if let Some(uid) = self.rack.chains.get(k).and_then(|c| c.plugins.get(i)).map(|p| p.uid) {
                        self.rack.switch(Switch::Bypass(uid), b);
                    }
                }
                Action::Editor(k, i) => self.rack.open_editor(k, i, self.owner),
                Action::CloseEditor(k, i) => self.rack.close_editor(k, i),
                Action::SetBaseRacks(n) => {
                    self.rack.set_base_racks(n);
                    self.confirm_remove = None;
                    self.unit_sel = None;
                }
                // Depuis la Console, on y reste : le nouveau rack vient à l'écran.
                Action::AddRack => match self.rack.add_rack() {
                    Ok(_) => self.show_added_rack(),
                    Err(e) => self.rack.fail(format!("Impossible d'ajouter un rack : {e:#}")),
                },
                Action::DuplicateRack(k) => match self.rack.duplicate_rack(k) {
                    Ok(_) => self.show_added_rack(),
                    Err(e) => self.rack.fail(format!("Rack non dupliqué : {e:#}")),
                },
                Action::RemoveRack(k) => {
                    if let Err(e) = self.rack.remove_rack(k) {
                        self.rack.fail(format!("Rack non retiré : {e:#}"));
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
                Action::RackOn(k, b) => {
                    if let Some(id) = self.rack.chains.get(k).map(|c| c.id) {
                        self.rack.switch(Switch::RackOn(id), b);
                    }
                }
                Action::RackMute(k, b) => self.rack.set_rack_mute(k, b),
                Action::RackSolo(k, b) => self.rack.set_rack_solo(k, b),
                Action::SetRoute(k, input, outs) => self.rack.change_route(k, input, outs),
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
                Action::SetScopeAll(uid, scope) => self.rack.snapshot_set_scope_all(uid, scope),
                Action::SetSafe(uid, safe) => self.rack.set_recall_safe(uid, safe),
                Action::Learn(t) => self.start_learning(t),
                Action::EditScene(i) => {
                    self.close_scene_editor();
                    self.view = View::Show;
                    self.editing_scene = Some(i);
                }
                Action::StartAudio => {
                    // Démarré à la main : il repart aussi au prochain lancement, et on le dit la première fois.
                    let first = !std::mem::replace(&mut self.rack.session.audio.autostart, true);
                    if let Err(e) = self.rack.start_audio() {
                        self.rack.fail_at(Cure::Audio, format!("Démarrage audio impossible : {}", engine::plain(&e)));
                        // Comme au lancement : le bandeau le dit, et l'essai suivant part tout seul.
                        self.rack.schedule_restart();
                    } else if first {
                        self.rack.info("Audio en marche · il démarrera aussi tout seul avec Rack Live (page RÉGLAGES)");
                    }
                }
                // Plus rien ne sort : on demande, sauf si rien ne sortait déjà.
                Action::StopAudio if self.rack.engine.is_running() => self.confirm_stop = true,
                Action::StopAudio => self.stop_audio(),
                Action::ApplySettings(s) => match self.rack.set_audio_settings(s) {
                    Ok(()) => {
                        self.show_settings = false;
                        self.rack.save();
                    }
                    Err(e) => self.rack.fail(format!("Réglages refusés : {}", engine::plain(&e))),
                },
                Action::Rescan(force) => self.start_scan(force),
                Action::Projet(g) => self.geste_projet(g),
                Action::Step(back) => self.step(back),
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
                self.classes_gen += 1;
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
                self.classes_gen += 1;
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
                    if fails > 0 { format!(", {fails} fichier{0} ignoré{0}", if fails > 1 { "s" } else { "" }) } else { String::new() }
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
                Some(k) => format!("Bypass de {}", self.rack.session.racks[k].name),
                None => "Rack retiré".into(),
            },
            Target::RackMute(id) => match self.rack.rack_index(id) {
                Some(k) => format!("Muet de {}", self.rack.session.racks[k].name),
                None => "Rack retiré".into(),
            },
            Target::RackSolo(id) => match self.rack.rack_index(id) {
                Some(k) => format!("Solo de {}", self.rack.session.racks[k].name),
                None => "Rack retiré".into(),
            },
        }
    }

    /// Annuler ou rétablir, puis remettre l'écran d'accord avec ce qui est revenu.
    fn step(&mut self, back: bool) {
        let done = if back { self.rack.undo() } else { self.rack.redo() };
        if done.is_none() {
            return;
        }
        if let Some(uid) = self.rack.take_put_back() {
            self.unit_sel = Some(uid);
            self.scroll_to_unit = true;
        }
        self.confirm_remove = None;
        self.confirm_remove_rack = None;
        self.scroll_to_tab = true;
        self.scenes_put_back();
    }

    /// Arrêté par choix : il ne redémarre pas tout seul, ici ni au prochain lancement.
    fn stop_audio(&mut self) {
        self.draft.autostart = false;
        self.rack.stop_by_user();
    }

    /// Lance l'apprentissage MIDI d'une commande.
    fn start_learning(&mut self, t: Target) {
        let pedal = self.pedal_on();
        if !pedal && !self.rack.session.keys_on {
            self.rack.info("Allume d'abord un appareil dans la page MIDI");
            self.view = View::Midi;
            return;
        }
        let what = self.target_label(t);
        self.learning = Some(t);
        self.learn_done = None;
        self.rack.status(match (pedal, self.rack.session.keys_on) {
            (true, true) => format!("Touche ta pédale, ton contrôleur ou une lettre du clavier pour « {what} »"),
            (true, false) => format!("Touche ta pédale ou ton contrôleur pour « {what} »"),
            _ => format!("Touche une lettre du clavier pour « {what} » · pour une pédale, allume-la d'abord dans la page MIDI"),
        });
    }

    /// Taille du texte (page Réglages) : la plus grande qui tient dans la fenêtre, jamais plus que celle choisie.
    fn text_size(&mut self, ctx: &egui::Context) {
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let z = ctx.zoom_factor();
        let fit = regie::text_zoom(self.rack.session.text_size, ctx.content_rect().size() * z);
        if (fit - z).abs() > 0.001 {
            ctx.set_zoom_factor(fit);
        }
    }

    /// Un échec réglé s'efface tout seul.
    fn check_cures(&mut self) {
        match self.rack.failure.as_ref().and_then(|f| f.cure) {
            Some(Cure::Audio) if self.rack.engine.is_running() => self.rack.cured(Cure::Audio),
            Some(Cure::Midi) if self.midi_failed.is_empty() && !self.midi_ports.is_empty() && self.midi_deaf().is_empty() => self.rack.cured(Cure::Midi),
            _ => {}
        }
    }

    /// F9 : COUPER TOUT, sur toutes les pages, même en écrivant ou devant une question. Tenue, elle ne bascule qu'une fois.
    fn cut_key(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let hit = ctx.input_mut(|i| {
            let was = i.events.len();
            let mut pressed = false;
            i.events.retain(|e| match e {
                egui::Event::Key { key: egui::Key::F9, pressed: true, repeat, .. } => {
                    pressed |= !repeat;
                    false
                }
                _ => true,
            });
            pressed && was != i.events.len()
        });
        if hit {
            actions.push(Action::Run(Target::Mute));
        }
    }

    /// Un rack vient d'être créé : la Console l'amène à l'écran, les autres pages ouvrent la page Rack.
    fn show_added_rack(&mut self) {
        self.ua_show_rack = Some(self.rack.cur());
        if self.view != View::Overview {
            self.view = View::Rack;
        }
        self.scroll_to_tab = true;
    }

    /// Raccourcis clavier de jeu (hors saisie de texte). Les touches sont consommées
    /// pour qu'un bouton qui a le focus ne les reçoive pas en plus.
    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if ctx.text_edit_focused() {
            return;
        }
        // Une confirmation ou un menu est ouvert, une scène se modifie : les touches de jeu
        // ne partent pas en douce derrière (Espace ne lance pas GO).
        let editing = self.editing_scene.is_some();
        if self.midi_learn_draft && !egui::Popup::is_any_open(ctx) {
            // L'assignation attend son déclencheur : une lettre du clavier en est un.
            self.midi_keys(ctx);
            return;
        }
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
        // Un réglage est choisi avec Tab : Espace et les flèches sont pour lui, jusqu'à Échap ou un clic.
        // La télécommande (Page suivante, Page précédente) joue toujours ; en mode Jouer, tout joue toujours.
        let on_control = !self.stage && ctx.memory(|m| m.focused()).is_some();
        // Espace et les chiffres ne jouent que là où GO se voit ; Page suivante et Page précédente, partout.
        let sees_go = self.stage || matches!(self.view, View::Show | View::Overview);
        // Ailleurs, une flèche après un clic sur un fader voudrait dire « un peu plus » : elle ne change pas de scène.
        let arrows = self.stage || self.view == View::Show;
        ctx.input_mut(|i| {
            if on_control || !sees_go {
                for (key, t) in [(Key::PageDown, Target::Next), (Key::PageUp, Target::Previous)] {
                    if i.consume_key(Modifiers::NONE, key) {
                        actions.push(Action::Run(t));
                    }
                }
                return;
            }
            let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
            for (k, key) in digits.iter().enumerate() {
                if i.consume_key(Modifiers::NONE, *key) && k < n {
                    actions.push(Action::SnapRecall(k));
                }
            }
            // GO : Espace, Page suivante ou flèche droite (les télécommandes de présentation
            // envoient Page suivante / Page précédente : une pédale à petit prix).
            for key in [Key::Space, Key::PageDown, Key::ArrowRight] {
                if (key != Key::ArrowRight || arrows) && i.consume_key(Modifiers::NONE, key) {
                    actions.push(Action::Run(Target::Next));
                }
            }
            for key in [Key::PageUp, Key::ArrowLeft] {
                if (key != Key::ArrowLeft || arrows) && i.consume_key(Modifiers::NONE, key) {
                    actions.push(Action::Run(Target::Previous));
                }
            }
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        ua::wheel_frame(ui.ctx());
        self.text_size(ui.ctx());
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
                self.rack.fail_at(Cure::Audio, format!("Démarrage audio impossible : {}", engine::plain(&e)));
                self.rack.schedule_restart();
            }
        }
        self.rack.tick();
        self.poll_background();
        self.check_cures();
        let ctx = ui.ctx().clone();
        // Aide posée par l'élément survolé à l'image précédente.
        self.hint = widgets::take_hint(&ctx);
        // Rien ne bouge sans le son : l'ordinateur souffle. Un geste ou une commande MIDI réveille tout de suite.
        ctx.request_repaint_after(Duration::from_millis(if self.rack.engine.is_running() { 33 } else { 100 }));

        self.diag.update(&self.rack);
        self.feed_meters();
        self.feed_output_meters();
        self.track_show();

        let mut actions: Vec<Action> = Vec::new();
        self.suivre_projets(frame, &mut actions);

        self.cut_key(&ctx, &mut actions);
        // Raccourcis : 1 à 9 rappellent les scènes, Espace = GO.
        self.shortcuts(&ctx, &mut actions);

        // F11 : bascule Jouer / réglages ; Échap quitte Jouer (ou annule l'apprentissage MIDI).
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
            self.rack.status("Mode Jouer verrouillé : garde « Maintenir pour déverrouiller » enfoncé pour en sortir");
        }
        // Verrouillé : la fenêtre ne se ferme pas par erreur (Alt+F4, croix).
        if self.stage && self.stage_locked && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.rack.info("Fermeture refusée : le mode Jouer est verrouillé");
        }

        if self.stage {
            // Jouer : les commandes du concert seulement ; rien ne s'y modifie.
            self.stage_ui(ui, &mut actions);
        } else {
            self.page_keys(&ctx, &mut actions);
            self.confirm_rack_removal(ui.ctx(), &mut actions);
            self.confirm_plugin_removal(ui.ctx(), &mut actions);
            self.confirm_test_tone(ui.ctx());
            self.confirm_audio_stop(ui.ctx());
            self.confirm_scenes(ui.ctx(), &mut actions);
            self.projet_fenetres(ui.ctx(), &mut actions);
            if self.show_settings {
                // Les anciens boutons « Réglages audio » mènent à la page Réglages.
                self.show_settings = false;
                self.open_audio_settings();
            }
            self.ua_page(ui, &mut actions);
        }
        // Page quittée : « Modifier la scène » se referme, les touches de jeu reviennent.
        if self.view != View::Show {
            self.close_scene_editor();
        }
        self.learn_overlay(&ctx);
        self.apply(actions);
        // Le signal de test remplace toutes les entrées : il ne sort pas de la page Rack.
        let tone = &self.rack.engine.controls.test_tone;
        if (self.stage || self.view != View::Rack) && tone.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.rack.status("Signal de test arrêté : tes entrées sont revenues");
        }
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

