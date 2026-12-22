//! Liaison audio entre Gaudio Rack Live et le module chargé par Windows.
//!
//! Un fichier projeté en mémoire par entrée Windows (`%ProgramData%\Gaudio Rack Live\micro\{id}.lien`),
//! avec deux tampons circulaires stéréo :
//! - **traité** : Rack Live écrit, le module lit (ce que les applis entendent) ;
//! - **brut** : le module écrit ce que capte l'entrée, Rack Live peut le lire (cas du micro unique).
//!
//! Chaque lecteur garde sa propre position : il n'attend jamais l'écrivain, et l'écrivain n'attend
//! jamais personne. Le lecteur rattrape la dérive des horloges en rééchantillonnant (voir
//! `input_stage.rs` de Rack Live, même méthode). Temps réel : aucune allocation, aucun verrou.
//!
//! Le module tourne dans un service de Windows : rien de ce qui est lu dans le fichier n'est cru
//! sur parole (positions ramenées dans le tampon, fréquences et blocs bornés, valeurs vérifiées).

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};
use std::sync::Arc;

/// À augmenter quand la disposition du fichier ou le comportement du module change.
pub const VERSION: u32 = 1;
const MAGIE: u32 = 0x474D_4943;
/// Taille des tampons, en trames stéréo (0,68 s à 48 kHz, 0,17 s à 192 kHz).
const TRAMES: usize = 1 << 15;
const BLOC_MAX: u32 = 4096;
/// Sans nouvelle de l'écrivain pendant ce temps, on le considère absent.
const ABSENCE_S: f64 = 0.2;

#[repr(C)]
struct Voie {
    frequence: AtomicU32,
    /// Taille des paquets écrits (trames) : fixe l'avance à garder.
    bloc: AtomicU32,
    /// Nombre total de trames écrites.
    pos: AtomicU64,
    data: [AtomicU32; TRAMES * 2],
}

#[repr(C)]
struct Partage {
    magie: AtomicU32,
    version: AtomicU32,
    /// Rack Live absent : 0 = le micro brut passe, 1 = silence.
    secours: AtomicU32,
    /// Instance du module qui alimente la voie « brut ».
    proprietaire: AtomicU32,
    /// Passages du module (avance quand une appli écoute l'entrée).
    passages: AtomicU64,
    traite: Voie,
    brut: Voie,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sens {
    Traite,
    Brut,
}

/// Le fichier partagé, projeté en mémoire.
pub struct Lien {
    vue: *const Partage,
    chemin: PathBuf,
    _fichier: File,
}

// La vue reste valable toute la vie de `Lien` et n'est lue ou écrite que par des atomiques.
unsafe impl Send for Lien {}
unsafe impl Sync for Lien {}

pub fn dossier() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    #[cfg(not(windows))]
    let base = std::env::temp_dir();
    base.join("Gaudio Rack Live").join("micro")
}

/// Fichier de liaison d'une entrée Windows (`id` : « {xxxxxxxx-…} »).
pub fn chemin(id: &str) -> PathBuf {
    dossier().join(format!("{}.lien", id.to_lowercase()))
}

impl Lien {
    /// Crée le fichier s'il manque (à la bonne taille), puis l'ouvre.
    pub fn creer(p: &Path) -> std::io::Result<Arc<Lien>> {
        let mut o = File::options();
        o.read(true).write(true).create(true).truncate(false);
        // FILE_ATTRIBUTE_TEMPORARY : Windows le garde en mémoire et évite de l'écrire sur le disque.
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::attributes(&mut o, 0x100);
        let f = o.open(p)?;
        let taille = std::mem::size_of::<Partage>() as u64;
        if f.metadata()?.len() != taille {
            f.set_len(taille)?;
        }
        drop(f);
        let l = Lien::projeter(p)?;
        let s = l.partage();
        if s.magie.load(Relaxed) != MAGIE || s.version.load(Relaxed) != VERSION {
            for v in [&s.traite, &s.brut] {
                v.frequence.store(0, Relaxed);
                v.pos.store(0, Relaxed);
            }
            s.version.store(VERSION, Relaxed);
            s.magie.store(MAGIE, Release);
        }
        Ok(Arc::new(l))
    }

    /// Ouvre une liaison existante.
    pub fn ouvrir(p: &Path) -> std::io::Result<Arc<Lien>> {
        let l = Lien::projeter(p)?;
        let s = l.partage();
        if s.magie.load(Acquire) != MAGIE || s.version.load(Relaxed) != VERSION {
            return Err(std::io::Error::other("liaison d'une autre version"));
        }
        Ok(Arc::new(l))
    }

