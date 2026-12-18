//! Section ray inspection. Recompute contributions from the same launches
//! used for drawing, so edits cannot leave an old path over a new apparatus.
use super::{
    V,
    imaging::plots::{AQUA, Chart, GOLD},
    light::{Settings, Stokes},
    trace::{self, Segment},
    view,
};
use egui::{Align2, Color32, FontId, Pos2, Sense, Shape, Ui, vec2};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Default)]
pub(super) struct Target {
    pub point: V,
    pub part: Option<usize>,
}

pub(super) struct Sample {
    distance: f64,
    nm: f64,
    segment: Segment,
    fraction: f64,
    pub path: Vec<(V, V)>,
}
impl Sample {
    fn caption(&self) -> String {
        let (s, length) = self.segment.at(self.fraction);
        format!("{:.1} nm · I {:.5} · OPL {:.4} mm", self.nm, s.i, length)
    }

    pub fn hover(&self, ui: &mut Ui) {
        ui.label(self.caption());
        state(ui, self.segment.at(self.fraction).0);
        ui.weak("Click to pin this path and inspect its interfaces.");
    }

    fn interface(&self, ui: &mut Ui) {
        let event = match self.segment.interface {
            None => return,
            Some(trace::Interface::Crystal(c)) => return c.inspect(ui, self.segment.at(1.).0),
            Some(trace::Interface::Glass(event)) => event,
        };
        let b = event.boundary;
        let [n1, n2] = b.media;
        let angle = b.cosine.acos().to_degrees();
        let transmitted = event.coefficients.cos_t.map_or_else(
            || "TIR".into(),
            |c| format!("{:.2}°", c.min(1.).acos().to_degrees()),
        );
        ui.separator();
        ui.strong(format!("Interface · {n1:.4} → {n2:.4}"));
        ui.label(format!("Incidence {angle:.2}° · Exit {transmitted}"));
        let critical = if n1 > n2 {
            format!("{:.2}°", (n2 / n1).asin().to_degrees())
        } else {
            "none".into()
        };
        ui.label(format!(
            "Bare Brewster {:.2}° · Critical {critical}",
            (n2 / n1).atan().to_degrees()
        ));
        let curves: Vec<_> = (0..=180)
            .map(|i| {
                let c = (i as f64 * 0.5).to_radians().cos();
                b.film.amplitudes(b.media, c, b.nm)
            })
            .collect();
        let series = |k: usize, reflect: bool| {
            curves
                .iter()
                .map(|c| {
                    let coeff = if reflect { c.r } else { c.t };
                    coeff[k].norm_sqr() * 100.
                })
                .collect()
        };
        Chart {
            title: "Fresnel power %",
            x: "incidence °",
            range: [0., 90.],
            cursor: Some(angle),
            lines: vec![
                (AQUA, "Rs", series(0, true)),
                (GOLD, "Rp", series(1, true)),
                (Color32::from_rgb(110, 160, 245), "Ts", series(0, false)),
                (Color32::from_rgb(221, 126, 180), "Tp", series(1, false)),
            ],
        }
        .draw(ui, 172.);
        for (name, coeff) in [("r", event.coefficients.r), ("t", event.coefficients.t)] {
            ui.monospace(format!(
                "{name}s {:+.3}{:+.3}i  {name}p {:+.3}{:+.3}i",
                coeff[0].re, coeff[0].im, coeff[1].re, coeff[1].im
            ));
        }
        ui.weak("Flux-normalized complex amplitudes");
        for (name, light) in [
            ("Incident", Some(self.segment.at(1.).0)),
            ("Reflected", Some(event.reflected.light)),
            ("Transmitted", event.transmitted.map(|o| o.light)),
        ] {
            if let Some(s) = light {
                ui.label(format!("{name} · I {:.5}", s.i));
                ui.monospace(format!("Q {:+.4} U {:+.4} V {:+.4}", s.q, s.u, s.v));
            }
        }
    }
}

pub(super) struct Scan {
    target: Option<Target>,
    radius: f64,
    chain: Vec<Segment>,
    samples: Vec<Sample>,
    pub pruned: usize,
}

impl Scan {
    pub fn new(target: Option<Target>, scale: f64) -> Self {
        Self {
            target,
            radius: 7. / scale,
            chain: vec![],
            samples: vec![],
            pruned: 0,
        }
    }

    pub fn trace(
        &mut self,
        scene: &[super::Part],
        path: trace::Path,
        nm: f64,
        mut paint: impl FnMut(V, V, f64),
    ) {
        self.chain.clear();
        self.pruned += trace::walk(
            scene,
            path,
            nm,
            |s| {
                paint(s.a, s.b, s.light.i);
                if let Some(target) = self.target {
                    self.consider(target, s, nm);
                    self.chain.push(s);
                }
            },
            |_, _| {},
        );
    }

