//! Visual component palette with mini-ray schematics for the optical bench.
use super::*;
use egui::{Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

#[derive(Clone, Copy)]
pub(super) struct ComponentMeta {
    pub kind: Kind,
    pub emission: Option<Emission>,
    pub category: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub keywords: &'static str,
}

pub(super) const CATALOG: &[ComponentMeta] = &[
    ComponentMeta {
        kind: Thin,
        emission: None,
        category: "Imaging",
        name: "Thin lens",
        subtitle: "Converges or diverges",
        keywords: "ideal focal convex concave",
    },
    ComponentMeta {
        kind: Thick,
        emission: None,
        category: "Imaging",
        name: "Thick lens",
        subtitle: "Spherical or doublet",
        keywords: "glass prescription asphere",
    },
    ComponentMeta {
        kind: Fresnel,
        emission: None,
        category: "Imaging",
        name: "Fresnel lens",
        subtitle: "Stepped dispersive zones",
        keywords: "fresnel stepped sawtooth lightweight spotlight projector",
    },
    ComponentMeta {
        kind: Slab,
        emission: None,
        category: "Imaging",
        name: "Glass block",
        subtitle: "Shifts beam laterally",
        keywords: "window plate parallel refraction",
    },
    ComponentMeta {
        kind: Grin,
        emission: None,
        category: "Imaging",
        name: "GRIN glass",
        subtitle: "Gradient index & mirage",
        keywords: "grin gradient index mirage curved fiber luneburg",
    },
    ComponentMeta {
        kind: Prism,
        emission: None,
        category: "Imaging",
        name: "Prism",
        subtitle: "Disperses by color",
        keywords: "dispersion rainbow spectrum wedge",
    },
    ComponentMeta {
        kind: GlassShape,
        emission: None,
        category: "Imaging",
        name: "Custom glass",
        subtitle: "Arc contour or formula",
        keywords: "custom contour polygon arc inequality f(x) g(x) freeform lens",
    },
    ComponentMeta {
        kind: Mirror,
        emission: None,
        category: "Imaging",
        name: "Curved mirror",
        subtitle: "Focuses by reflection",
        keywords: "concave convex reflector",
    },
    ComponentMeta {
        kind: Flat,
        emission: None,
        category: "Imaging",
        name: "Plane mirror",
        subtitle: "Redirects flat beam",
        keywords: "fold reflector angle",
    },
    ComponentMeta {
        kind: Retroreflector,
        emission: None,
        category: "Imaging",
        name: "Retroreflector",
        subtitle: "Returns rays antiparallel",
        keywords: "corner cube retroreflector return laser bounce",
    },
    ComponentMeta {
        kind: Stop,
        emission: None,
        category: "Imaging",
        name: "Aperture",
        subtitle: "Clips cone & stray rays",
        keywords: "stop diaphragm iris pupil",
    },
    ComponentMeta {
        kind: Blocker,
        emission: None,
        category: "Imaging",
        name: "Blocker",
        subtitle: "Absorbs rays inside span",
        keywords: "baffle opaque shield card dump",
    },
    ComponentMeta {
        kind: SlitMask,
        emission: None,
        category: "Imaging",
        name: "Slit mask / gobo",
        subtitle: "Periodic slits & bars",
        keywords: "slit gobo double ronchi ruling grating shadow bars",
    },
    ComponentMeta {
        kind: Plate,
        emission: None,
        category: "Imaging",
        name: "Plate",
        subtitle: "Captures projected image",
        keywords: "sensor detector screen film",
    },
    ComponentMeta {
        kind: Source,
        emission: Some(Emission::Photo),
        category: "Light & color",
        name: "Photo source",
        subtitle: "Image cone emitter",
        keywords: "photo camera object projection image",
    },
    ComponentMeta {
        kind: Source,
        emission: Some(Emission::Collimated),
        category: "Light & color",
        name: "Parallel beam",
        subtitle: "Collimated light fan",
        keywords: "beam parallel collimated flat",
    },
    ComponentMeta {
        kind: Source,
        emission: Some(Emission::Point),
        category: "Light & color",
        name: "Point lamp",
        subtitle: "Cone or 360° emitter",
        keywords: "point lamp bulb 360 isotropic radial",
    },
    ComponentMeta {
        kind: Source,
        emission: Some(Emission::SingleRay),
        category: "Light & color",
        name: "Single ray",
        subtitle: "Narrow laser / pencil ray",
        keywords: "laser pencil single ray pointer",
    },
    ComponentMeta {
        kind: Filter,
        emission: None,
        category: "Light & color",
        name: "Color filter",
        subtitle: "Tints or shapes spectrum",
        keywords: "transmission rgb bandpass",
    },
    ComponentMeta {
        kind: Slide,
        emission: None,
        category: "Light & color",
        name: "Photo slide",
        subtitle: "Modulates beam image",
        keywords: "transparency mask pattern",
    },
    ComponentMeta {
        kind: Grating,
        emission: None,
        category: "Light & color",
        name: "Diffraction grating",
        subtitle: "Splits orders by color",
        keywords: "diffract spectrum interference lines ruling",
    },
    ComponentMeta {
        kind: Diffuser,
        emission: None,
        category: "Light & color",
        name: "Diffuser",
        subtitle: "Scatters beam / softbox",
        keywords: "frosted ground glass scatter diffuse haze softbox mist",
    },
    ComponentMeta {
        kind: Polarizer,
        emission: None,
        category: "Polarization",
        name: "Polarizer",
        subtitle: "Selects linear axis",
        keywords: "linear malus analyzer",
    },
    ComponentMeta {
        kind: Retarder,
        emission: None,
        category: "Polarization",
        name: "Wave plate",
        subtitle: "Quarter / half-wave delay",
        keywords: "retarder birefringent phase",
    },
    ComponentMeta {
        kind: Rotator,
        emission: None,
        category: "Polarization",
        name: "Optical rotator",
        subtitle: "Rotates polarization plane",
        keywords: "faraday chiral",
    },
    ComponentMeta {
        kind: Depolarizer,
        emission: None,
        category: "Polarization",
        name: "Depolarizer",
        subtitle: "Scrambles polarization",
        keywords: "unpolarized random",
    },
    ComponentMeta {
        kind: Splitter,
        emission: None,
        category: "Branching",
        name: "Beam splitter",
        subtitle: "Reflects & transmits %",
        keywords: "half mirror cube ratio",
    },
    ComponentMeta {
        kind: PolarSplit,
        emission: None,
        category: "Branching",
        name: "Polarizing splitter",
        subtitle: "Splits s / p polarizations",
        keywords: "pbs orthogonal beam",
    },
    ComponentMeta {
        kind: Dichroic,
        emission: None,
        category: "Branching",
        name: "Dichroic splitter",
        subtitle: "Splits by wavelength",
        keywords: "color mirror bandpass",
    },
    ComponentMeta {
        kind: CopyBeam,
        emission: None,
        category: "Branching",
        name: "Beam copier",
        subtitle: "Full-power dual branch",
        keywords: "clone copy duplicate",
    },
    ComponentMeta {
        kind: Probe,
        emission: None,
        category: "Diagnostics",
        name: "Beam probe",
        subtitle: "Non-blocking waist & flux",
        keywords: "probe meter photometer waist width flux rgb diagnostics",
    },
];

const CATEGORIES: &[&str] = &[
    "Imaging",
    "Light & color",
    "Polarization",
    "Branching",
    "Diagnostics",
];

#[derive(Default)]
pub(super) struct Picker {
    pub query: String,
    pub place_mode: bool,
    pub placement: Option<(Kind, Option<Emission>)>,
    category: Option<usize>,
    last_frame: u64,
}

pub(super) enum Action {
    Insert(Kind, Option<Emission>),
    ArmPlace(Kind, Option<Emission>),
}

impl Picker {
    pub fn show(&mut self, ui: &mut Ui, scene: &[Part]) -> Option<Action> {
        let mut chosen = None;
        let has_plate = scene.iter().any(|p| p.kind == Plate);
        let frame = ui.ctx().cumulative_pass_nr();
        let just_opened = self.last_frame == 0 || frame > self.last_frame + 1;
        self.last_frame = frame;
        let mut reset_scroll = just_opened;
        let prev_cat = self.category;
        ui.horizontal(|ui| {
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .desired_width(210.)
                    .hint_text("Filter components…"),
            );
            if just_opened && !ui.ctx().text_edit_focused() {
                search.request_focus();
            }
            if search.changed() {
                reset_scroll = true;
            }
            if !self.query.is_empty() && ui.button("×").on_hover_text("Clear filter").clicked() {
                self.query.clear();
                reset_scroll = true;
            }
            ui.separator();
            ui.toggle_value(&mut self.place_mode, "Click-to-place")
                .on_hover_text(
                "When on (or Shift+click a card), click directly on the bench to drop the part.",
            );
        });
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.category, None, "All");
            for (idx, &cat) in CATEGORIES.iter().enumerate() {
                ui.selectable_value(&mut self.category, Some(idx), cat);
            }
        });
        if self.category != prev_cat {
            reset_scroll = true;
        }
        ui.add_space(4.);

        let q = self.query.trim().to_ascii_lowercase();
        let shift = ui.input(|i| i.modifiers.shift);
        let enter_pick = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let mut first_allowed: Option<(Kind, Option<Emission>)> = None;
        let max_h = (ui.ctx().content_rect().height() * 0.56).clamp(200., 410.);

        let mut scroll = egui::ScrollArea::vertical().id_salt("picker_list");
        if reset_scroll {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll
            .max_height(max_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut any = false;
                for (cat_idx, &cat) in CATEGORIES.iter().enumerate() {
                    if let Some(sel) = self.category
                        && sel != cat_idx
                    {
                        continue;
                    }
                    let entries: Vec<&ComponentMeta> = CATALOG
                        .iter()
                        .filter(|m| m.category == cat && matches_query(m, &q))
                        .collect();
                    if entries.is_empty() {
                        continue;
                    }
                    any = true;
                    ui.strong(cat);
                    ui.add_space(2.);
                    let cols = ((ui.available_width() + 6.) / 124.).floor().max(2.) as usize;
                    for row in entries.chunks(cols) {
                        ui.horizontal(|ui| {
                            for meta in row {
                                let allowed = meta.kind != Plate || !has_plate;
                                if allowed && first_allowed.is_none() {
                                    first_allowed = Some((meta.kind, meta.emission));
                                }
                                if card(ui, meta, allowed, has_plate) {
                                    chosen = Some(if self.place_mode || shift {
                                        Action::ArmPlace(meta.kind, meta.emission)
                                    } else {
                                        Action::Insert(meta.kind, meta.emission)
                                    });
                                }
                            }
                        });
                    }
                    ui.add_space(6.);
                }
                if !any {
                    ui.weak("No matching optical components.");
                }
            });
        if chosen.is_none()
            && enter_pick
            && !q.is_empty()
            && let Some((kind, emission)) = first_allowed
        {
            chosen = Some(if self.place_mode || shift {
                Action::ArmPlace(kind, emission)
            } else {
                Action::Insert(kind, emission)
            });
        }
        if chosen.is_some() {
            self.query.clear();
        }
        chosen
    }
}

