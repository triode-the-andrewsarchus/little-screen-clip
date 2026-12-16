//! Small-angle and geometric rays share the same interactive work surface.
mod light;
mod plate;
mod preview;
mod trace;
use super::{CHANNELS, accent, field, value, view};
use Kind::*;
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, vec2};
use trace::{Emission, Kind, Part, V, crossing, index, trace};

pub(super) struct Bench {
    scene: Vec<Part>,
    undo: egui::util::undoer::Undoer<Vec<Part>>,
    selected: usize,
    grab: Option<V>,
    count: usize,
    rgb: bool,
    preview: preview::Preview,
}
impl Default for Bench {
    fn default() -> Self {
        let mut source = Part::new(Source, 20.);
        source.emission = Emission::Photo;
        let mut lens = Part::new(Thin, 160.);
        lens.focal = 70.;
        Self {
            scene: vec![source, lens, Part::new(Plate, 300.)],
            preview: Default::default(),
            undo: Default::default(),
            selected: 1,
            grab: None,
            count: 3,
            rgb: true,
        }
    }
}
impl Bench {
    pub fn use_photo(&mut self) {
        self.scene[0].emission = Emission::Photo;
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Source");
            for (mode, label) in [
                (Emission::Photo, "Photo"),
                (Emission::Collimated, "Collimated"),
                (Emission::Point, "Point"),
            ] {
                ui.selectable_value(&mut self.scene[0].emission, mode, label);
            }
            ui.separator();
            ui.weak("Add");
            for kind in [Thin, Thick, Mirror, Prism, Stop, Plate] {
                if kind == Plate && self.scene.iter().any(|p| p.kind == Plate) {
                    continue;
                }
                let mut part = Part::new(kind, 0.);
                if ui
                    .add_enabled(
                        self.scene.len() < 10 || kind == Plate,
                        egui::Button::new(part.name()),
                    )
                    .clicked()
                {
                    // Aim for a gap on the axis, even if other objects have been moved.
                    let clearance = |x: f64| {
                        self.scene
                            .iter()
                            .map(|p| (x - p.pos.x).abs())
                            .fold(f64::INFINITY, f64::min)
                    };
                    part.pos.x = if kind == Plate {
                        300.
                    } else {
                        (35..=270)
                            .step_by(5)
                            .map(f64::from)
                            .max_by(|a, b| clearance(*a).total_cmp(&clearance(*b)))
                            .unwrap_or(160.)
                    };
                    self.selected = self.scene.len();
                    self.scene.push(part);
                }
            }
            ui.separator();
            crate::tools::history(ui, &mut self.undo, &mut self.scene);
            if ui.button("Reset").clicked() {
                self.scene = Self::default().scene;
                self.selected = 1;
            }
        });
        self.selected = self.selected.min(self.scene.len() - 1);
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        h: f32,
        nm: &mut f64,
        photo: &mut super::photo::Photo,
        item: Option<&crate::ClipItem>,
    ) {
        let top = ui.cursor().top();
        self.toolbar(ui);
        let height = (h - ui.cursor().top() + top).max(300.);
        crate::tools::layout::split(ui, height, 345., |left, right| {
            left.horizontal_wrapped(|ui| {
                for (i, part) in self.scene.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.selected,
                        i,
                        format!("{}  {}", i + 1, part.name()),
                    );
                }
            });
            left.separator();
            properties(
                left,
                &mut self.scene[self.selected],
                if self.rgb { 546.1 } else { *nm },
            );
            if self.selected != 0 && left.button("Remove component").clicked() {
                self.scene.remove(self.selected);
                self.selected -= 1;
            }
            left.separator();
            left.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.rgb, true, "Three colors");
                ui.selectable_value(&mut self.rgb, false, "Single wavelength");
            });
            if self.rgb {
                left.weak("C / e / F · 656 / 546 / 486 nm");
            } else {
                field(left, "Wavelength", nm, 380.0..=780., "nm", 1.);
            }
            left.add(
                egui::Slider::new(&mut self.count, 2..=20)
                    .custom_formatter(|n, _| format!("{}", 2 * n as usize + 1))
                    .custom_parser(|text| text.parse::<usize>().ok().map(|n| (n / 2) as f64))
                    .text("Rays per fan"),
            );
            if self.scene[0].emission == Emission::Photo {
                self.photo_bench(right, height, *nm, photo, item);
            } else {
                self.preview.clear();
                self.canvas(right, (height - 108.).max(230.), *nm);
            }
        });
    }
    fn photo_bench(
        &mut self,
        ui: &mut Ui,
        height: f32,
        nm: f64,
        photo: &mut super::photo::Photo,
        item: Option<&crate::ClipItem>,
    ) {
        let area = ui.available_rect_before_wrap();
        let bottom = ui.cursor().top() + height;
        photo.input.show(ui, item);
        let diagram = ((bottom - ui.cursor().top() - 116.) * 0.5).max(185.);
        self.canvas(ui, diagram, nm);
        if self.scene.iter().any(|p| p.kind == Plate) {
            let space = (bottom - ui.cursor().top() - 33.).max(150.);
            self.preview.show(
                ui,
                &self.scene,
                (!self.rgb).then_some(nm),
                &photo.input,
                space,
            );
        } else {
            self.preview.clear();
            ui.weak("Add a plate to receive the image.");
        }
        if photo.hovering {
            crate::tools::file_input::drop_overlay(
                ui,
                area.intersect(ui.clip_rect()),
                "Drop source photo",
            );
        }
    }
    fn canvas(&mut self, ui: &mut Ui, h: f32, nm: f64) {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        let surface = Surface::new(ui, rect);
        self.drag(&response, &surface);
        let color = accent(ui);
        let neutral = ui.visuals().text_color();
        for (i, part) in self.scene.iter().enumerate() {
            surface.draw_part(*part, if self.selected == i { color } else { neutral });
        }
        let wavelengths = if self.rgb {
            plate::RGB.to_vec()
        } else {
            vec![nm]
        };
        for (k, wavelength) in wavelengths.iter().enumerate() {
            let ray_color = if !self.rgb {
                color
            } else if ui.visuals().dark_mode {
                let [r, g, b, _] = CHANNELS[k].0.to_array();
                Color32::from_rgb_additive(r, g, b)
            } else {
                CHANNELS[k].0
            };
            self.draw_rays(&surface, *wavelength, ray_color);
        }
        let reference = if self.rgb { 546.1 } else { nm };
        self.image(ui, &surface, reference);
        for (i, part) in self.scene.iter().enumerate() {
            let point = surface.map(part.pos);
            let ink = if i == self.selected { color } else { neutral };
            surface
                .paint
                .circle(point, 10., view::plot_bg(ui), (1.5, ink));
            surface.paint.text(
                point,
                Align2::CENTER_CENTER,
                format!("{}", i + 1),
                FontId::monospace(13.),
                ink,
            );
        }
        ui.weak("Drag a component to move it. Grid in mm, +Y down. Keep glass elements separate.");
    }
    fn draw_rays(&self, surface: &Surface, wavelength: f64, color: Color32) {
        let source = self.scene[0];
        let photo = source.emission == Emission::Photo;
        let count = self.count as i32;
        let rows: &[f64] = match (photo, &self.preview.row) {
            (false, _) => &[0.],
            (true, Some(row)) => std::slice::from_ref(row),
            (true, None) => &[-0.9, 0., 0.9],
        };
        for &row in rows {
            let (lo, hi) = fan_slopes(&self.scene, row);
            for i in -count..=count {
                let t = i as f64 / count as f64;
                let ray = if photo {
                    source.photo_ray(row, lo + (hi - lo) * (t + 1.) * 0.5)
                } else {
                    source.launch(t)
                };
                trace::propagate(
                    &self.scene,
                    trace::Path::launch(&source, ray, row, wavelength),
                    wavelength,
                    |a, b, power| {
                        surface.paint.line_segment(
                            [surface.map(a), surface.map(b)],
                            (
                                1.2,
                                color.gamma_multiply(0.53 * power.sqrt().min(1.) as f32),
                            ),
                        );
                    },
                    |_, _| {},
                );
            }
        }
    }
    fn drag(&mut self, r: &egui::Response, s: &Surface) {
        if r.drag_started() || r.clicked() {
            self.grab = None;
            let Some(p) = r
                .ctx
                .input(|i| i.pointer.press_origin())
                .or_else(|| r.interact_pointer_pos())
            else {
                return;
            };
            let at = s.unmap(p);
            let closest = self
                .scene
                .iter()
                .enumerate()
                .map(|(i, part)| {
                    let v = at - part.pos;
                    let y = v.dot(&part.tangent()).abs();
                    let x = v.dot(&part.axis()).abs();
                    let edge = if part.kind == Source && part.emission == Emission::Point {
                        0.
                    } else {
                        part.half
                    };
                    (i, x.hypot((y - edge).max(0.)))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((i, d)) = closest
                && d * s.scale < 19.
            {
                self.selected = i;
                self.grab = Some(self.scene[i].pos - at);
            }
        }
        if let (true, Some(grab), Some(point)) = (r.dragged(), self.grab, r.interact_pointer_pos())
        {
            let p = s.unmap(point) + grab;
            self.scene[self.selected].pos = V::new(p.x.clamp(5., 315.), p.y.clamp(-70., 70.));
        }
    }
    fn image(&mut self, ui: &mut Ui, s: &Surface, nm: f64) {
        // Continue beyond a detector only for the ideal focus readout.
        let optics: Vec<_> = self
            .scene
            .iter()
            .copied()
            .filter(|p| p.kind != Plate)
            .collect();
        let out = |t, lambda| {
            let input = optics[0].launch(t);
            // An untouched ray still intersects other rays at the source.
            // That is not a virtual image or a measure of aberration.
            trace(&optics, input, lambda).filter(|r| r.p != input.p)
        };
        let focus = |t: f64, lambda| crossing(out(-t, lambda)?, out(t, lambda)?);
        let Some((p, back)) = focus(0.01, nm) else {
            ui.strong("No focus · central rays parallel or blocked");
            return;
        };
        let ink = ui.visuals().text_color();
        if s.rect.contains(s.map(p)) {
            s.paint.circle_stroke(s.map(p), 7., (1.5, ink));
            if back {
                for t in [-0.2, 0.2] {
                    if let Some(ray) = out(t, nm) {
                        s.paint.extend(Shape::dashed_line(
                            &[s.map(p), s.map(ray.p)],
                            Stroke::new(1., ink),
                            4.,
                            5.,
                        ));
                    }
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            value(
                ui,
                if back { "Virtual image" } else { "Real image" },
                format!("({:.2}, {:.2}) mm", p.x, p.y),
            );
            if let Some((m, _)) = focus(1., nm) {
                ui.separator();
                value(ui, "Edge − center Δx", format!("{:+.3} mm", m.x - p.x));
            }
            if self.rgb
                && let (Some((r, _)), Some((b, _))) = (focus(0.01, 656.3), focus(0.01, 486.1))
            {
                ui.separator();
                value(ui, "Red − blue Δx", format!("{:+.3} mm", r.x - b.x));
            }
        });
        if optics[0].emission == Emission::Photo {
            self.focus_controls(ui, p, back);
        } else {
            ui.weak(
                "Central-ray intersection. Edge shift measures longitudinal aberration on axis.",
            );
        }
    }

    fn focus_controls(&mut self, ui: &mut Ui, focus: V, virtual_image: bool) {
        let Some(plate) = self.scene.iter_mut().find(|part| part.kind == Plate) else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            let offset = (plate.pos - focus).dot(&plate.axis());
            if !virtual_image {
                value(ui, "Plate offset", format!("{offset:+.2} mm"));
            }
            let reachable =
                !virtual_image && (5.0..=315.).contains(&focus.x) && focus.y.abs() <= 70.;
            if ui
                .add_enabled(reachable, egui::Button::new("Move plate to focus"))
                .clicked()
            {
                plate.pos = focus;
            }
            ui.weak("Each photo column follows the same vertical optics.");
        });
    }
}

