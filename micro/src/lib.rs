//! Sortie « Micro Windows » de Gaudio Rack Live.
//!
//! Cette bibliothèque sert deux fois :
//! - compilée en DLL, c'est le module que Windows charge sur l'entrée choisie ([`apo`]) ;
//! - liée à Rack Live, elle fournit la liaison audio ([`lien`]) et l'installation ([`installation`]).

//!
//! Ailleurs que sous Windows, seule la liaison audio existe : il n'y a rien à installer.

#[cfg(windows)]
pub mod apo;
#[cfg(windows)]
mod classe;
mod commun;
#[cfg(windows)]
pub mod installation;
#[cfg(not(windows))]
#[path = "installation_absente.rs"]
pub mod installation;
#[cfg(windows)]
mod journal;
pub mod lien;
#[cfg(windows)]
mod registre;

#[cfg(windows)]
use classe::*;

/// Les essais qui changent des variables d'environnement ou le registre passent un par un.
#[cfg(all(test, windows))]
pub(crate) static UN_PAR_UN: std::sync::Mutex<()> = std::sync::Mutex::new(());

use std::fmt;

/// Classe COM du module.
pub const CLSID_MODULE: Guid = Guid::from_u128(0x6E4C1B92_83DF_4A67_9D15_C27A50E8F341);

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

impl Guid {
    pub const fn from_u128(v: u128) -> Self {
        Guid {
            data1: (v >> 96) as u32,
            data2: ((v >> 80) & 0xffff) as u16,
            data3: ((v >> 64) & 0xffff) as u16,
            data4: (v as u64).to_be_bytes(),
        }
    }

    /// Accepte `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` avec ou sans accolades.
    pub fn parse(s: &str) -> Option<Self> {
        let hex: String = s.trim().trim_start_matches('{').trim_end_matches('}').chars().filter(|c| *c != '-').collect();
        if hex.len() != 32 {
            return None;
        }
        u128::from_str_radix(&hex, 16).ok().map(Self::from_u128)
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let d = &self.data4;
        write!(
            f,
            "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
            self.data1, self.data2, self.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
        )
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
