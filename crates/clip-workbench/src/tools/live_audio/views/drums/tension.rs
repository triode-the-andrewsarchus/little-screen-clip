//! A tuning guide for the simulated kit, never a breaking-load rating.
//! See docs/audio/drums-dev.md for the reference tunings and assumptions.
use super::*;

const GREEN: Color32 = Color32::from_rgb(76, 203, 134);
const AMBER: Color32 = Color32::from_rgb(250, 196, 76);
const RED: Color32 = Color32::from_rgb(236, 99, 83);

#[derive(Clone, Copy)]
pub(super) struct Guide {
    low: f32,
    typical: f32,
    extreme: f32,
}
impl Guide {
    pub fn new(p: &Piece, id: usize, side: usize) -> Self {
        let id = kind(id);
        let bottom = side == 1;
        // Diameters in inches times lug Hz. Interpolate by constant
        // membrane wave speed, with separate targets for each head.
        let (low, high) = match (id, bottom) {
            (KICK, false) => (920., 1710.),
            (KICK, true) => (1250., 2200.),
            (SNARE, false) => (2500., 4984.),
            (SNARE, true) => (3500., 5600.),
            (TIMP, _) => (1750., 4890.),
            (TAIKO, _) => (1250., 3400.),
            (ROTO, _) => (1180., 3150.),
            _ => (1360., 3130.),
        };
        // Equivalent hoop load per lug scales with areal density,
        // frequency squared and diameter cubed. Use the modeled shell
        // family as a *relative* hardware allowance. Real ply thickness,
        // edges and hoop ratings cannot be inferred from the species.
        let allowance = match (id, p.material) {
            (TIMP | ROTO | TAIKO, _) => 1.,
            (_, 4 | 5) => 1.15,
            _ => 1.,
        };
        let nominal_lugs = match id {
            KICK | SNARE => 10.,
            TIMP | TAIKO => 12.,
            _ => 8.,
        };
        let diameter = match id {
            KICK => 22.,
            SNARE => 14.,
            TIMP => 26.,
            TAIKO => 19.,
            ROTO => 8.,
            _ => 13.,
        };
        let reference = if id == SNARE && bottom {
            0.3
        } else if id == KICK && !bottom {
            1.4
        } else {
            1.
        };
        let load = (allowance
            * (p.lugs as f32 / nominal_lugs)
            * (diameter / p.size)
            * (reference / p.relative_mass(id, side)))
        .sqrt();
        let target = high / p.size;
        let mut typical = target * load.clamp(0.6, 1.0);
        let mut extreme = target * (load * 1.43).clamp(0.86, 1.55);
        if id != TAIKO && p.heads[side] == 4 {
            typical = typical.min(5400. / p.size).min(385.);
            extreme = extreme.min(5600. / p.size).min(400.);
        }
        Self {
            low: (low / p.size).min(0.8 * typical),
            typical,
            extreme,
        }
    }
    pub(super) fn extreme_at(self, hz: f32) -> bool {
        hz > self.extreme
    }
    fn zone(self, hz: f32) -> (&'static str, Color32) {
        if self.extreme_at(hz) {
            ("Extreme", RED)
        } else if hz > self.typical {
            ("High", AMBER)
        } else if hz < self.low {
            ("Loose", AMBER)
        } else {
            ("Typical", GREEN)
        }
    }
    fn tooltip(self) -> String {
        format!(
            "Estimated tuning range {:.0}–{:.0} Hz · extreme above {:.0} Hz. Based on diameter, film mass, lugs and assumed hardware. Not a safety rating. Check the actual drum and head specifications.",
            self.low, self.typical, self.extreme
        )
    }
    pub fn rail(
        ui: &mut Ui,
        [min, max]: [f32; 2],
        ticks: [f32; 3],
        draw: impl FnOnce(&mut Ui) -> egui::Response,
    ) -> egui::Response {
        let rail = ui.painter().add(egui::Shape::Noop);
        let width = ui.spacing().slider_width;
        let response = ui
            .scope(|ui| {
                ui.visuals_mut().widgets.inactive.bg_fill = Color32::TRANSPARENT;
                draw(ui)
            })
            .inner;
        let rect = response.rect;
        let pad = rect.height() / 2.5;
        let x =
            |t: f32| egui::remap_clamp(t, min..=max, rect.left() + pad..=rect.left() + width - pad);
        let mut shapes = Vec::new();
        let mut left = x(min);
        let y = rect.center().y;
        for (right, color) in [x(ticks[0]), x(ticks[1]), x(ticks[2]), x(max)]
            .into_iter()
            .zip([AMBER, GREEN, AMBER, RED])
        {
            if right > left {
                shapes.push(egui::Shape::hline(
                    left..=right,
                    y,
                    (6., trace_color(ui, color)),
                ));
            }
            left = right;
        }
        for tick in ticks.into_iter().filter(|v| *v > min && *v < max) {
            shapes.push(egui::Shape::vline(
                x(tick),
                y - 7.0..=y + 7.,
                (1.5, ui.visuals().text_color()),
            ));
        }
        ui.painter().set(rail, egui::Shape::Vec(shapes));
        response
    }
    pub fn lug(self, ui: &mut Ui, p: &mut Piece, side: usize, n: usize) {
        let ticks =
            [self.low, self.typical, self.extreme].map(|hz| 1200. * (hz / p.edge[side]).log2());
        Self::rail(ui, [-300., 300.], ticks, |ui| {
            value_slider(ui, "-300 cents", &mut p.offsets[side][n], 0, |v| {
                egui::Slider::new(v, -300..=300)
                    .suffix(" cents")
                    .handle_shape(egui::style::HandleShape::Circle)
                    .trailing_fill(false)
            })
        })
        .on_hover_text(self.tooltip());
    }
}
pub fn target(ui: &mut Ui, p: &mut Piece, base: &Piece, id: usize, side: usize) {
    let guide = Guide::new(p, id, side);
    let factor = (0..p.lugs)
        .map(|n| p.tap(side, n) / p.edge[side])
        .fold(0., f32::max);
    let ticks = [guide.low, guide.typical, guide.extreme].map(|hz| hz / factor);
    let label = if id == TIMP || id == ROTO {
        "Pitch"
    } else {
        "Lug target"
    };
    controls::guided(
        ui,
        label,
        &mut p.edge[side],
        35.0..=600.,
        base.edge[side],
        " Hz",
        ticks,
    )
    .on_hover_text(guide.tooltip());
    let (label, ink) = guide.zone(p.edge[side] * factor);
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(trace_color(ui, ink), label)
            .on_hover_text(guide.tooltip());
        let info = format!(
            "≈ {:.0}–{:.0} Hz  ·  {:.0} N/m",
            ticks[0],
            ticks[1],
            p.tension(id, side)
        );
        ui.weak(info).on_hover_text(
            "Estimated target range accounts for the highest lug. N/m is mean membrane tension.",
        );
    });
}