    fn consider(&mut self, target: Target, segment: Segment, nm: f64) {
        let d = segment.b - segment.a;
        let fraction = if let Some(i) = target.part {
            if segment.hit != Some(i) {
                return;
            }
            1.
        } else {
            ((target.point - segment.a).dot(&d) / d.norm_squared().max(1e-20)).clamp(0., 1.)
        };
        let at = segment.a + d * fraction;
        let distance = (target.point - at).norm();
        if target.part.is_none() && distance > self.radius {
            return;
        }
        let index = self
            .samples
            .partition_point(|sample| sample.distance <= distance);
        if index >= 16 {
            return;
        }
        let mut path = vec![(segment.a, at)];
        let mut prev = segment.parent;
        while let Some(i) = prev {
            let s = self.chain[i];
            path.push((s.a, s.b));
            prev = s.parent;
        }
        self.samples.insert(
            index,
            Sample {
                distance,
                nm,
                segment,
                fraction,
                path,
            },
        );
        self.samples.truncate(16);
    }

    pub fn best(&self) -> Option<&Sample> {
        self.samples.first()
    }
}

#[derive(Default)]
pub(super) struct Inspector {
    pub target: Option<Target>,
    choice: usize,
    samples: Vec<Sample>,
    pruned: usize,
}

impl Inspector {
    pub fn update(&mut self, target: Option<Target>, scan: Scan, clicked: bool) {
        if clicked {
            self.target = target.filter(|_| !scan.samples.is_empty());
            self.choice = 0;
        }
        self.pruned = scan.pruned;
        if self.target.is_some() {
            self.samples = scan.samples;
            self.choice = self.choice.min(self.samples.len().saturating_sub(1));
        }
    }

    pub fn selected(&self) -> Option<&Sample> {
        self.target.and_then(|_| self.samples.get(self.choice))
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if self.target.is_none() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("Section ray");
            if ui.small_button("Unpin").clicked() {
                self.target = None;
            }
            if self.samples.len() > 1 {
                egui::ComboBox::from_id_salt("ray-choice")
                    .width(132.)
                    .selected_text(format!(
                        "Path {} of {}",
                        self.choice + 1,
                        self.samples.len()
                    ))
                    .show_ui(ui, |ui| {
                        for (i, s) in self.samples.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.choice,
                                i,
                                format!("{} · {}", i + 1, s.caption()),
                            );
                        }
                    })
                    .response
                    .on_hover_text(
                        "Up to 16 nearest contributions at the selected point or surface",
                    );
            }
        });
        let Some(s) = self.selected() else {
            ui.weak("No ray reaches this selection.");
            return;
        };
        ui.label(s.caption());
        let (light, opl) = s.segment.at(s.fraction);
        let phase = (opl * 1e6 / s.nm).rem_euclid(1.) * TAU;
        ui.weak(format!(
            "Propagation phase {phase:.3} rad mod 2π · no absolute source phase"
        ));
        let dir = (s.segment.b - s.segment.a).normalize();
        ui.monospace(format!("S +Z   P ({:+.3}, {:+.3}, 0)", dir.y, -dir.x));
        state(ui, light);
        graphics(ui, light, None);
        if self.pruned > 0 {
            ui.weak(format!("{} paths pruned across the drawing.", self.pruned));
        }
        s.interface(ui);
        ui.separator();
    }
}

pub(super) fn state(ui: &mut Ui, s: Stokes) {
    ui.monospace(format!(
        "I {:.5}  Q {:+.5}\nU {:+.5} V {:+.5}",
        s.i, s.q, s.u, s.v
    ));
    let i = s.i.max(1e-20);
    ui.label(format!(
        "DoP {:.2}% · Linear {:.2}% · V/I {:+.2}%",
        100. * s.polarized_fraction(),
        100. * s.q.hypot(s.u) / i,
        100. * s.v / i
    ));
    let (a, e) = s.angles();
    let orientation = if s.q.hypot(s.u) < 1e-10 * i {
        "undefined".into()
    } else {
        format!("{a:+.2}°")
    };
    if s.polarized_fraction() > 1e-10 {
        ui.label(format!("Axis {orientation} · Ellipticity {e:+.2}°"));
    }
}

impl Stokes {
    pub fn angles(self) -> (f64, f64) {
        (
            0.5 * self.u.atan2(self.q).to_degrees(),
            0.5 * self.v.atan2(self.q.hypot(self.u)).to_degrees(),
        )
    }
}

