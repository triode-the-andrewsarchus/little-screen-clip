//! Editable starting points. No brand-specific measurements are implied.
use super::*;

pub struct Design {
    pub label: &'static str,
    style: usize,
    pub diameter: f32,
    gauge: f32,
    alloy: usize,
    holes: usize,
    // Bell, taper, bow, hammering, lathe depth, flange, clamp and hat mass ratio.
    shape: [f32; 8],
    seat: usize,
}

impl Design {
    pub fn apply(&self, p: &mut Piece) {
        let [bell, taper, bow, hammer, grooves, lip, mount, bottom_ratio] = self.shape;
        p.variant = self.style;
        p.plate = Plate {
            bell,
            taper,
            bow,
            hammer,
            grooves,
            lip,
            mount,
            bottom_ratio,
            seat: self.seat,
            tilt_deg: p.plate.tilt_deg,
        };
        p.size = self.diameter;
        p.thickness = self.gauge;
        p.material = self.alloy;
        p.holes = self.holes;
    }
}
const fn design(
    label: &'static str,
    style: usize,
    diameter: f32,
    gauge: f32,
    alloy: usize,
    holes: usize,
    shape: [f32; 8],
) -> Design {
    Design {
        label,
        style,
        diameter,
        gauge,
        alloy,
        holes,
        shape,
        seat: 0,
    }
}

pub const HATS: [Design; 7] = [
    design(
        "Tight studio pair",
        0,
        14.,
        1.12,
        0,
        0,
        [0.19, 0.14, 0.42, 0.3, 0.55, 0., 0.35, 1.24],
    ),
    design(
        "Small bright chick",
        4,
        12.,
        1.26,
        1,
        0,
        [0.24, 0.13, 0.64, 0.1, 0.83, 0., 0.3, 1.42],
    ),
    Design {
        seat: 1,
        ..design(
            "Vented studio pair",
            0,
            14.,
            1.23,
            0,
            0,
            [0.2, 0.14, 0.45, 0.25, 0.58, 0., 0.38, 1.44],
        )
    },
    Design {
        seat: 2,
        ..design(
            "Rippled bottom",
            4,
            15.,
            1.04,
            1,
            0,
            [0.21, 0.22, 0.48, 0.38, 0.78, 0., 0.28, 1.26],
        )
    },
    design(
        "Loose dark pair",
        3,
        16.,
        0.94,
        0,
        0,
        [0.18, 0.34, 0.24, 0.83, 0.18, 0., 0.16, 1.15],
    ),
    design(
        "Cutout stack",
        3,
        14.,
        0.85,
        1,
        3,
        [0.22, 0.32, 0.38, 0.64, 0.53, 0.1, 0.65, 0.85],
    ),
    design(
        "Low volume pair",
        1,
        14.,
        0.81,
        3,
        4,
        [0.14, 0.1, 0.29, 0.15, 0.15, 0., 0.7, 1.1],
    ),
];
pub const RIDES: [Design; 6] = [
    design(
        "Medium articulate",
        0,
        20.,
        1.42,
        0,
        0,
        [0.24, 0.2, 0.45, 0.35, 0.60, 0., 0.3, 1.],
    ),
    design(
        "Dry flat ride",
        1,
        20.,
        1.38,
        0,
        0,
        [0., 0.1, 0.1, 0.76, 0.11, 0., 0.67, 1.],
    ),
    design(
        "Heavy bell",
        2,
        22.,
        2.16,
        1,
        0,
        [0.37, 0.12, 0.72, 0.12, 0.77, 0., 0.4, 1.],
    ),
    design(
        "Smoky wash",
        3,
        22.,
        1.20,
        0,
        0,
        [0.19, 0.35, 0.32, 0.91, 0.23, 0., 0.12, 1.],
    ),
    design(
        "Thin crash ride",
        0,
        21.,
        1.06,
        0,
        0,
        [0.23, 0.44, 0.34, 0.45, 0.59, 0., 0.16, 1.],
    ),
    design(
        "Bright cutting ride",
        4,
        19.,
        1.7,
        1,
        0,
        [0.28, 0.14, 0.67, 0.18, 0.91, 0., 0.25, 1.],
    ),
];
pub const CRASHES: [Design; 5] = [
    design(
        "Paper thin",
        0,
        15.,
        0.72,
        0,
        0,
        [0.19, 0.51, 0.32, 0.38, 0.72, 0., 0.22, 1.],
    ),
    design(
        "Dark hammered",
        3,
        19.,
        1.04,
        0,
        0,
        [0.18, 0.36, 0.38, 0.92, 0.23, 0., 0.25, 1.],
    ),
    design(
        "Bright projection",
        4,
        17.,
        1.14,
        1,
        0,
        [0.24, 0.23, 0.62, 0.21, 0.87, 0., 0.2, 1.],
    ),
    design(
        "Trash cut",
        3,
        18.,
        0.99,
        0,
        1,
        [0.16, 0.45, 0.33, 0.74, 0.61, 0.11, 0.4, 1.],
    ),
    design(
        "Heavy stage",
        2,
        20.,
        1.44,
        1,
        0,
        [0.26, 0.32, 0.64, 0.31, 0.7, 0., 0.31, 1.],
    ),
];
pub const CHINAS: [Design; 5] = [
    design(
        "Deep folded edge",
        0,
        18.,
        1.03,
        0,
        0,
        [0.16, 0.22, 0.6, 0.76, 0.42, 0.29, 0.34, 1.],
    ),
    design(
        "Small trash",
        3,
        12.,
        0.84,
        2,
        0,
        [0.22, 0.33, 0.63, 0.57, 0.7, 0.18, 0.45, 1.],
    ),
    design(
        "Wide flange",
        3,
        22.,
        1.23,
        0,
        0,
        [0.14, 0.4, 0.48, 0.93, 0.32, 0.37, 0.17, 1.],
    ),
    design(
        "Perforated bite",
        4,
        17.,
        1.01,
        1,
        2,
        [0.2, 0.27, 0.7, 0.46, 0.8, 0.23, 0.45, 1.],
    ),
    design(
        "Swish",
        1,
        20.,
        1.14,
        0,
        0,
        [0.09, 0.31, 0.28, 0.32, 0.45, 0.14, 0.25, 1.],
    ),
];
pub const SPLASHES: [Design; 4] = [
    design(
        "Fast glass",
        4,
        8.,
        0.65,
        1,
        0,
        [0.21, 0.4, 0.61, 0.15, 0.8, 0., 0.26, 1.],
    ),
    design(
        "Dark splash",
        3,
        12.,
        0.77,
        0,
        0,
        [0.17, 0.41, 0.32, 0.8, 0.36, 0., 0.29, 1.],
    ),
    design(
        "Cup bell",
        2,
        9.,
        1.64,
        0,
        0,
        [0.42, 0.04, 0.84, 0.09, 0.81, 0., 0.22, 1.],
    ),
    design(
        "Mini effects",
        0,
        10.,
        0.72,
        2,
        3,
        [0.24, 0.32, 0.48, 0.64, 0.43, 0.13, 0.45, 1.],
    ),
];
pub fn designs(id: usize) -> &'static [Design] {
    match kind(id) {
        HAT => &HATS,
        RIDE => &RIDES,
        CRASH => &CRASHES,
        CHINA => &CHINAS,
        _ => &SPLASHES,
    }
}

