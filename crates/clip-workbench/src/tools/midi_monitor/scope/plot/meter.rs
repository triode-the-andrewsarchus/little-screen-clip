//! The Controllers page shows each control's position and recent movement.
//! It uses the same samples, channel grouping and freeze time as Graphs.
use super::*;

impl Kind {
    pub(in crate::tools::midi_monitor::scope) fn matches_control(self, query: &str) -> bool {
        if matches!(self, Self::Keys | Self::Velocity | Self::Clock) {
            return false;
        }
        if query.is_empty() {
            return true;
        }
        if let Ok(id) = query.parse::<u16>() {
            return match self {
                Self::Cc(n) => id == u16::from(n),
                Self::Slide => id == 74,
                Self::Parameter(_, n) => id == n,
                Self::Pair(n) => id == u16::from(n) || id == u16::from(n + 32),
                _ => false,
            };
        }
        let name = self.name().to_lowercase().replace(' ', "");
        if query.starts_with("rpn") || query.starts_with("nrpn") {
            return name.starts_with(query);
        }
        name.contains(query)
    }
}

impl Graph<'_> {
    pub(in crate::tools::midi_monitor::scope) fn meter(&self, ui: &mut Ui) -> Response {
        let (outer, response) = self.row(ui, 32.);
        if !ui.is_rect_visible(outer) {
            return response;
        }
        let p = ui.painter_at(outer);
        let r = plot_rect(outer, true).shrink2(vec2(4., 0.));
        self.caption(&p, outer.shrink2(vec2(9., 5.)), r, None);
        let (lo, hi) = self.lane.kind.range();
        let x = |v: f32| egui::remap_clamp(v, lo..=hi, r.x_range());
        let track = r.center().y - 2.;
        p.hline(r.x_range(), track, (5., self.inks.grid));
        for i in 0..=4 {
            let tick = egui::lerp(r.x_range(), i as f32 / 4.);
            p.vline(tick, track - 5. ..=track + 5., (1., self.inks.dim));
        }
        let mut travel = egui::Rangef::NOTHING;
        for (index, lane) in self.members().enumerate() {
            let Some((_, value)) = self.at(lane, self.window.end) else {
                continue;
            };
            for (_, v) in self.samples(lane) {
                travel = travel.union(egui::Rangef::point(x(v)));
            }
            let ink = self.voice_color(lane.ch.unwrap_or_default());
            let y = if self.peers.is_empty() {
                let a = x(0.);
                let b = x(value);
                p.hline(a.min(b)..=a.max(b), track, (5., ink.gamma_multiply(0.72)));
                track
            } else {
                track - 6. + 12. * index as f32 / self.peers.len() as f32
            };
            p.circle(pos2(x(value), y), 4., ink, Stroke::new(1., self.inks.bg));
        }
        if travel.span() > 1. {
            p.hline(travel, track + 12., (2., self.inks.trace(self.lane.kind)));
        }
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_ui(|ui| {
                self.details(ui, self.window.end);
                ui.weak("Click to open the history in Graphs");
            })
    }
}

#[test]
fn search_can_isolate_a_number_and_still_find_both_halves_of_a_pair() {
    assert!(!Kind::Keys.matches_control(""));
    assert!(!Kind::Clock.matches_control(""));
    assert!(Kind::Slide.matches_control("cc74"));
    assert!(Kind::Slide.matches_control("74"));
    assert!(Kind::Parameter(true, 55).matches_control("nrpn"));
    assert!(!Kind::Cc(98).matches_control("nrpn"));
    assert!(!Kind::Parameter(true, 55).matches_control("rpn"));
    assert!(Kind::Parameter(false, 6).matches_control("rpn6"));
    assert!(Kind::Pair(4).matches_control("36"));
    assert!(Kind::Pair(4).matches_control("4"));
    assert!(!Kind::Cc(44).matches_control("4"));
    assert!(Kind::Program.matches_control("program"));
}
