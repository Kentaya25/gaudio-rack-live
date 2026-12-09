//! Entrée MIDI : un « Program Change » n rappelle le snapshot n+1.

use std::sync::mpsc::Sender;

pub struct MidiIn {
    _conn: midir::MidiInputConnection<()>,
    pub port_name: String,
}

pub fn list_ports() -> Vec<String> {
    let Ok(m) = midir::MidiInput::new("RackLive-list") else { return vec![] };
    m.ports().iter().filter_map(|p| m.port_name(p).ok()).collect()
}

pub fn connect(name: &str, tx: Sender<u8>, wake: impl Fn() + Send + 'static) -> anyhow::Result<MidiIn> {
    let m = midir::MidiInput::new("Gaudio Rack Live")?;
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
                if msg.len() >= 2 && (msg[0] & 0xF0) == 0xC0 {
                    let _ = tx.send(msg[1]);
                    wake();
                }
            },
            (),
        )
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(MidiIn { _conn: conn, port_name: name.to_string() })
}