pub fn profile(ui: &mut Ui, id: usize, p: &mut Piece, bottom: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 102.), Sense::hover());
    let span = rect.width() * 0.465;
    let base = rect.bottom() - 24.;
    let vertical = 150.;
    let plate = p.plate;
    let paint = ui.painter_at(rect);
    let point = |r: f32| {
        pos2(
            rect.center().x + r * span,
            base - plate.elevation(r.abs()) * vertical,
        )
    };
    let color = trace_color(ui, GOLD);
    let mut last = point(-1.);
    for j in 1..=128 {
        let r = j as f32 / 64. - 1.;
        let next = point(r);
        let thickness = p.thickness * (1. - p.plate.taper * r.abs());
        paint.line_segment([last, next], (1.2 + 2.3 * thickness, color));
        last = next;
    }
    let label = if bottom {
        "Bottom plate"
    } else if id == HAT {
        "Top plate"
    } else {
        "Cross section"
    };
    paint.text(
        rect.left_bottom(),
        Align2::LEFT_BOTTOM,
        label,
        FontId::proportional(12.),
        ui.visuals().weak_text_color(),
    );
    paint.text(
        rect.right_bottom(),
        Align2::RIGHT_BOTTOM,
        format!("Edge  {:.2} mm", p.thickness * (1. - p.plate.taper)),
        FontId::monospace(12.),
        ui.visuals().text_color(),
    );
    for (n, r, name, label) in [
        (
            0,
            plate.bell,
            "Bell",
            "Bell · drag sideways to set diameter",
        ),
        (1, -0.5, "Bow", "Bow · drag vertically to change height"),
        (2, 1., "Lip", "Lip · drag vertically to turn up the edge"),
    ] {
        let center = point(r);
        let handle = ui
            .interact(
                egui::Rect::from_center_size(center, vec2(24., 24.)),
                ui.scope_id().with(("cymbal-profile", n)),
                Sense::drag(),
            )
            .on_hover_cursor(if n == 0 {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::ResizeVertical
            })
            .on_hover_text(label);
        let selected = handle.hovered() || handle.dragged();
        paint.circle_filled(center, 5., plot_bg(ui));
        paint.circle_stroke(
            center,
            if selected { 7. } else { 5. },
            (2., trace_color(ui, AQUA)),
        );
        let (offset, align) = match n {
            0 => (vec2(0., -11.), Align2::CENTER_BOTTOM),
            1 => (vec2(0., -11.), Align2::CENTER_BOTTOM),
            _ => (vec2(-8., -10.), Align2::RIGHT_BOTTOM),
        };
        paint.text(
            center + offset,
            align,
            name,
            FontId::proportional(10.5),
            if selected {
                trace_color(ui, AQUA)
            } else {
                ui.visuals().weak_text_color()
            },
        );
        if let Some(pt) = handle.interact_pointer_pos().filter(|_| handle.dragged()) {
            let lift = (base - pt.y) / vertical;
            match n {
                0 => p.plate.bell = ((pt.x - rect.center().x) / span).clamp(0., 0.45),
                1 => p.plate.bow = (lift / (0.22 * 0.75)).clamp(0., 1.),
                _ => p.plate.lip = (lift / 0.84).clamp(0., 0.4),
            }
        }
    }
}
