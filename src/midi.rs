//! Entrée MIDI : les messages reçus sont transmis à l'interface, qui les
//! interprète (Program Change, commandes apprises : voir `control`).

use std::sync::mpsc::Sender;

pub struct MidiIn {
    _conn: midir::MidiInputConnection<()>,
    pub port_name: String,
}

pub fn list_ports() -> Vec<String> {
    let Ok(m) = midir::MidiInput::new("RackLive-list") else { return vec![] };
    m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect()
}

pub fn connect(name: &str, tx: Sender<[u8; 3]>, wake: impl Fn() + Send + 'static) -> anyhow::Result<MidiIn> {
    let mut m = midir::MidiInput::new("Gaudio Rack Live")?;
    // Horloge, sensing et SysEx ne servent à rien ici : on ne les reçoit pas.
    m.ignore(midir::Ignore::All);
    let port = m
        .ports()
        .into_iter()
        .find(|p| m.port_name(p).ok().as_deref() == Some(name))
        .ok_or_else(|| anyhow::anyhow!("port MIDI « {name} » introuvable"))?;
    let conn = m
        .connect(
            &port,
            "racklive-in",
            move |_, msg, _| {
                // Seuls les messages de canal nous intéressent (notes, CC, Program Change).
                if matches!(msg.first(), Some(s) if (0x80..0xF0).contains(s)) {
                    let mut b = [0u8; 3];
                    for (d, s) in b.iter_mut().zip(msg) {
                        *d = *s;
                    }
                    let _ = tx.send(b);
                    wake();
                }
            },
            (),
        )
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(MidiIn { _conn: conn, port_name: name.to_string() })
}