#[test]
fn taiko_hide_changes_load_without_moving_the_opposite_target() {
    let mut p = Kit::default().pieces[TAIKO];
    let standard = p.tension(TAIKO, 0);
    let pitch = p.pitch(TAIKO);
    let bottom = p.tension(TAIKO, 1);
    let guide = Guide::new(&p, TAIKO, 0);
    p.heads[0] = 2;
    assert!(Guide::new(&p, TAIKO, 0).typical < guide.typical);
    for material in 0..5 {
        p.heads[0] = material;
        let ratio = p.tension(TAIKO, 0) / standard;
        assert!((ratio - p.head_mass(TAIKO, 0) / 4.).abs() < 1e-5);
        assert_eq!(p.tension(TAIKO, 1), bottom);
        assert_eq!(p.pitch(TAIKO), pitch);
    }
}

#[test]
fn tuning_guide_responds_to_head_and_hardware() {
    let mut p = Kit::default().pieces[SNARE];
    let guide = Guide::new(&p, SNARE, 1);
    assert_eq!(guide.zone(401.).0, "Extreme");
    assert_eq!(guide.zone(380.).0, "Typical");
    let metal = Guide::new(&p, SNARE, 0);
    p.material = 0;
    assert!(Guide::new(&p, SNARE, 0).extreme < metal.extreme);
    p.heads[0] = 2;
    let thick = Guide::new(&p, SNARE, 0);
    assert!(thick.typical < metal.typical);
    p.size += 2.;
    assert!(Guide::new(&p, SNARE, 0).typical < thick.typical);
}
