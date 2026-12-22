//! Hébergement VST3 : chargement des modules, objets côté hôte, instances de plugins.

#[cfg(target_os = "macos")]
mod bundle;
#[cfg(test)]
pub mod essai;
pub mod garde;
pub mod host_objects;
pub mod module;
pub mod plugin;
pub mod scan;

use std::ffi::c_char;
use vst3::Steinberg::TUID;

/// Catégorie VST3 des effets/instruments audio.
pub const AUDIO_MODULE_CLASS: &str = "Audio Module Class";

pub fn char8_to_string(a: &[c_char]) -> String {
    let bytes: Vec<u8> = a.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).trim().to_string()
}

pub fn copy_to_tchar(src: &str, dst: &mut [u16]) {
    let mut n = 0;
    for (s, d) in src.encode_utf16().zip(dst.iter_mut()) {
        *d = s;
        n += 1;
    }
    if n < dst.len() {
        dst[n] = 0;
    } else if let Some(last) = dst.last_mut() {
        *last = 0;
    }
}

pub fn tuid_to_hex(t: &TUID) -> String {
    t.iter().map(|b| format!("{:02X}", *b as u8)).collect()
}

pub fn hex_to_tuid(s: &str) -> Option<TUID> {
    if s.len() != 32 {
        return None;
    }
    let mut out: TUID = [0; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()? as i8;
    }
    Some(out)
}

pub fn guid_eq(a: *const TUID, b: &[u8; 16]) -> bool {
    if a.is_null() {
        return false;
    }
    let a = unsafe { &*a };
    a.iter().zip(b.iter()).all(|(x, y)| *x as u8 == *y)
}

/// Même identifiant avec l'ordre des octets « GUID Windows » (champs 1 à 3 inversés).
/// moduleinfo.json peut écrire les identifiants dans l'un ou l'autre ordre.
pub fn com_swapped(t: &TUID) -> TUID {
    let mut o = *t;
    o[..4].reverse();
    o[4..6].reverse();
    o[6..8].reverse();
    o
}