    fn projeter(p: &Path) -> std::io::Result<Lien> {
        let f = File::options().read(true).write(true).open(p)?;
        let taille = std::mem::size_of::<Partage>();
        // Un fichier trop court ferait planter le service audio à la lecture : refusé.
        // (Windows interdit ensuite de le raccourcir tant qu'il est projeté.)
        if f.metadata()?.len() < taille as u64 {
            return Err(std::io::Error::other("liaison incomplète"));
        }
        let vue = Lien::vue(&f, taille)?;
        let l = Lien { vue, chemin: p.to_path_buf(), _fichier: f };
        l.prechauffer();
        Ok(l)
    }

    #[cfg(not(windows))]
    fn vue(f: &File, taille: usize) -> std::io::Result<*const Partage> {
        use std::os::fd::AsRawFd;
        // SAFETY : projection neuve d'un fichier ouvert, d'au moins `taille` octets.
        let v = unsafe { libc::mmap(std::ptr::null_mut(), taille, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, f.as_raw_fd(), 0) };
        if v == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error());
        }
        Ok(v as *const Partage)
    }

    #[cfg(windows)]
    fn vue(f: &File, taille: usize) -> std::io::Result<*const Partage> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::*;
        unsafe {
            let m = CreateFileMappingW(f.as_raw_handle() as _, std::ptr::null(), PAGE_READWRITE, 0, taille as u32, std::ptr::null());
            if m.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let v = MapViewOfFile(m, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, taille);
            let e = std::io::Error::last_os_error();
            CloseHandle(m); // la vue garde la projection en vie
            if v.Value.is_null() {
                return Err(e);
            }
            Ok(v.Value as *const Partage)
        }
    }

    /// Touche chaque page maintenant, pour que le thread audio n'ait pas à attendre le disque.
    fn prechauffer(&self) {
        let s = self.partage();
        for v in [&s.traite, &s.brut] {
            for d in v.data.iter().step_by(1024) {
                std::hint::black_box(d.load(Relaxed));
            }
        }
    }

    fn partage(&self) -> &Partage {
        unsafe { &*self.vue }
    }

    fn voie(&self, s: Sens) -> &Voie {
        match s {
            Sens::Traite => &self.partage().traite,
            Sens::Brut => &self.partage().brut,
        }
    }

    /// Rack Live fermé : vrai = silence, faux = le micro brut passe.
    pub fn secours_silence(&self) -> bool {
        self.partage().secours.load(Relaxed) == 1
    }

    pub fn regler_secours(&self, silence: bool) {
        self.partage().secours.store(silence as u32, Relaxed);
    }

    /// Compteur qui avance tant qu'une appli écoute l'entrée.
    pub fn passages(&self) -> u64 {
        self.partage().passages.load(Relaxed)
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn noter_passage(&self) {
        self.partage().passages.fetch_add(1, Relaxed);
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn prendre_propriete(&self, qui: u32) {
        self.partage().proprietaire.store(qui, Relaxed);
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn est_proprietaire(&self, qui: u32) -> bool {
        self.partage().proprietaire.load(Relaxed) == qui
    }
}

impl Drop for Lien {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Memory::*;
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.vue as *mut _ });
        }
        #[cfg(not(windows))]
        unsafe {
            libc::munmap(self.vue as *mut _, std::mem::size_of::<Partage>());
        }
    }
}

/// Écrit dans un des deux tampons.
pub struct Emetteur {
    lien: Arc<Lien>,
    sens: Sens,
    /// Verrou tenu par Rack Live : une seule fenêtre peut alimenter une entrée Windows.
    _verrou: Option<File>,
}

