//! Balistique des vu-mètres, commune à toutes les pages.

use super::App;
use crate::engine;
use crate::ui::widgets::MeterState;

impl App {
    // -----------------------------------------------------------------------
    // Ligne de messages
    // -----------------------------------------------------------------------
    /// Met à jour la balistique des quatre vu-mètres principaux.
    pub(super) fn feed_meters(&mut self) {
        let m = &self.rack.engine.meters;
        let now = [
            engine::take_peak(&m.in_l),
            engine::take_peak(&m.in_r),
            engine::take_peak(&m.out_l),
            engine::take_peak(&m.out_r),
        ];
        for (st, v) in self.meter_states.iter_mut().zip(now) {
            st.feed(v);
        }
        // Chaque rack : entrée G/D, sortie G/D.
        let ids: Vec<u64> = self.rack.chains.iter().map(|c| c.id).collect();
        self.rack_meters.retain(|id, _| ids.contains(id));
        for ch in &self.rack.chains {
            let c = &ch.controls;
            let now = [engine::take_peak(&c.in_l), engine::take_peak(&c.in_r), engine::take_peak(&c.out_l), engine::take_peak(&c.out_r)];
            let st = self.rack_meters.entry(ch.id).or_default();
            for (s, v) in st.iter_mut().zip(now) {
                s.feed(v);
            }
        }
        // Chaque plugin, et chaque canal d'entrée de la carte (crêtes lues par le diagnostic).
        self.plug_meters.retain(|uid, _| self.diag.plug_now.contains_key(uid));
        for (uid, v) in &self.diag.plug_now {
            self.plug_meters.entry(*uid).or_default().feed(*v);
        }
        self.card_in.resize_with(self.diag.ch_now.len(), MeterState::default);
        for (s, v) in self.card_in.iter_mut().zip(&self.diag.ch_now) {
            s.feed(*v);
        }
    }
}

