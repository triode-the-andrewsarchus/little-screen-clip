//! Physical dual-face vector connector renderer for Inspector, Cable Builder, and Continuity Checklist.

use clip_harness::model::{
    ConnectorDef, DisplayOutline, Gender, GenderLabels, OutlineKind, PinProfile, PinShape,
    ViewFace, mirror_x,
};
use egui::{Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

#[derive(Clone, Debug)]
pub struct RenderOptions {
    pub gender: Gender,
    pub face: ViewFace,
    pub selected_pin: Option<usize>,
    pub hovered_pin: Option<usize>,
    pub highlighted_pins: Vec<(usize, Color32)>,
    pub dim_unhighlighted: bool,
    pub show_pin_labels: bool,
    pub emphasized_border: bool,
    pub title: Option<String>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            gender: Gender::Receptacle,
            face: ViewFace::Mating,
            selected_pin: None,
            hovered_pin: None,
            highlighted_pins: Vec::new(),
            dim_unhighlighted: false,
            show_pin_labels: true,
            emphasized_border: false,
            title: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PinHit {
    pub pin: usize,
    pub center: Pos2,
    pub hit_radius: f32,
}

#[derive(Clone, Copy)]
struct CardTheme {
    dark: bool,
    card_bg: Color32,
    card_border: Color32,
    shell_fill: Color32,
    shell_cavity: Color32,
    shell_stroke: Color32,
    accent: Color32,
    text: Color32,
    weak: Color32,
}

fn theme(ui: &Ui, emphasized: bool) -> CardTheme {
    let dark = ui.visuals().dark_mode;
    let accent = ui.visuals().selection.bg_fill;
    CardTheme {
        dark,
        card_bg: ui.visuals().extreme_bg_color,
        card_border: if emphasized {
            accent
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke.color
        },
        shell_fill: if dark {
            Color32::from_rgb(46, 50, 58)
        } else {
            Color32::from_rgb(220, 224, 232)
        },
        shell_cavity: if dark {
            Color32::from_rgb(24, 26, 32)
        } else {
            Color32::from_rgb(242, 245, 250)
        },
        shell_stroke: if dark {
            Color32::from_rgb(130, 138, 154)
        } else {
            Color32::from_rgb(76, 84, 98)
        },
        accent,
        text: ui.visuals().strong_text_color(),
        weak: ui.visuals().weak_text_color(),
    }
}

const CONTACT_RADIUS_FRACTION: f32 = 0.34;

pub fn draw_connector<'a>(
    ui: &Ui,
    rect: Rect,
    def: &ConnectorDef,
    profile: impl Into<Option<&'a PinProfile>>,
    opts: &RenderOptions,
) -> Vec<PinHit> {
    let p = ui.painter_at(rect);
    let th = theme(ui, opts.emphasized_border);
    let stroke_w = if opts.emphasized_border { 1.8 } else { 1.0 };
    p.rect(
        rect,
        6.0,
        th.card_bg,
        Stroke::new(stroke_w, th.card_border),
        StrokeKind::Inside,
    );

    let mirrored = mirror_x(opts.gender, def.canonical_gender, opts.face);

    card_labels(&p, rect, opts, def, mirrored, th);
    let footer_h = 20.;
    // Body draw box respecting connector aspect ratio
    let avail = Rect::from_min_max(
        pos2(rect.left() + 14.0, rect.top() + 28.0),
        pos2(rect.right() - 14.0, rect.bottom() - footer_h - 4.0),
    );
    if avail.width() < 24.0 || avail.height() < 24.0 {
        return Vec::new();
    }
    opts.body(&p, avail, def, profile.into(), th)
}

/// The same mating artwork at catalogue or schematic scale. Neutral metal
/// contacts indicate geometry here, without assigning a signal profile.
pub(crate) fn thumbnail(ui: &Ui, area: Rect, def: &ConnectorDef, gender: Gender) {
    if area.width().min(area.height()) < 16. || !ui.is_rect_visible(area) {
        return;
    }
    let opts = RenderOptions {
        gender,
        show_pin_labels: false,
        ..Default::default()
    };
    opts.body(&ui.painter_at(area), area, def, None, theme(ui, false));
}

impl RenderOptions {
    fn body(
        &self,
        p: &egui::Painter,
        avail: Rect,
        def: &ConnectorDef,
        profile: Option<&PinProfile>,
        th: CardTheme,
    ) -> Vec<PinHit> {
        let mirrored = mirror_x(self.gender, def.canonical_gender, self.face);
        let x_sign = if mirrored { -1.0_f32 } else { 1.0_f32 };
        let target_aspect = def.aspect.clamp(0.45, 3.6);
        let (body_w, body_h) = if avail.width() / avail.height() > target_aspect {
            let h = avail.height();
            (h * target_aspect, h)
        } else {
            let w = avail.width();
            (w, w / target_aspect)
        };
        let shell_rect = Rect::from_center_size(avail.center(), vec2(body_w * 0.94, body_h * 0.89));
        let socket = match def.gender_labels {
            GenderLabels::HEADER | GenderLabels::INLINE => self.gender == Gender::Plug,
            _ => self.gender == Gender::Receptacle,
        };
        let rear = self.face == ViewFace::Solder;
        let pin_area = Rect::from_center_size(
            avail.center(),
            vec2(shell_rect.width() * 0.84, shell_rect.height() * 0.78),
        );

        draw_shell(p, shell_rect, def, x_sign, socket, th);

        let (coords, pin_r) = contact_layout(def, pin_area, x_sign);
        let mut labels = Vec::new();
        let mut hits = Vec::with_capacity(def.pins.len());
        for (idx, (&pin_geom, &pos)) in def.pins.iter().zip(&coords).enumerate() {
            let mut role_col = profile.map_or_else(
                || th.text.lerp_to_gamma(th.shell_stroke, 0.34),
                |profile| profile.signals[idx].role.color(th.dark),
            );
            let active = self.paint_highlight(p, idx, pos, pin_r, th);
            let dim = self.dim_unhighlighted && !active;
            if dim {
                role_col = role_col.gamma_multiply(0.35);
            }

            draw_pin_shape(
                p,
                pos,
                pin_r,
                PinPaint {
                    shape: pin_geom.shape,
                    fill: role_col,
                    socket,
                    rear,
                    x_sign,
                    active,
                    th,
                },
            );

            if self.show_pin_labels {
                labels.push((idx, active, dim));
            }

            hits.push(PinHit {
                pin: idx,
                center: pos,
                hit_radius: (pin_r + 5.0).max(8.0),
            });
        }

        if self.show_pin_labels {
            draw_numbers(p, avail, def, th, &coords, labels, pin_r);
        }
        hits
    }

    /// A selected contact takes priority over its cable or checklist color.
    fn paint_highlight(
        &self,
        p: &egui::Painter,
        idx: usize,
        pos: Pos2,
        radius: f32,
        th: CardTheme,
    ) -> bool {
        if self.selected_pin == Some(idx) {
            p.circle(
                pos,
                radius + 5.5,
                th.accent.gamma_multiply(0.24),
                Stroke::new(2.4, th.accent),
            );
        } else if let Some(&(_, color)) = self.highlighted_pins.iter().find(|(pin, _)| *pin == idx)
        {
            p.circle(
                pos,
                radius + 4.5,
                color.gamma_multiply(0.22),
                Stroke::new(2.2, color),
            );
        } else if self.hovered_pin == Some(idx) {
            p.circle_stroke(pos, radius + 4., Stroke::new(1.8, th.text));
        } else {
            return false;
        }
        true
    }
}

fn contact_layout(def: &ConnectorDef, pin_area: Rect, x_sign: f32) -> (Vec<Pos2>, f32) {
    // Screen positions for every pin
    let coords: Vec<Pos2> = def
        .pins
        .iter()
        .map(|pin| {
            let nx = pin.x * x_sign;
            pos2(
                pin_area.center().x + nx * pin_area.width() * 0.5,
                pin_area.center().y + pin.y * pin_area.height() * 0.5,
            )
        })
        .collect();

    // Compute nearest neighbor distance to size pins and decide label layout without collisions
    let mut min_dist = (pin_area.width().min(pin_area.height()) * 0.28).max(8.0);
    for i in 0..coords.len() {
        for j in (i + 1)..coords.len() {
            let d = coords[i].distance(coords[j]);
            if d > 0.5 {
                min_dist = min_dist.min(d);
            }
        }
    }
    let pin_r = (min_dist * CONTACT_RADIUS_FRACTION).clamp(1.25, 14.0);
    (coords, pin_r)
}

fn card_labels(
    p: &egui::Painter,
    rect: Rect,
    opts: &RenderOptions,
    def: &ConnectorDef,
    mirrored: bool,
    th: CardTheme,
) {
    let side = match (def.gender_labels, opts.gender) {
        (GenderLabels::INLINE, gender) => def.gender_labels.label(gender),
        (GenderLabels::HEADER, Gender::Plug) => "Cable plug",
        (GenderLabels::HEADER, Gender::Receptacle) => "Board header",
        (GenderLabels::CARD, Gender::Plug) => "Card",
        (GenderLabels::CARD, Gender::Receptacle) => "Host slot",
        (_, Gender::Plug) => "Plug",
        (_, Gender::Receptacle) => "Socket",
    };
    let face = match opts.face {
        ViewFace::Mating => "Mating face",
        ViewFace::Solder => "Rear view",
    };
    let title = opts
        .title
        .clone()
        .unwrap_or_else(|| format!("{face} · {side}"));
    let header = rect.shrink(9.);
    let ink = if opts.emphasized_border {
        th.accent
    } else {
        th.text
    };
    p.with_clip_rect(header).text(
        header.left_top(),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(13.),
        ink,
    );
    let footer = if opts.title.is_some() {
        format!("{} · {side} · {face}", def.short_name)
    } else if matches!(def.outline, OutlineKind::TrsDiagram { .. }) {
        "Side schematic".to_owned()
    } else if mirrored {
        "Mirrored pin order".to_owned()
    } else {
        "Reference pin order".to_owned()
    };
    p.text(
        rect.center_bottom() - vec2(0., 6.),
        Align2::CENTER_BOTTOM,
        footer,
        FontId::proportional(11.),
        th.weak,
    );
}

fn draw_numbers(
    p: &egui::Painter,
    avail: Rect,
    def: &ConnectorDef,
    th: CardTheme,
    coords: &[Pos2],
    mut labels: Vec<(usize, bool, bool)>,
    pin_r: f32,
) {
    // Place numbers outside the metal contacts. Prefer the selected pins on
    // dense headers, where not every number fits at this scale.
    labels.sort_by_key(|(_, active, _)| !*active);
    let mut occupied: Vec<_> = coords
        .iter()
        .map(|c| Rect::from_center_size(*c, vec2(2., 2.) * (pin_r + 1.)))
        .collect();
    // Use one size for the row, including the widest numbers (e.g. A10–A12).
    // The radius is 34% of the closest contact pitch up to its 14px cap.
    let columns = def
        .pins
        .iter()
        .map(|pin| pin.number.chars().count())
        .max()
        .unwrap_or(1);
    let label_width = pin_r / CONTACT_RADIUS_FRACTION - 2.;
    let font = FontId::monospace(
        (pin_r * 1.6)
            .min(label_width / (columns as f32 * 0.63))
            .clamp(9., 13.),
    );
    for (idx, active, dimmed) in labels {
        let pin = def.pins[idx];
        let y = if pin.y < 0. || (pin.y == 0. && idx.is_multiple_of(2)) {
            -1.
        } else {
            1.
        };
        let fg = if dimmed { th.weak } else { th.text };
        let galley = p.layout_no_wrap(pin.number.into(), font.clone(), fg);
        let offset = pin_r + if active { 6. } else { 3. };
        let size = galley.size();
        let dy = y * (offset + size.y * 0.5);
        let dx = offset + size.x * 0.5;
        for step in [vec2(0., dy), vec2(0., -dy), vec2(dx, 0.), vec2(-dx, 0.)] {
            let r = Rect::from_center_size(coords[idx] + step, size);
            if avail.contains_rect(r) && !occupied.iter().any(|o| o.intersects(r)) {
                occupied.push(r.expand(1.));
                p.rect_filled(r.expand(1.), 2., th.shell_cavity);
                p.galley(r.min, galley, fg);
                break;
            }
        }
    }
}

struct PinPaint {
    shape: PinShape,
    fill: Color32,
    socket: bool,
    rear: bool,
    x_sign: f32,
    active: bool,
    th: CardTheme,
}

fn draw_pin_shape(p: &egui::Painter, pos: Pos2, r: f32, style: PinPaint) {
    let PinPaint {
        shape,
        fill,
        socket,
        rear,
        x_sign,
        active,
        th,
    } = style;
    let border = Stroke::new(
        if active { 1.6 } else { 1.0 },
        if active { th.text } else { th.shell_stroke },
    );
    match shape {
        PinShape::MissingKey => {
            p.circle(
                pos,
                r * 0.85,
                th.shell_cavity,
                Stroke::new(1.0, th.weak.gamma_multiply(0.5)),
            );
            let d = r * 0.45;
            p.line_segment(
                [pos - vec2(d, d), pos + vec2(d, d)],
                (1.0, th.weak.gamma_multiply(0.6)),
            );
            p.line_segment(
                [pos + vec2(-d, d), pos + vec2(d, -d)],
                (1.0, th.weak.gamma_multiply(0.6)),
            );
        }
        PinShape::Round => {
            p.circle(pos, r, fill, border);
            if rear {
                p.circle(pos, r * 0.66, th.shell_cavity, (1., th.text));
                p.hline((pos.x - r * 0.45)..=(pos.x + r * 0.45), pos.y, (2., fill));
            } else if socket {
                p.circle(pos, r * 0.63, Color32::from_gray(15), (1., th.shell_stroke));
            } else {
                p.circle_filled(
                    pos - vec2(r * 0.12, r * 0.12),
                    r * 0.66,
                    fill.lerp_to_gamma(Color32::WHITE, 0.45),
                );
                p.circle_filled(pos - vec2(r * 0.32, r * 0.32), r * 0.22, Color32::WHITE);
            }
        }
        PinShape::Square | PinShape::KeyedSquare | PinShape::Pad | PinShape::Blade => {
            let size = match shape {
                PinShape::Pad => vec2(1.45, 2.45),
                PinShape::Blade => vec2(1.52, 2.5),
                _ => vec2(2.05, 2.05),
            } * r;
            p.rect(
                Rect::from_center_size(pos, size),
                1.,
                fill,
                border,
                StrokeKind::Inside,
            );
        }
        PinShape::KeyedChamfer => {
            let s = r * 0.96;
            let ch = s * 0.45;
            let pts = vec![
                pos + vec2(-s * x_sign, -s),
                pos + vec2((s - ch) * x_sign, -s),
                pos + vec2(s * x_sign, -s + ch),
                pos + vec2(s * x_sign, s),
                pos + vec2(-s * x_sign, s),
            ];
            p.add(Shape::convex_polygon(pts, fill, border));
        }
    }
    if !matches!(shape, PinShape::Round | PinShape::MissingKey) {
        let detail = if socket {
            Color32::from_gray(23)
        } else {
            fill.lerp_to_gamma(Color32::WHITE, 0.75)
        };
        let size = if rear {
            vec2(0.6, 1.4)
        } else {
            vec2(0.88, 0.88)
        };
        p.rect_filled(Rect::from_center_size(pos, size * r), 0.5, detail);
    }
}

fn draw_shell(
    p: &egui::Painter,
    rect: Rect,
    def: &ConnectorDef,
    x_sign: f32,
    socket: bool,
    th: CardTheme,
) {
    let outline = def.outline;
    let border = Stroke::new(1.8, th.shell_stroke);
    match outline {
        OutlineKind::DSub => {
            let shell = rect.shrink2(vec2(rect.width() * 0.066, rect.height() * 0.06));
            let flange = Rect::from_center_size(
                rect.center(),
                vec2(rect.width() * 1.04, rect.height() * 0.57),
            );
            p.rect(flange, 8., th.shell_fill, border, StrokeKind::Inside);
            for sign in [-1., 1.] {
                let r = (rect.width() * 0.03).min(10.);
                let mount = rect.center() + vec2(sign * rect.width() * 0.478, 0.);
                p.circle(mount, r, th.shell_stroke, (1., th.text));
                p.circle_filled(mount, r * 0.56, th.shell_cavity);
            }
            let frame = |r: Rect, fill, stroke| {
                let cut = r.width() * 0.075;
                p.add(Shape::convex_polygon(
                    vec![
                        r.left_top(),
                        r.right_top(),
                        r.right_bottom() - vec2(cut, 0.),
                        r.left_bottom() + vec2(cut, 0.),
                    ],
                    fill,
                    stroke,
                ));
            };
            frame(shell, th.shell_fill, border);
            frame(
                shell.shrink(if socket { 4. } else { 8. }),
                th.shell_cavity,
                Stroke::new(1., th.shell_stroke),
            );
        }
        OutlineKind::Circular {
            notch_top,
            latch_top,
        } => {
            circular_shell(p, rect, socket, notch_top, latch_top, th);
        }
        OutlineKind::IdcHeader {
            notch_top,
            red_stripe_bottom,
        } => {
            p.rect(rect, 4.0, th.shell_fill, border, StrokeKind::Inside);
            let inner = rect.shrink2(vec2(rect.width() * 0.08, rect.height() * 0.06));
            p.rect(
                inner,
                2.0,
                th.shell_cavity,
                Stroke::new(1.0, th.shell_stroke.gamma_multiply(0.6)),
                StrokeKind::Inside,
            );
            if notch_top {
                let notch = Rect::from_center_size(
                    pos2(rect.center().x, rect.top() + 3.5),
                    vec2(rect.width() * 0.24, 6.0),
                );
                p.rect_filled(notch, 1.5, th.shell_stroke);
            }
            if red_stripe_bottom {
                let stripe = Rect::from_min_max(
                    pos2(rect.left() + 4.0, rect.bottom() - 7.0),
                    pos2(rect.right() - 4.0, rect.bottom() - 2.0),
                );
                p.rect_filled(stripe, 1.5, Color32::from_rgb(220, 62, 58));
                p.text(
                    pos2(rect.center().x, rect.bottom() - 9.0),
                    Align2::CENTER_BOTTOM,
                    "RED STRIPE (-12V / Pin 1)",
                    FontId::proportional(9.0),
                    Color32::from_rgb(228, 86, 80),
                );
            }
        }
        OutlineKind::UsbShell { oval, tongue_top } => {
            usb_shell(p, rect, def.id, oval, tongue_top, socket, th);
        }
        OutlineKind::AtxHousing {
            latch_top,
            has_sense_row,
        } => {
            p.rect(rect, 4.0, th.shell_fill, border, StrokeKind::Inside);
            let sign = if latch_top { -1. } else { 1. };
            let latch = Rect::from_center_size(
                rect.center() + vec2(0., sign * rect.height() * 0.49),
                vec2(rect.width() * 0.23, rect.height() * 0.15),
            );
            p.rect(latch, 2., th.shell_fill, border, StrokeKind::Inside);
            let inset = rect.shrink2(vec2(6., rect.height() * 0.1));
            p.rect(
                inset,
                2.,
                th.shell_cavity,
                (1., th.shell_stroke),
                StrokeKind::Inside,
            );
            if socket {
                for y in [-2., 2.] {
                    p.hline(
                        latch.shrink(3.).x_range(),
                        latch.center().y + y,
                        (1., th.shell_stroke),
                    );
                }
            }
            if has_sense_row {
                p.hline(latch.x_range(), inset.top() + inset.height() * 0.29, border);
            }
        }
        OutlineKind::CardEdge { notch_top_left } => {
            let cut = if notch_top_left {
                rect.width().min(rect.height()) * 0.16
            } else {
                0.
            };
            let body = chamfered(rect, cut, 0., x_sign, th.shell_fill, border);
            p.add(body);
            if socket {
                p.rect(
                    rect.shrink2(rect.size() * 0.10),
                    3.,
                    th.shell_cavity,
                    border,
                    StrokeKind::Inside,
                );
            } else {
                let band = Rect::from_center_size(
                    rect.center() + vec2(0., rect.height() * 0.18),
                    rect.size() * vec2(0.79, 0.24),
                );
                p.rect_filled(band, 3., th.shell_cavity);
                p.text(
                    band.center(),
                    Align2::CENTER_CENTER,
                    def.short_name,
                    FontId::proportional(12.),
                    th.weak,
                );
            }
        }
        OutlineKind::ModularJack { tab_bottom } => {
            let inner = rect.shrink2(rect.size() * 0.08);
            let sign = if tab_bottom { 1. } else { -1. };
            p.rect(rect, 4., th.shell_fill, border, StrokeKind::Inside);
            p.rect(inner, 2., th.shell_cavity, border, StrokeKind::Inside);
            for (width, y) in [(0.52, 0.39), (0.30, 0.44)] {
                let tab = Rect::from_center_size(
                    rect.center() + vec2(0., sign * rect.height() * y),
                    rect.size() * vec2(width, 0.12),
                );
                p.rect_filled(
                    tab,
                    1.,
                    if socket {
                        th.shell_cavity
                    } else {
                        th.shell_stroke
                    },
                );
            }
            for pin in def.pins {
                let x = rect.center().x + x_sign * pin.x * rect.width() * 0.42;
                p.vline(
                    x,
                    (rect.top() + 0.11 * rect.height())..=(rect.center().y + 0.12 * rect.height()),
                    (rect.width() * 0.028, th.shell_stroke),
                );
            }
        }
        OutlineKind::TrsDiagram { rings } => {
            phone_shell(p, rect, rings, x_sign, socket, th);
        }
        OutlineKind::DisplayShell(kind) => display_shell(p, rect, kind, x_sign, socket, th),
        OutlineKind::SataLKey => {
            p.rect(rect, 4., th.shell_fill, border, StrokeKind::Inside);
            let x = rect.center().x - x_sign * rect.width() * 0.40;
            let y = rect.center().y;
            let key = vec![
                pos2(x, y + rect.height() * 0.24),
                pos2(x, y),
                pos2(rect.center().x + x_sign * rect.width() * 0.40, y),
            ];
            p.add(Shape::line(
                key,
                (
                    rect.height() * 0.28,
                    if socket {
                        th.shell_cavity
                    } else {
                        th.shell_stroke
                    },
                ),
            ));
        }
        OutlineKind::FirewireKeyed { slant_top_right } => {
            let cut = if slant_top_right {
                rect.height() * 0.25
            } else {
                0.
            };
            p.add(chamfered(rect, cut, 0., -x_sign, th.shell_fill, border));
            if socket {
                p.rect_filled(rect.shrink2(rect.size() * 0.16), 4., th.shell_cavity);
            }
        }
        OutlineKind::TerminalBlock => {
            p.rect(rect, 4., th.shell_fill, border, StrokeKind::Inside);
            p.rect_filled(
                rect.shrink2(rect.size() * vec2(0.06, 0.16)),
                3.,
                th.shell_cavity,
            );
            if def.gender_labels == GenderLabels::STANDARD {
                // Separate terminal bays and screw heads for the pluggable RS blocks.
                let pitch = rect.width() * 0.42 * (def.pins[1].x - def.pins[0].x);
                let radius = (pitch * 0.18).min(rect.height() * 0.08);
                for pin in def.pins {
                    let x = rect.center().x + pin.x * rect.width() * 0.42;
                    let head = pos2(x, rect.top() + rect.height() * 0.12);
                    p.circle(head, radius, th.shell_stroke, (1., th.shell_cavity));
                    let d = vec2(0.5, -0.5) * radius;
                    p.line_segment([head - d, head + d], (1.5, th.shell_cavity));
                    let bay = Rect::from_center_size(
                        pos2(x, rect.center().y),
                        vec2(pitch * 0.87, rect.height() * 0.54),
                    );
                    p.rect(bay, 3., th.shell_fill, border, StrokeKind::Inside);
                }
            }
        }
    }
}

fn circular_shell(
    p: &egui::Painter,
    rect: Rect,
    socket: bool,
    notch_top: bool,
    latch_top: bool,
    th: CardTheme,
) {
    let border = Stroke::new(1.8, th.shell_stroke);
    let radius = rect.width().min(rect.height()) * 0.50;
    let c = rect.center();
    let rim = th.shell_stroke;
    p.circle(c, radius, th.shell_fill, border);
    p.circle(c, radius * 0.94, th.shell_cavity, (1., rim));
    p.circle(
        c,
        radius * 0.84,
        if socket {
            th.shell_fill
        } else {
            th.shell_cavity
        },
        (2., rim),
    );
    let sign = if notch_top || latch_top { -1. } else { 1. };
    let key = c + vec2(0., sign * radius * 0.875);
    if latch_top {
        let latch = Rect::from_center_size(key, vec2(radius * 0.55, radius * 0.22));
        p.rect(
            latch,
            3.,
            if socket { rim } else { th.shell_cavity },
            border,
            StrokeKind::Inside,
        );
        if socket {
            p.hline(latch.shrink(4.).x_range(), key.y, (2., th.shell_cavity));
        }
    } else {
        p.circle(
            key,
            radius * 0.105,
            if socket { th.shell_cavity } else { rim },
            (1.4, rim),
        );
        p.rect_filled(
            Rect::from_center_size(
                key + vec2(0., sign * radius * 0.06),
                vec2(radius * 0.19, radius * 0.13),
            ),
            1.,
            if socket { th.shell_cavity } else { rim },
        );
    }
}

fn phone_shell(p: &egui::Painter, r: Rect, rings: u8, sign: f32, socket: bool, th: CardTheme) {
    // Side projection. Keep the contact markers centered on their bands
    // when the view is reversed, including the two-conductor TS branch.
    let at = |x: f32, y: f32| r.center() + vec2(sign * x * r.width(), y * r.height());
    let block = |a, b, h: f32, fill| {
        p.rect(
            Rect::from_two_pos(at(a, -h), at(b, h)),
            2.,
            fill,
            (1.2, th.shell_stroke),
            StrokeKind::Inside,
        );
    };
    let metal = th.shell_stroke.lerp_to_gamma(th.text, 0.24);
    if socket {
        block(-0.39, 0.42, 0.32, th.shell_fill);
        block(-0.48, -0.37, 0.36, metal);
        block(-0.5, 0.36, 0.13, th.shell_cavity);
        for i in 0..rings + 2 {
            let x = 0.26 - (i as f32 * 0.52 / (rings + 1) as f32);
            p.add(Shape::line(
                vec![at(x - 0.06, -0.31), at(x, -0.08), at(x + 0.06, -0.19)],
                (2.5, metal),
            ));
            block(x - 0.016, x + 0.016, 0.20, th.shell_stroke);
        }
        return;
    }
    block(0.34, 0.5, 0.22, th.shell_fill);
    block(0.36, 0.405, 0.25, metal);
    for x in [0.43, 0.45, 0.47] {
        p.line_segment([at(x, -0.18), at(x, 0.18)], (1., th.shell_stroke));
    }
    block(-0.32, 0.35, 0.13, metal);
    p.add(Shape::convex_polygon(
        vec![
            at(-0.5, 0.),
            at(-0.43, -0.15),
            at(-0.32, -0.088),
            at(-0.32, 0.088),
            at(-0.43, 0.15),
        ],
        metal,
        (1., th.shell_stroke),
    ));
    p.line_segment([at(-0.32, -0.09), at(0.34, -0.09)], (1.5, th.text));
    let bands: &[f32] = match rings {
        0 => &[-0.10],
        1 => &[-0.122, 0.122],
        _ => &[-0.185, 0., 0.185],
    };
    for &x in bands {
        p.line_segment(
            [at(x, -0.133), at(x, 0.133)],
            (r.width() * 0.022, Color32::from_gray(27)),
        );
    }
}

fn usb_shell(
    p: &egui::Painter,
    rect: Rect,
    id: &str,
    oval: bool,
    tongue_top: bool,
    socket: bool,
    th: CardTheme,
) {
    let rim = if socket { 2. } else { 4. };
    let border = Stroke::new(rim, th.shell_stroke);
    let c = rect.center();
    let block = |size: egui::Vec2| Rect::from_center_size(c, rect.size() * size);
    let tongue = if id.ends_with("_3") {
        Color32::from_rgb(48, 100, 175)
    } else {
        th.shell_fill
    };
    match id {
        "usb_b_2" | "usb_b_3" | "molex_4" => {
            let cut = rect.height() * 0.18;
            let points = vec![
                rect.left_bottom(),
                rect.left_top() + vec2(0., cut),
                rect.left_top() + vec2(cut, 0.),
                rect.right_top() - vec2(cut, 0.),
                rect.right_top() + vec2(0., cut),
                rect.right_bottom(),
            ];
            p.add(Shape::convex_polygon(points, th.shell_cavity, border));
            if id == "usb_b_3" {
                p.hline(rect.x_range(), rect.top() + rect.height() * 0.31, border);
            }
            if socket && id != "molex_4" {
                p.rect_filled(block(vec2(0.52, 0.28)), 3., tongue);
            }
        }
        "usb_mini_b" | "usb_micro_b_2" | "usb_micro_b_3" => {
            let h = rect.height() * if id == "usb_mini_b" { 0.39 } else { 0.27 };
            let corner = h * 0.55;
            let points = vec![
                pos2(rect.left(), c.y - h),
                pos2(rect.right(), c.y - h),
                pos2(rect.right(), c.y),
                pos2(rect.right() - corner, c.y + h),
                pos2(rect.left() + corner, c.y + h),
                pos2(rect.left(), c.y),
            ];
            p.add(Shape::convex_polygon(points, th.shell_cavity, border));
            if socket {
                p.rect_filled(block(vec2(0.83, 0.18)), 2., tongue);
            }
            if id == "usb_micro_b_3" {
                p.vline(c.x, (c.y - h)..=(c.y + h), border);
            }
        }
        _ => {
            let radius = if oval { rect.height() / 2. } else { 3. };
            p.rect(rect, radius, th.shell_cavity, border, StrokeKind::Inside);
            if oval {
                if socket {
                    p.rect(
                        block(vec2(0.79, 0.29)),
                        9.,
                        tongue,
                        (1., th.shell_stroke),
                        StrokeKind::Inside,
                    );
                } else {
                    p.rect_stroke(
                        block(vec2(0.91, 0.72)),
                        radius * 0.72,
                        (4., th.shell_fill),
                        StrokeKind::Inside,
                    );
                }
            } else {
                let side = if tongue_top == socket { -1. } else { 1. };
                p.rect_filled(
                    block(vec2(0.86, 0.34)).translate(vec2(0., side * rect.height() * 0.20)),
                    2.,
                    tongue,
                );
            }
        }
    }
}

// Cut one corner and reflect the polygon along with the contact grid.
fn chamfered(r: Rect, top: f32, bottom: f32, sign: f32, fill: Color32, border: Stroke) -> Shape {
    let mut pts = vec![
        r.left_top() + vec2(top, 0.),
        r.right_top(),
        r.right_bottom() - vec2(0., bottom),
        r.right_bottom() - vec2(bottom, 0.),
        r.left_bottom(),
        r.left_top() + vec2(0., top),
    ];
    if sign < 0. {
        for pt in &mut pts {
            pt.x = 2. * r.center().x - pt.x;
        }
    }
    pts.dedup();
    if pts.first() == pts.last() {
        pts.pop();
    }
    Shape::convex_polygon(pts, fill, border)
}

fn display_shell(
    p: &egui::Painter,
    rect: Rect,
    kind: DisplayOutline,
    sign: f32,
    socket: bool,
    th: CardTheme,
) {
    let border = Stroke::new(if socket { 2. } else { 4. }, th.shell_stroke);
    let center = rect.center();
    let cut = rect.height() * 0.24;
    match kind {
        DisplayOutline::Hdmi => {
            let pts = vec![
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom() - vec2(0., cut),
                rect.right_bottom() - vec2(cut, 0.),
                rect.left_bottom() + vec2(cut, 0.),
                rect.left_bottom() - vec2(0., cut),
            ];
            p.add(Shape::convex_polygon(pts, th.shell_cavity, border));
        }
        DisplayOutline::DisplayPort | DisplayOutline::Scart => {
            p.add(chamfered(rect, 0., cut, sign, th.shell_cavity, border));
        }
        DisplayOutline::Dvi => {
            p.rect(rect, 4., th.shell_fill, border, StrokeKind::Inside);
            let x = center.x + 0.31 * rect.width() * sign;
            p.vline(x, rect.shrink(8.).y_range(), border);
            return;
        }
        DisplayOutline::FpcRibbon => {
            p.rect(rect, 3., th.shell_fill, border, StrokeKind::Inside);
            let strip = Rect::from_center_size(center, rect.size() * vec2(0.90, 0.62));
            p.rect_filled(strip, 1., th.shell_cavity);
            let edge = if socket {
                rect.top() + rect.height() * 0.10
            } else {
                rect.bottom() - rect.height() * 0.10
            };
            p.rect_filled(
                Rect::from_center_size(pos2(center.x, edge), rect.size() * vec2(0.82, 0.12)),
                1.,
                th.shell_stroke,
            );
            return;
        }
        DisplayOutline::MiniDisplayPort => {
            p.rect(rect, 3., th.shell_cavity, border, StrokeKind::Inside);
        }
    }
    let tongue = Rect::from_center_size(center, rect.size() * vec2(0.86, 0.30));
    if socket {
        p.rect_filled(tongue, 2., th.shell_fill);
    } else {
        p.rect_stroke(tongue, 2., (1., th.shell_stroke), StrokeKind::Inside);
    }
}

#[test]
fn usb_c_shows_all_contact_numbers_at_normal_card_size() {
    let def = clip_harness::catalog::find_connector("usb_c").unwrap();
    let out = clip_ui::test_support::run_frame(
        &egui::Context::default(),
        egui::RawInput::default(),
        |ctx| {
            ctx.root_ui(|ui| {
                let rect = Rect::from_min_size(Pos2::ZERO, vec2(426., 256.));
                draw_connector(
                    ui,
                    rect,
                    def,
                    &def.profiles[0],
                    &RenderOptions {
                        selected_pin: Some(0),
                        ..Default::default()
                    },
                );
            });
        },
    );
    for pin in def.pins {
        assert!(
            out.shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == pin.number)),
            "missing {}",
            pin.number
        );
    }
}