fn ellipse(ui: &mut Ui, center: Pos2, radius: f32, light: Stokes) {
    let p = ui.painter();
    let ink = ui.visuals().weak_text_color();
    p.hline(center.x - radius..=center.x + radius, center.y, (1., ink));
    p.vline(center.x, center.y - radius..=center.y + radius, (1., ink));
    p.text(
        center + vec2(radius, -3.),
        Align2::RIGHT_BOTTOM,
        "S",
        FontId::monospace(11.),
        ink,
    );
    p.text(
        center + vec2(3., -radius),
        Align2::LEFT_TOP,
        "P",
        FontId::monospace(11.),
        ink,
    );
    if light.polarized_fraction() < 1e-9 {
        return;
    }
    let (a, e) = light.angles();
    let (s, c) = a.to_radians().sin_cos();
    let (v, h) = e.to_radians().sin_cos();
    let at = |t: f64| {
        let (y, x) = t.sin_cos();
        center
            + vec2(
                (c * h * x - s * v * y) as f32,
                -(s * h * x + c * v * y) as f32,
            ) * radius
    };
    p.add(Shape::line(
        (0..=96).map(|i| at(i as f64 * TAU / 96.)).collect(),
        (1.8, GOLD),
    ));
    let dot = at(ui.input(|i| i.time) * 2.);
    p.line_segment([center, dot], (1., GOLD));
    p.circle_filled(dot, 3., GOLD);
    if ui.is_rect_visible(egui::Rect::from_center_size(
        center,
        vec2(2. * radius, 2. * radius),
    )) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    }
}

// The orthographic front/back disks represent the +V and −V hemispheres.
// Radius inside the ball is the degree of polarization.
fn sphere(ui: &Ui, center: Pos2, r: f32, light: Stokes) {
    let p = ui.painter();
    let ink = ui.visuals().weak_text_color();
    p.circle(center, r, view::plot_bg(ui), (1., ink));
    for t in [0., 0.5] {
        p.add(Shape::ellipse_stroke(
            center,
            vec2(r, r * t),
            (1., view::plot_grid(ui)),
        ));
        p.add(Shape::ellipse_stroke(
            center,
            vec2(r * t, r),
            (1., view::plot_grid(ui)),
        ));
    }
    for (label, offset) in [
        ("+Q", vec2(1., 0.)),
        ("+U", vec2(0., -1.)),
        ("−Q", vec2(-1., 0.)),
        ("−U", vec2(0., 1.)),
    ] {
        p.text(
            center + offset * r,
            Align2::CENTER_CENTER,
            label,
            FontId::monospace(11.),
            ink,
        );
    }
    let i = light.i.max(1e-20);
    let point = center + vec2((light.q / i) as f32, -(light.u / i) as f32) * r;
    p.line_segment([center, point], (2., AQUA));
    p.circle(
        point,
        4.,
        if light.v < 0. {
            view::plot_bg(ui)
        } else {
            AQUA
        },
        (1.5, AQUA),
    );
    p.text(
        center + vec2(0., r * 0.62),
        Align2::CENTER_CENTER,
        format!("V {:+.2}", light.v / i),
        FontId::monospace(11.),
        ink,
    );
}

fn set_sphere_point(settings: &mut Settings, q: f64, u: f64, negative: bool) {
    let radial = q.hypot(u).min(1.);
    settings.axis = 0.5 * u.atan2(q).to_degrees();
    settings.ellipticity = 0.5 * radial.acos().to_degrees() * if negative { -1. } else { 1. };
    if settings.degree < 1e-9 {
        settings.degree = 1.;
    }
}

pub(super) fn graphics(ui: &mut Ui, light: Stokes, source: Option<&mut Settings>) {
    let width = ui.available_width().clamp(100., 340.);
    let r = (width * 0.21).min(64.);
    let sense = if source.is_some() {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, 2. * r + 28.), sense);
    let left = rect.min + vec2(width * 0.25, r + 10.);
    let right = rect.min + vec2(width * 0.75, r + 10.);
    ellipse(ui, left, r, light);
    sphere(ui, right, r, light);
    let p = ui.painter();
    for (center, label) in [(left, "Polarized field"), (right, "Poincaré · Q,U")] {
        p.text(
            center + vec2(0., r + 8.),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(11.),
            ui.visuals().text_color(),
        );
    }
    if let Some(settings) = source {
        if (response.clicked() || response.dragged())
            && let Some(pos) = response.interact_pointer_pos()
            && pos.x > rect.center().x
        {
            let pt = (pos - right) / r;
            set_sphere_point(
                settings,
                pt.x as f64,
                -pt.y as f64,
                ui.input(|i| i.modifiers.shift),
            );
        }
        response.on_hover_text("Drag Q,U to set the source axis and ellipticity. Shift selects −V. Set the degree with the slider.");
    }
}