impl Emetteur {
    /// Côté Rack Live. Échoue si une autre fenêtre de Rack Live alimente déjà cette entrée.
    pub fn exclusif(lien: Arc<Lien>, frequence: u32) -> std::io::Result<Emetteur> {
        let p = lien.chemin.with_extension("verrou");
        let f = File::options().read(true).write(true).create(true).truncate(false).open(p)?;
        f.try_lock().map_err(|_| std::io::Error::other("déjà alimenté par une autre fenêtre de Gaudio Rack Live"))?;
        lien.voie(Sens::Traite).frequence.store(frequence, Relaxed);
        Ok(Emetteur { lien, sens: Sens::Traite, _verrou: Some(f) })
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn nouveau(lien: Arc<Lien>, sens: Sens, frequence: u32) -> Emetteur {
        lien.voie(sens).frequence.store(frequence, Relaxed);
        Emetteur { lien, sens, _verrou: None }
    }

    /// Annonce la taille des paquets à venir.
    pub fn bloc(&self, trames: usize) {
        self.lien.voie(self.sens).bloc.store(trames.min(BLOC_MAX as usize) as u32, Relaxed);
    }

    /// Ajoute des trames (`muet` : silence de même durée).
    pub fn ecrire(&self, l: &[f32], r: &[f32], muet: bool) {
        let v = self.lien.voie(self.sens);
        let pos = v.pos.load(Relaxed);
        let n = l.len().min(r.len());
        for i in 0..n {
            let k = (pos.wrapping_add(i as u64) as usize % TRAMES) * 2;
            let (a, b) = if muet { (0.0, 0.0) } else { (l[i], r[i]) };
            v.data[k].store(a.to_bits(), Relaxed);
            v.data[k + 1].store(b.to_bits(), Relaxed);
        }
        v.pos.store(pos.wrapping_add(n as u64), Release);
    }
}

/// État de l'écrivain, vu par le lecteur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Etat {
    /// Personne n'écrit.
    Absent,
    /// Présent, avance en cours de constitution (silence rendu).
    Attente,
    Son,
}

/// Correction maximale du rapport (±1 %) : couvre toute dérive réelle d'horloge.
const CORRECTION_MAX: f64 = 0.01;
const FENETRE_S: f64 = 0.5;
const GAIN_BOUCLE: f64 = 0.1;
/// Marge contre les retards d'ordonnancement : les deux threads audio n'ont pas la même horloge.
const MARGE_S: f64 = 0.002;

/// Lit un tampon à la cadence et à la fréquence du lecteur.
pub struct Lecteur {
    lien: Arc<Lien>,
    sens: Sens,
    sortie: f64,
    entree: f64,
    pos: u64,
    vu: u64,
    /// Trames de sortie depuis la dernière nouvelle de l'écrivain.
    attente: f64,
    amorce: bool,
    hist: [[f32; 2]; 4],
    frac: f64,
    rapport: f64,
    somme: f64,
    duree: f64,
    integ: f64,
    pub trous: u32,
}

#[inline]
fn hermite(y0: f32, y1: f32, y2: f32, y3: f32, x: f32) -> f32 {
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * x + c2) * x + c1) * x + y1
}

fn propre(bits: u32) -> f32 {
    let v = f32::from_bits(bits);
    if v.is_finite() {
        v.clamp(-8.0, 8.0)
    } else {
        0.0
    }
}

impl Lecteur {
    pub fn nouveau(lien: Arc<Lien>, sens: Sens, frequence: f64) -> Lecteur {
        let vu = lien.voie(sens).pos.load(Acquire);
        Lecteur {
            lien,
            sens,
            sortie: frequence.max(1.0),
            entree: 0.0,
            pos: vu,
            vu,
            attente: f64::INFINITY,
            amorce: true,
            hist: [[0.0; 2]; 4],
            frac: 0.0,
            rapport: 1.0,
            somme: 0.0,
            duree: 0.0,
            integ: 0.0,
            trous: 0,
        }
    }