// For the diagram, distribute the sample rays over the first pupil. The
// exposure always samples the full cone, including light that misses the pupil.
fn fan_slopes(scene: &[Part], row: f64) -> (f64, f64) {
    let src = scene[0];
    let origin = src.world(0., row * src.half);
    let limit = src.photo_slope();
    let depth = |p: &Part| (p.pos - origin).dot(&src.axis());
    let pupil = scene
        .iter()
        .filter(|p| p.kind != Source && depth(p) > 0.)
        .min_by(|a, b| depth(a).total_cmp(&depth(b)));
    if let Some(p) = pupil {
        let edge = |sign: f64| {
            let v = p.world(0., sign * p.half * 0.99) - origin;
            v.dot(&src.tangent()) / v.dot(&src.axis()).max(1e-6)
        };
        let (a, b) = (edge(-1.), edge(1.));
        let (lo, hi) = (a.min(b).max(-limit), a.max(b).min(limit));
        if lo < hi {
            return (lo, hi);
        }
    }
    (-limit, limit)
}

fn properties(ui: &mut Ui, p: &mut Part, nm: f64) {
    field(ui, "X", &mut p.pos.x, 5.0..=315., "mm", 0.5);
    field(ui, "Y", &mut p.pos.y, -70.0..=70., "mm", 0.5);
    field(ui, "Tilt", &mut p.angle, -180.0..=180., "°", 0.5);
    if p.kind == Source && p.emission == Emission::Photo {
        field(
            ui,
            "Emission half-angle",
            &mut p.half_angle,
            1.0..=75.,
            "°",
            0.1,
        );
    }
    if p.kind == Source && p.emission == Emission::Point {
        let mut angle = p.half * 0.32;
        field(ui, "Half-angle", &mut angle, 0.32..=19.2, "°", 0.1);
        p.half = angle / 0.32;
    } else {
        field(
            ui,
            if p.kind == Stop {
                "Opening radius"
            } else {
                "Half height"
            },
            &mut p.half,
            1.0..=60.,
            "mm",
            0.2,
        );
    }
    match p.kind {
        Thick | Mirror => {
            if p.kind == Thick {
                field(ui, "Center thickness", &mut p.thick, 1.0..=65., "mm", 0.2);
            }
            field(ui, "Radius", &mut p.radius, 5.0..=500., "mm", 0.5);
            ui.checkbox(
                &mut p.negative,
                if p.kind == Thick {
                    "Biconcave"
                } else {
                    "Convex"
                },
            );
            if p.curv().abs() > p.radius {
                ui.weak(format!(
                    "Using {:.2} mm radius to fit this height.",
                    p.curv().abs()
                ));
            }
        }
        Prism => field(ui, "Apex", &mut p.apex, 10.0..=100., "°", 0.5),
        Thin => {
            field(ui, "Focal length", &mut p.focal, 5.0..=500., "mm", 0.5);
            ui.checkbox(&mut p.negative, "Diverging");
        }
        _ => {}
    }
    if matches!(p.kind, Thick | Prism) {
        ui.horizontal_wrapped(|ui| {
            for (i, name) in ["N-BK7", "N-SF11", "Fused silica"].iter().enumerate() {
                ui.selectable_value(&mut p.glass, i, *name);
            }
        });
        value(
            ui,
            &format!("Index · {nm:.0} nm"),
            format!("{:.5}", index(p.glass, nm)),
        );
    }
}
struct Surface {
    paint: Painter,
    rect: Rect,
    scale: f64,
}
impl Surface {
    fn new(ui: &Ui, rect: Rect) -> Self {
        let s = Self {
            paint: ui.painter_at(rect),
            rect,
            scale: (rect.width() as f64 / 335.).min(rect.height() as f64 / 170.),
        };
        s.paint.rect_filled(rect, 5., view::plot_bg(ui));
        let grid = view::plot_grid(ui);
        for i in 0..=16 {
            let x = i as f64 * 20.;
            s.paint
                .line_segment([s.map(V::new(x, -80.)), s.map(V::new(x, 80.))], (1., grid));
            if i % 2 == 0 {
                s.paint.text(
                    s.map(V::new(x, 80.)),
                    Align2::CENTER_BOTTOM,
                    format!("{x}"),
                    FontId::monospace(12.),
                    ui.visuals().weak_text_color(),
                );
            }
        }
        for i in -4..=4 {
            let y = i as f64 * 20.;
            s.paint.line_segment(
                [s.map(V::new(0., y)), s.map(V::new(320., y))],
                (if i == 0 { 2. } else { 1. }, grid),
            );
        }
        s
    }
    fn map(&self, v: V) -> Pos2 {
        self.rect.center()
            + vec2(
                ((v.x - 160.) * self.scale) as f32,
                (v.y * self.scale) as f32,
            )
    }
    fn unmap(&self, p: Pos2) -> V {
        let d = p - self.rect.center();
        V::new(160. + d.x as f64 / self.scale, d.y as f64 / self.scale)
    }
    fn draw_part(&self, p: Part, ink: Color32) {
        let point = |x, y| self.map(p.world(x, y));
        let stroke = Stroke::new(2., ink);
        let h = p.half;
        let curve = |sign: f64| {
            (0..=48).map(move |i| {
                let y = sign * h * (i as f64 / 24. - 1.);
                let x = if p.kind == Mirror {
                    -p.sag(y)
                } else {
                    sign * (p.thick / 2. - p.sag(y))
                };
                point(x, y)
            })
        };
        let shape = match p.kind {
            Thick => Shape::closed_line(curve(1.).chain(curve(-1.)).collect(), stroke),
            Mirror => Shape::line(curve(1.).collect(), stroke),
            Prism => Shape::convex_polygon(
                p.triangle().map(|v| self.map(v)).to_vec(),
                ink.gamma_multiply(0.08),
                stroke,
            ),
            Stop => {
                for sign in [-1., 1.] {
                    self.paint.line_segment(
                        [point(0., sign * h), point(0., sign * 350.)],
                        Stroke::new(5., ink),
                    );
                }
                return;
            }
            Plate => {
                self.paint
                    .line_segment([point(0., -h), point(0., h)], Stroke::new(5., ink));
                for sign in [-1., 1.] {
                    self.paint
                        .line_segment([point(-2., sign * h), point(2., sign * h)], stroke);
                }
                return;
            }
            Source if p.emission == Emission::Point => Shape::circle_filled(point(0., 0.), 7., ink),
            _ => Shape::line_segment([point(0., -h), point(0., h)], stroke),
        };
        self.paint.add(shape);
    }
}