fn matches_query(m: &ComponentMeta, q: &str) -> bool {
    q.is_empty()
        || q.split_whitespace().all(|term| {
            m.name.to_ascii_lowercase().contains(term)
                || m.subtitle.to_ascii_lowercase().contains(term)
                || m.category.to_ascii_lowercase().contains(term)
                || m.keywords.contains(term)
        })
}

fn card(ui: &mut Ui, meta: &ComponentMeta, allowed: bool, has_plate: bool) -> bool {
    let size = vec2(118., 82.);
    let (rect, response) = ui.allocate_exact_size(
        size,
        if allowed {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let visuals = ui.visuals();
    let hovered = allowed && response.hovered();
    let bg = if hovered {
        visuals.widgets.hovered.bg_fill
    } else {
        visuals.widgets.inactive.weak_bg_fill
    };
    let border = if hovered {
        Stroke::new(1.5, accent(ui))
    } else {
        Stroke::new(1., visuals.widgets.noninteractive.bg_stroke.color)
    };
    let p = ui.painter_at(rect);
    p.rect(rect, 5., bg, border, egui::StrokeKind::Inside);

    let schematic = Rect::from_min_max(
        pos2(rect.left() + 6., rect.top() + 5.),
        pos2(rect.right() - 6., rect.top() + 43.),
    );
    p.rect_filled(schematic, 3., view::plot_bg(ui));
    paint_preview(ui, &p, schematic, meta.kind, meta.emission, allowed);

    let title_color = if allowed {
        visuals.text_color()
    } else {
        visuals.weak_text_color()
    };
    let draw_text = |y_off: f32, text: &str, size: f32, color: Color32| {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_owned(),
            egui::TextFormat::simple(FontId::proportional(size), color),
        );
        job.wrap = egui::epaint::text::TextWrapping {
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
            ..Default::default()
        };
        job.wrap.max_width = (rect.width() - 12.).max(20.);
        let galley = ui.painter().layout_job(job);
        p.galley(pos2(rect.left() + 6., rect.top() + y_off), galley, color);
    };
    draw_text(48., meta.name, 12., title_color);
    draw_text(64., meta.subtitle, 10., visuals.weak_text_color());

    if !allowed && has_plate && meta.kind == Plate {
        response.on_hover_text("Only one receiving plate can exist per bench.");
        return false;
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let clicked = response.clicked();
    response.on_hover_text(format!("{}\n{}", meta.name, meta.subtitle));
    clicked
}

fn paint_preview(
    ui: &Ui,
    p: &Painter,
    r: Rect,
    kind: Kind,
    emission: Option<Emission>,
    allowed: bool,
) {
    let alpha = if allowed { 1. } else { 0.4 };
    let ray = accent(ui).gamma_multiply(0.85 * alpha);
    let ink = ui.visuals().text_color().gamma_multiply(alpha);
    let cx = r.center().x;
    let cy = r.center().y;
    let top = r.top() + 5.;
    let bot = r.bottom() - 5.;
    let left = r.left() + 5.;
    let right = r.right() - 5.;

    match kind {
        Thin => {
            for dy in [-10., 0., 10.] {
                p.line_segment([pos2(left, cy + dy), pos2(cx, cy + dy)], (1.2, ray));
                p.line_segment([pos2(cx, cy + dy), pos2(right - 4., cy)], (1.2, ray));
            }
            p.line_segment([pos2(cx, top), pos2(cx, bot)], (2., ink));
            for (tip, s) in [(top, 1.), (bot, -1.)] {
                p.line_segment([pos2(cx - 3., tip + 3. * s), pos2(cx, tip)], (1.5, ink));
                p.line_segment([pos2(cx + 3., tip + 3. * s), pos2(cx, tip)], (1.5, ink));
            }
        }
        Thick => {
            for dy in [-9., 0., 9.] {
                p.line_segment([pos2(left, cy + dy), pos2(cx - 4., cy + dy)], (1.2, ray));
                p.line_segment(
                    [pos2(cx - 4., cy + dy), pos2(cx + 4., cy + dy * 0.72)],
                    (1.2, ray),
                );
                p.line_segment(
                    [pos2(cx + 4., cy + dy * 0.72), pos2(right - 4., cy)],
                    (1.2, ray),
                );
            }
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let t = i as f32 / 12. * 2. - 1.;
                    pos2(cx + 6. * (1. - t * t) + 1.5, cy + t * 13.)
                })
                .chain((0..=12).map(|i| {
                    let t = 1. - i as f32 / 12. * 2.;
                    pos2(cx - 6. * (1. - t * t) - 1.5, cy + t * 13.)
                }))
                .collect();
            p.add(Shape::closed_line(pts, Stroke::new(1.8, ink)));
        }
        Fresnel => {
            for dy in [-9., 0., 9.] {
                p.line_segment([pos2(left, cy + dy), pos2(cx + 2., cy + dy)], (1.2, ray));
                p.line_segment([pos2(cx + 2., cy + dy), pos2(right - 4., cy)], (1.2, ray));
            }
            let mut zig = vec![pos2(cx - 4., top)];
            for k in 0..4 {
                let y0 = top + (bot - top) * (k as f32 / 4.);
                let y1 = top + (bot - top) * ((k + 1) as f32 / 4.);
                zig.push(pos2(cx + 3., y0));
                zig.push(pos2(cx - 1., y1));
            }
            zig.push(pos2(cx - 4., bot));
            p.add(Shape::closed_line(zig, Stroke::new(1.6, ink)));
        }
        Slab => {
            for dy in [-6., 2., 10.] {
                let y0 = cy + dy - 5.;
                p.line_segment([pos2(left, y0), pos2(cx - 8., y0 + 2.)], (1.2, ray));
                p.line_segment([pos2(cx - 8., y0 + 2.), pos2(cx + 8., y0 + 7.)], (1.2, ray));
                p.line_segment([pos2(cx + 8., y0 + 7.), pos2(right, y0 + 10.)], (1.2, ray));
            }
            p.rect_stroke(
                Rect::from_center_size(pos2(cx, cy), vec2(16., 26.)),
                1.,
                Stroke::new(1.8, ink),
                egui::StrokeKind::Middle,
            );
        }
        Grin => {
            p.rect_stroke(
                Rect::from_center_size(pos2(cx, cy), vec2(20., 24.)),
                1.,
                Stroke::new(1.8, ink),
                egui::StrokeKind::Middle,
            );
            for sign in [-1., 1.] {
                let curve: Vec<Pos2> = (0..=8)
                    .map(|k| {
                        let u = k as f32 / 8.;
                        let x = cx - 10. + u * 20.;
                        let y = cy + sign * 8. * (1. - 0.55 * u * u);
                        pos2(x, y)
                    })
                    .collect();
                p.line_segment(
                    [pos2(left, cy + sign * 8.), pos2(cx - 10., cy + sign * 8.)],
                    (1.2, ray),
                );
                p.add(Shape::line(curve, Stroke::new(1.3, ray)));
                p.line_segment(
                    [pos2(cx + 10., cy + sign * 3.6), pos2(right, cy)],
                    (1.2, ray),
                );
            }
        }
        Prism => {
            let tri = [
                pos2(cx, top + 1.),
                pos2(cx + 12., bot - 1.),
                pos2(cx - 12., bot - 1.),
            ];
            p.line_segment([pos2(left, cy + 3.), pos2(cx - 6., cy)], (1.3, ray));
            for (k, &(col, _)) in CHANNELS.iter().enumerate() {
                let c = view::trace_color(ui, col).gamma_multiply(alpha);
                let out_y = cy - 3. + k as f32 * 6.5;
                p.line_segment(
                    [pos2(cx - 6., cy), pos2(cx + 5., cy + k as f32 * 1.5)],
                    (1.1, c),
                );
                p.line_segment(
                    [pos2(cx + 5., cy + k as f32 * 1.5), pos2(right, out_y)],
                    (1.3, c),
                );
            }
            p.add(Shape::convex_polygon(
                tri.to_vec(),
                ink.gamma_multiply(0.1),
                Stroke::new(1.8, ink),
            ));
        }
        GlassShape => {
            for dy in [-8., 0., 8.] {
                p.line_segment([pos2(left, cy + dy), pos2(cx + 2., cy + dy)], (1.2, ray));
                p.line_segment([pos2(cx + 2., cy + dy), pos2(right - 4., cy)], (1.2, ray));
            }
            let arc: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let t = i as f32 / 10. * 2. - 1.;
                    pos2(cx - 4. + 10. * (1. - t * t), cy + t * 12.)
                })
                .collect();
            let mut pts = vec![pos2(cx - 4., cy - 12.)];
            pts.extend(arc);
            pts.push(pos2(cx - 4., cy + 12.));
            p.add(Shape::convex_polygon(
                pts,
                ink.gamma_multiply(0.12),
                Stroke::new(1.8, ink),
            ));
        }
        Mirror => {
            for dy in [-9., 0., 9.] {
                p.line_segment([pos2(left, cy + dy), pos2(cx + 6., cy + dy)], (1.2, ray));
                p.line_segment([pos2(cx + 6., cy + dy), pos2(left + 12., cy)], (1.2, ray));
            }
            let arc: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let t = i as f32 / 14. * 2. - 1.;
                    pos2(cx + 9. - 5. * (1. - t * t), cy + t * 13.)
                })
                .collect();
            p.add(Shape::line(arc, Stroke::new(2.2, ink)));
        }
        Flat => {
            p.line_segment([pos2(left, cy), pos2(cx, cy)], (1.3, ray));
            p.line_segment([pos2(cx, cy), pos2(cx, top)], (1.3, ray));
            p.line_segment([pos2(cx - 12., bot), pos2(cx + 12., top)], (2.2, ink));
        }
        Retroreflector => {
            let apex = pos2(cx + 9., cy);
            p.line_segment([pos2(left, cy - 6.), pos2(cx + 3., cy - 6.)], (1.2, ray));
            p.line_segment([pos2(cx + 3., cy - 6.), pos2(cx + 3., cy + 6.)], (1.2, ray));
            p.line_segment([pos2(cx + 3., cy + 6.), pos2(left, cy + 6.)], (1.2, ray));
            p.add(Shape::line(
                vec![pos2(cx - 4., top), apex, pos2(cx - 4., bot)],
                Stroke::new(2., ink),
            ));
        }
        Stop => {
            p.line_segment(
                [pos2(left, cy - 10.), pos2(cx, cy - 10.)],
                (1.2, ray.gamma_multiply(0.5)),
            );
            p.line_segment(
                [pos2(left, cy + 10.), pos2(cx, cy + 10.)],
                (1.2, ray.gamma_multiply(0.5)),
            );
            p.line_segment([pos2(left, cy), pos2(right, cy)], (1.4, ray));
            p.line_segment([pos2(left, cy - 4.), pos2(right, cy - 4.)], (1.2, ray));
            p.line_segment([pos2(left, cy + 4.), pos2(right, cy + 4.)], (1.2, ray));
            p.line_segment([pos2(cx, top - 1.), pos2(cx, cy - 6.)], (3.2, ink));
            p.line_segment([pos2(cx, cy + 6.), pos2(cx, bot + 1.)], (3.2, ink));
        }
        Blocker => {
            for dy in [-11., 11.] {
                p.line_segment([pos2(left, cy + dy), pos2(right, cy + dy)], (1.2, ray));
            }
            for dy in [-5., 0., 5.] {
                p.line_segment(
                    [pos2(left, cy + dy), pos2(cx - 2., cy + dy)],
                    (1.2, ray.gamma_multiply(0.5)),
                );
            }
            p.rect(
                Rect::from_center_size(pos2(cx, cy), vec2(5., 16.)),
                1.,
                ink.gamma_multiply(0.75),
                Stroke::new(1.5, ink),
                egui::StrokeKind::Inside,
            );
        }
        SlitMask => {
            for dy in [-6., 6.] {
                p.line_segment([pos2(left, cy + dy), pos2(right, cy + dy)], (1.3, ray));
            }
            for dy in [-12., 0., 12.] {
                p.line_segment(
                    [pos2(left, cy + dy), pos2(cx - 1., cy + dy)],
                    (1.1, ray.gamma_multiply(0.45)),
                );
            }
            for dy in [-11., -1., 11.] {
                p.line_segment(
                    [pos2(cx, cy + dy - 2.5), pos2(cx, cy + dy + 2.5)],
                    (3.2, ink),
                );
            }
        }
        Grating => {
            p.line_segment(
                [pos2(left, cy), pos2(right, cy)],
                (1.2, ray.gamma_multiply(0.6)),
            );
            for (k, &(col, _)) in CHANNELS.iter().enumerate() {
                let c = view::trace_color(ui, col).gamma_multiply(alpha);
                let fan = (k as f32 - 1.) * 5. - 6.;
                p.line_segment([pos2(cx, cy), pos2(right, cy + fan)], (1.2, c));
                p.line_segment([pos2(cx, cy), pos2(right, cy - fan)], (1.2, c));
            }
            p.line_segment([pos2(cx, top), pos2(cx, bot)], (2., ink));
            for i in -3..=3 {
                let y = cy + i as f32 * 3.8;
                p.line_segment([pos2(cx - 3., y), pos2(cx + 3., y)], (1.2, ink));
            }
        }
        Diffuser => {
            p.line_segment([pos2(left, cy), pos2(cx, cy)], (1.5, ray));
            for dy in [-10., -5., 0., 5., 10.] {
                p.line_segment(
                    [pos2(cx, cy), pos2(right, cy + dy)],
                    (1.1, ray.gamma_multiply(0.75)),
                );
            }
            p.line_segment(
                [pos2(cx, top), pos2(cx, bot)],
                (4., ink.gamma_multiply(0.35)),
            );
            for i in -3..=3 {
                p.circle_filled(pos2(cx, cy + i as f32 * 3.5), 1.0, ink);
            }
        }
        Probe => {
            for dy in [-7., 0., 7.] {
                p.line_segment(
                    [pos2(left, cy + dy), pos2(right, cy + dy * 0.4)],
                    (1.2, ray),
                );
            }
            let cyan = Color32::from_rgb(70, 215, 235).gamma_multiply(alpha);
            p.extend(Shape::dashed_line(
                &[pos2(cx, top), pos2(cx, bot)],
                Stroke::new(1.8, cyan),
                3.,
                3.,
            ));
            p.circle_filled(pos2(cx, cy), 2.5, cyan);
        }
        Plate => {
            for dy in [-10., 0., 10.] {
                p.line_segment([pos2(left, cy + dy), pos2(cx + 8., cy)], (1.2, ray));
            }
            p.line_segment([pos2(cx + 8., top), pos2(cx + 8., bot)], (4., ink));
            p.circle_filled(pos2(cx + 8., cy), 3., ray);
        }
        Source => match emission {
            Some(Emission::Collimated) => {
                p.line_segment([pos2(left + 7., top), pos2(left + 7., bot)], (2.2, ink));
                for dy in [-9., -3., 3., 9.] {
                    p.line_segment([pos2(left + 9., cy + dy), pos2(right, cy + dy)], (1.2, ray));
                }
            }
            Some(Emission::Point) => {
                for k in 0..10 {
                    let a = (k as f32) * std::f32::consts::TAU / 10.;
                    let dir = vec2(a.cos(), a.sin());
                    p.line_segment([pos2(cx, cy), pos2(cx, cy) + dir * 15.], (1.2, ray));
                }
                p.circle_filled(pos2(cx, cy), 4., ink);
            }
            Some(Emission::SingleRay) => {
                p.circle_filled(pos2(left + 10., cy), 3.5, ink);
                p.line_segment([pos2(left + 12., cy), pos2(right, cy)], (2.2, ray));
            }
            _ => {
                p.circle_filled(pos2(left + 12., cy), 4., ink);
                for dy in [-11., -4., 4., 11.] {
                    p.line_segment([pos2(left + 14., cy), pos2(right, cy + dy)], (1.2, ray));
                }
            }
        },
        Filter => {
            let tint = view::trace_color(ui, Color32::from_rgb(255, 150, 40)).gamma_multiply(alpha);
            p.line_segment(
                [pos2(left, cy - 6.), pos2(cx, cy - 6.)],
                (1.2, ink.gamma_multiply(0.6)),
            );
            p.line_segment(
                [pos2(left, cy + 6.), pos2(cx, cy + 6.)],
                (1.2, ink.gamma_multiply(0.6)),
            );
            p.line_segment([pos2(cx, cy - 6.), pos2(right, cy - 6.)], (1.3, tint));
            p.line_segment([pos2(cx, cy + 6.), pos2(right, cy + 6.)], (1.3, tint));
            p.line_segment([pos2(cx, top), pos2(cx, bot)], (4., tint));
        }
        Slide => {
            let tint = Color32::from_rgb(243, 174, 64).gamma_multiply(alpha);
            for dy in [-7., 0., 7.] {
                p.line_segment(
                    [pos2(left, cy + dy), pos2(cx, cy + dy)],
                    (1.2, ray.gamma_multiply(0.5)),
                );
                p.line_segment([pos2(cx, cy + dy), pos2(right, cy + dy)], (1.2, tint));
            }
            p.line_segment([pos2(cx, top), pos2(cx, bot)], (4., tint));
            for t in [-8., -2., 4., 10.] {
                p.line_segment([pos2(cx - 3., cy + t), pos2(cx + 3., cy + t)], (1., ink));
            }
        }
        Polarizer | Retarder | Rotator | Depolarizer => {
            let tint = Color32::from_rgb(180, 134, 245).gamma_multiply(alpha);
            p.line_segment([pos2(left, cy), pos2(cx, cy)], (1.3, ray));
            p.line_segment([pos2(cx, cy), pos2(right, cy)], (1.3, tint));
            p.line_segment([pos2(cx, top), pos2(cx, bot)], (4., tint));
            match kind {
                Polarizer => {
                    p.line_segment([pos2(cx, top + 2.), pos2(cx, bot - 2.)], (1.5, ink));
                }
                Retarder => {
                    p.line_segment([pos2(cx - 5., cy - 5.), pos2(cx + 5., cy + 5.)], (1.5, ink));
                    p.line_segment(
                        [pos2(cx - 5., cy + 5.), pos2(cx + 5., cy - 5.)],
                        (1., ink.gamma_multiply(0.5)),
                    );
                }
                Rotator => {
                    p.circle_stroke(pos2(cx, cy), 8., (1.3, ink));
                    p.line_segment([pos2(cx + 5., cy - 6.), pos2(cx + 8., cy - 2.)], (1.3, ink));
                }
                _ => {
                    for dx in [-4., 0., 4.] {
                        p.circle_filled(pos2(cx + dx, cy + dx * 0.6), 1.5, ink);
                    }
                }
            }
        }
        Splitter | PolarSplit | Dichroic | CopyBeam => {
            p.line_segment([pos2(left, cy), pos2(right, cy)], (1.3, ray));
            let branch = match kind {
                Dichroic => view::trace_color(ui, CHANNELS[2].0).gamma_multiply(alpha),
                PolarSplit => Color32::from_rgb(180, 134, 245).gamma_multiply(alpha),
                _ => ray,
            };
            p.line_segment([pos2(cx, cy), pos2(cx, top)], (1.3, branch));
            p.extend(Shape::dashed_line(
                &[pos2(cx - 12., bot), pos2(cx + 12., top)],
                Stroke::new(2., ink),
                4.,
                3.,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_catalog_covers_all_kinds_and_renders_cleanly() {
        let all = [
            Source,
            Thin,
            Thick,
            Mirror,
            Retroreflector,
            Prism,
            GlassShape,
            Stop,
            Blocker,
            SlitMask,
            Grating,
            Diffuser,
            Probe,
            Plate,
            Flat,
            Slab,
            Grin,
            Fresnel,
            Filter,
            Slide,
            Polarizer,
            Retarder,
            Rotator,
            Depolarizer,
            Splitter,
            CopyBeam,
            PolarSplit,
            Dichroic,
        ];
        for kind in all {
            assert!(CATALOG.iter().any(|m| m.kind == kind), "missing {kind:?}");
        }
        for meta in CATALOG {
            assert!(!meta.name.is_empty());
            assert!(!meta.subtitle.is_empty());
            assert!(CATEGORIES.contains(&meta.category));
        }
        let mut picker = Picker::default();
        let scene = Project::default().scene;
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = picker.show(ui, &scene);
        });
        output.textures_delta.clear();
    }
}