    /// Remplit `l` et `r` (même longueur). Rend du silence quand il n'y a rien à lire.
    pub fn lire(&mut self, l: &mut [f32], r: &mut [f32]) -> Etat {
        let n = l.len().min(r.len());
        let lien = self.lien.clone();
        let v = lien.voie(self.sens);
        let ecrit = v.pos.load(Acquire);
        let silence = |l: &mut [f32], r: &mut [f32]| {
            l.fill(0.0);
            r.fill(0.0);
        };

        if ecrit != self.vu {
            if self.attente > ABSENCE_S * self.sortie {
                // L'écrivain (re)vient : on repart de maintenant, pas de son ancien.
                self.pos = self.vu;
                self.amorce = true;
            }
            self.vu = ecrit;
            self.attente = 0.0;
        } else {
            self.attente += n as f64;
        }
        let frequence = v.frequence.load(Relaxed);
        if self.attente > ABSENCE_S * self.sortie || !(8_000..=768_000).contains(&frequence) {
            self.amorce = true;
            silence(l, r);
            return Etat::Absent;
        }
        if frequence as f64 != self.entree {
            self.entree = frequence as f64;
            self.rapport = self.entree / self.sortie;
            self.integ = 0.0;
            self.pos = ecrit;
            self.amorce = true;
        }

        let nominal = self.entree / self.sortie;
        let bloc = v.bloc.load(Relaxed).clamp(1, BLOC_MAX) as f64;
        let besoin = n as f64 * nominal;
        let cible = (bloc + besoin + MARGE_S * self.entree).min(TRAMES as f64 / 2.0);
        let mut dispo = ecrit.wrapping_sub(self.pos) as i64 as f64;
        if dispo < 0.0 || dispo > (cible + 6.0 * bloc.max(besoin)).min(TRAMES as f64 * 0.75) {
            // Retard trop grand (ou fichier recréé) : retour à la bonne avance d'un coup.
            self.pos = ecrit.wrapping_sub((cible as u64).min(ecrit));
            dispo = ecrit.wrapping_sub(self.pos) as f64;
            self.somme = 0.0;
            self.duree = 0.0;
        }
        if self.amorce {
            if dispo < cible {
                silence(l, r);
                return Etat::Attente;
            }
            self.pos = ecrit.wrapping_sub(cible as u64);
            dispo = cible;
            self.amorce = false;
            self.frac = 0.0;
            self.hist = [[0.0; 2]; 4];
            self.somme = 0.0;
            self.duree = 0.0;
        }
        if dispo < (n as f64 * self.rapport).ceil() + 2.0 {
            self.trous = self.trous.saturating_add(1);
            self.amorce = true;
            silence(l, r);
            return Etat::Attente;
        }

        self.somme += dispo * n as f64;
        self.duree += n as f64;
        if self.duree >= FENETRE_S * self.sortie {
            let ecart = self.somme / self.duree - cible;
            let kp = GAIN_BOUCLE / (self.entree * self.duree / self.sortie);
            self.integ = (self.integ + 0.1 * kp * ecart).clamp(-CORRECTION_MAX, CORRECTION_MAX);
            self.rapport = nominal * (1.0 + (kp * ecart + self.integ).clamp(-CORRECTION_MAX, CORRECTION_MAX));
            self.somme = 0.0;
            self.duree = 0.0;
        }

        for i in 0..n {
            while self.frac >= 1.0 {
                self.hist.copy_within(1.., 0);
                let k = (self.pos as usize % TRAMES) * 2;
                self.hist[3] = [propre(v.data[k].load(Relaxed)), propre(v.data[k + 1].load(Relaxed))];
                self.pos = self.pos.wrapping_add(1);
                self.frac -= 1.0;
            }
            let (h, x) = (&self.hist, self.frac as f32);
            l[i] = hermite(h[0][0], h[1][0], h[2][0], h[3][0], x);
            r[i] = hermite(h[0][1], h[1][1], h[2][1], h[3][1], x);
            self.frac += self.rapport;
        }
        Etat::Son
    }

    /// Même horloge et même fréquence des deux côtés : rend tout ce qui vient d'arriver
    /// (trames stéréo entrelacées), sans avance ni rééchantillonnage.
    fn vider(&mut self, tampon: &mut [f32]) -> usize {
        let lien = self.lien.clone();
        let v = lien.voie(self.sens);
        let ecrit = v.pos.load(Acquire);
        let max = tampon.len() / 2;
        if ecrit.wrapping_sub(self.pos) > max as u64 {
            self.pos = ecrit.wrapping_sub((max as u64).min(ecrit));
        }
        let n = (ecrit.wrapping_sub(self.pos) as usize).min(max);
        for f in tampon.chunks_exact_mut(2).take(n) {
            let k = (self.pos as usize % TRAMES) * 2;
            f[0] = propre(v.data[k].load(Relaxed));
            f[1] = propre(v.data[k + 1].load(Relaxed));
            self.pos = self.pos.wrapping_add(1);
        }
        n
    }
}

/// Rack Live écoute une entrée qui porte aussi un Micro Windows : il doit recevoir le son **brut**
/// du micro, pas son propre son traité. Windows lui donne le second ; le module lui rend le premier.
pub struct RetourBrut {
    lecteur: Lecteur,
    frequence: u32,
    tampon: Vec<f32>,
    l: Vec<f32>,
    r: Vec<f32>,
    vu: u64,
    /// Trames captées sans nouvelle du module.
    muet: f64,
}

impl RetourBrut {
    pub fn nouveau(lien: Arc<Lien>, frequence: u32) -> RetourBrut {
        let vu = lien.voie(Sens::Brut).pos.load(Acquire);
        let n = BLOC_MAX as usize * 2;
        RetourBrut {
            lecteur: Lecteur::nouveau(lien, Sens::Brut, frequence as f64),
            frequence,
            tampon: vec![0.0; n * 2],
            l: vec![0.0; n],
            r: vec![0.0; n],
            vu,
            muet: 0.0,
        }
    }

    /// Pour `trames` trames captées, rend le son brut correspondant (stéréo entrelacé).
    /// `None` : le module ne tourne pas, ce que Windows a capté est déjà le micro brut.
    pub fn prendre(&mut self, trames: usize) -> Option<&[f32]> {
        let v = self.lecteur.lien.voie(Sens::Brut);
        let ecrit = v.pos.load(Acquire);
        let freq = v.frequence.load(Relaxed);
        if ecrit != self.vu {
            self.vu = ecrit;
            self.muet = 0.0;
        } else {
            self.muet += trames as f64;
            if self.muet > 0.3 * self.frequence as f64 {
                self.lecteur.pos = ecrit;
                return None;
            }
        }
        if freq == self.frequence {
            let n = self.lecteur.vider(&mut self.tampon);
            return Some(&self.tampon[..n * 2]);
        }
        let n = trames.min(self.l.len());
        self.lecteur.lire(&mut self.l[..n], &mut self.r[..n]);
        for i in 0..n {
            self.tampon[2 * i] = self.l[i];
            self.tampon[2 * i + 1] = self.r[i];
        }
        Some(&self.tampon[..n * 2])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn essai(nom: &str) -> (Arc<Lien>, PathBuf) {
        let d = std::env::temp_dir().join(format!("gaudio-micro-{}-{nom}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("{essai}.lien");
        let _ = std::fs::remove_file(&p);
        (Lien::creer(&p).unwrap(), p)
    }

    /// Simule deux horloges : l'écrivain à `reel` Hz par blocs de `be`, le lecteur à `fs` par blocs de `bs`.
    /// Renvoie (trous, plus grand saut entre deux échantillons voisins, crête).
    fn course(nom: &str, nominal: u32, reel: f64, be: usize, fs: f64, bs: usize, duree: f64) -> (u32, f32, f32) {
        let (lien, p) = essai(nom);
        let autre = Lien::ouvrir(&p).unwrap(); // deuxième projection, comme dans l'autre processus
        let e = Emetteur::nouveau(lien, Sens::Traite, nominal);
        let mut lec = Lecteur::nouveau(autre, Sens::Traite, fs);
        let (mut te, mut ts, mut phase) = (0.0f64, 0.0003f64, 0.0f64);
        let (mut l, mut r) = (vec![0.0; bs], vec![0.0; bs]);
        let (mut dernier, mut saut, mut crete, mut sons) = (None::<f32>, 0.0f32, 0.0f32, 0);
        while ts < duree {
            if te <= ts {
                let x: Vec<f32> = (0..be)
                    .map(|_| {
                        phase = (phase + 440.0 / reel).fract();
                        0.5 * (phase * std::f64::consts::TAU).sin() as f32
                    })
                    .collect();
                e.bloc(be);
                e.ecrire(&x, &x, false);
                te += be as f64 / reel;
            } else {
                if lec.lire(&mut l, &mut r) == Etat::Son {
                    sons += 1;
                    assert_eq!(l, r);
                    for &s in &l {
                        if let Some(d) = dernier.filter(|_| sons > 3) {
                            saut = saut.max((s - d).abs());
                        }
                        dernier = Some(s);
                        crete = crete.max(s.abs());
                    }
                }
                ts += bs as f64 / fs;
            }
        }
        assert!(sons > 10, "aucun son reçu");
        (lec.trous, saut, crete)
    }

    /// 440 Hz à 0,5 : deux échantillons voisins diffèrent d'au plus 0,0288 à 48 kHz (0,0313 à 44,1). Un clic dépasse.
    #[test]
    fn deux_horloges_sans_clic() {
        for (nom, nominal, reel, be, fs, bs) in [
            ("meme", 48_000, 48_000.0, 128, 48_000.0, 480),
            ("rapide", 48_000, 48_010.0, 128, 48_000.0, 480),
            ("lente", 48_000, 47_990.0, 1024, 48_000.0, 480),
            ("441", 44_100, 44_100.0, 256, 48_000.0, 480),
            ("96", 96_000, 96_003.0, 256, 48_000.0, 480),
            ("petit", 48_000, 48_002.0, 32, 44_100.0, 441),
        ] {
            let (trous, saut, crete) = course(nom, nominal, reel, be, fs, bs, 60.0);
            assert_eq!(trous, 0, "{nom} : trous");
            assert!(saut < 0.034, "{nom} : clic ({saut})");
            assert!((0.49..0.51).contains(&crete), "{nom} : niveau {crete}");
        }
    }

    #[test]
    fn absence_puis_retour() {
        let (lien, _) = essai("absence");
        let e = Emetteur::nouveau(lien.clone(), Sens::Traite, 48_000);
        let mut lec = Lecteur::nouveau(lien, Sens::Traite, 48_000.0);
        let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
        assert_eq!(lec.lire(&mut l, &mut r), Etat::Absent, "personne n'a encore écrit");
        let un = vec![0.5f32; 480];
        let mut tour = |ecrire: bool| {
            if ecrire {
                e.bloc(480);
                e.ecrire(&un, &un, false);
            }
            (lec.lire(&mut l, &mut r), l[479])
        };
        for _ in 0..10 {
            tour(true);
        }
        assert_eq!(tour(true), (Etat::Son, 0.5));
        for _ in 0..25 {
            tour(false);
        }
        assert_eq!(tour(false), (Etat::Absent, 0.0), "Rack Live fermé");
        for _ in 0..5 {
            tour(true);
        }
        assert_eq!(tour(true), (Etat::Son, 0.5), "Rack Live rouvert");
    }

    /// Un contenu absurde (fichier abîmé ou malveillant) ne doit ni paniquer ni produire de valeur folle.
    #[test]
    fn contenu_hostile() {
        let (lien, _) = essai("hostile");
        let mut lec = Lecteur::nouveau(lien.clone(), Sens::Traite, 48_000.0);
        let mut brut = RetourBrut::nouveau(lien.clone(), 48_000);
        let (mut l, mut r) = (vec![0.0; 480], vec![0.0; 480]);
        let mut g = 0x1234_5678_9abc_def0u64;
        for _ in 0..20_000 {
            g ^= g << 13;
            g ^= g >> 7;
            g ^= g << 17;
            for s in [Sens::Traite, Sens::Brut] {
                let v = lien.voie(s);
                v.pos.store(if g & 1 == 0 { g } else { g & 0xffff }, Relaxed);
                v.bloc.store((g >> 8) as u32, Relaxed);
                v.frequence.store([48_000, 44_100, 0, u32::MAX, 768_000, 8_000][(g % 6) as usize], Relaxed);
                v.data[(g % 60_000) as usize].store((g >> 20) as u32, Relaxed);
            }
            lec.lire(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 100.0));
            assert!(brut.prendre(480).is_none_or(|b| b.iter().all(|x| x.is_finite())));
        }
    }

    #[test]
    fn une_seule_fenetre_ecrit() {
        let (lien, p) = essai("verrou");
        let a = Emetteur::exclusif(lien, 48_000).unwrap();
        assert!(Emetteur::exclusif(Lien::ouvrir(&p).unwrap(), 48_000).is_err());
        drop(a);
        assert!(Emetteur::exclusif(Lien::ouvrir(&p).unwrap(), 48_000).is_ok());
    }

    #[test]
    fn fichier_trop_court_refuse() {
        let (_lien, p) = essai("court");
        let q = p.with_file_name("court.lien");
        std::fs::write(&q, b"abc").unwrap();
        assert!(Lien::ouvrir(&q).is_err());
    }

    #[test]
    fn micro_brut_rendu_a_rack_live() {
        let (lien, _) = essai("brut");
        let e = Emetteur::nouveau(lien.clone(), Sens::Brut, 48_000);
        let mut b = RetourBrut::nouveau(lien, 48_000);
        e.ecrire(&[0.1, 0.2], &[0.3, 0.4], false);
        assert_eq!(b.prendre(2), Some(&[0.1, 0.3, 0.2, 0.4][..]));
        assert_eq!(b.prendre(480), Some(&[][..]), "module en retard : on attend");
        for _ in 0..40 {
            b.prendre(480);
        }
        assert_eq!(b.prendre(480), None, "module absent : le micro capté est déjà brut");
        e.ecrire(&[0.5], &[0.5], false);
        assert_eq!(b.prendre(480), Some(&[0.5, 0.5][..]));
    }
}
