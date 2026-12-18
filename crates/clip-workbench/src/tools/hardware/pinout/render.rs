//! Physical dual-face vector connector renderer for Inspector, Cable Builder, and Continuity Checklist.

use super::model::{
    ConnectorDef, DisplayOutline, Gender, OutlineKind, PinProfile, PinShape, ViewFace, mirror_x,
};
use crate::tools::view;
use egui::{Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

#[derive(Clone, Debug)]
pub(super) struct RenderOptions {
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
pub(super) struct PinHit {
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
    let accent = ui.visuals().selection.stroke.color;
    CardTheme {
        dark,
        card_bg: view::plot_bg(ui),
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

pub(super) fn draw_connector(
    ui: &Ui,
    rect: Rect,
    def: &ConnectorDef,
    profile: &PinProfile,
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
    let x_sign = if mirrored { -1.0_f32 } else { 1.0_f32 };

    // Top badge row inside card
    let header_y = rect.top() + 8.0;
    let face_text = match opts.face {
        ViewFace::Mating => "Mating face",
        ViewFace::Solder => "Solder / rear side",
    };
    let title_str = match &opts.title {
        Some(t) => format!("{t} · {face_text}"),
        None => format!("{face_text} · {}", def.gender_labels.label(opts.gender)),
    };
    p.text(
        pos2(rect.left() + 10.0, header_y),
        Align2::LEFT_TOP,
        title_str,
        FontId::proportional(11.5),
        if opts.emphasized_border {
            th.accent
        } else {
            th.text
        },
    );

    if opts.emphasized_border {
        p.text(
            pos2(rect.right() - 10.0, header_y),
            Align2::RIGHT_TOP,
            "Looking here",
            FontId::proportional(10.5),
            th.accent,
        );
    } else if mirrored {
        p.text(
            pos2(rect.right() - 10.0, header_y),
            Align2::RIGHT_TOP,
            "Mirrored ↔",
            FontId::proportional(10.5),
            th.weak,
        );
    }

    // Reserve footer note for view clarity
    let footer_h = 18.0;
    p.text(
        pos2(rect.center().x, rect.bottom() - 5.0),
        Align2::CENTER_BOTTOM,
        match (opts.face, opts.gender) {
            (ViewFace::Mating, Gender::Plug) => "Looking straight into plug pins",
            (ViewFace::Mating, Gender::Receptacle) => "Looking straight into socket / header",
            (ViewFace::Solder, Gender::Plug) => "Looking at rear solder cups / wire entry",
            (ViewFace::Solder, Gender::Receptacle) => "Looking at rear solder tails / PCB back",
        },
        FontId::proportional(10.0),
        th.weak,
    );

    // Body draw box respecting connector aspect ratio
    let avail = Rect::from_min_max(
        pos2(rect.left() + 14.0, rect.top() + 28.0),
        pos2(rect.right() - 14.0, rect.bottom() - footer_h - 4.0),
    );
    if avail.width() < 24.0 || avail.height() < 24.0 {
        return Vec::new();
    }

    let target_aspect = def.aspect.clamp(0.45, 3.6);
    let (body_w, body_h) = if avail.width() / avail.height() > target_aspect {
        let h = avail.height();
        (h * target_aspect, h)
    } else {
        let w = avail.width();
        (w, w / target_aspect)
    };
    let shell_rect = Rect::from_center_size(avail.center(), vec2(body_w * 0.92, body_h * 0.84));
    let pin_area = Rect::from_center_size(
        avail.center(),
        vec2(shell_rect.width() * 0.84, shell_rect.height() * 0.78),
    );

    draw_shell(&p, shell_rect, def.outline, x_sign, opts.gender, th);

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
    let pin_r = (min_dist * 0.34).clamp(3.2, 14.0);
    let single_row_dense = def.pins.len() >= 20 && def.pins.iter().all(|g| g.y.abs() < 0.15);

    let mut hits = Vec::with_capacity(def.pins.len());
    for (idx, (&pin_geom, &pos)) in def.pins.iter().zip(&coords).enumerate() {
        let sig = &profile.signals[idx];
        let mut role_col = sig.role.color(th.dark);
        let highlight = opts
            .highlighted_pins
            .iter()
            .find(|(hi, _)| *hi == idx)
            .map(|(_, c)| *c);
        let is_selected = opts.selected_pin == Some(idx);
        let is_hovered = opts.hovered_pin == Some(idx);
        let active = is_selected || is_hovered || highlight.is_some();

        if opts.dim_unhighlighted && !active {
            role_col = role_col.gamma_multiply(0.35);
        }

        // Outer glow / ring for selected, hovered, or active checklist/cable pins
        if is_selected {
            p.circle(
                pos,
                pin_r + 5.5,
                th.accent.gamma_multiply(0.24),
                Stroke::new(2.4, th.accent),
            );
        } else if let Some(hc) = highlight {
            p.circle(
                pos,
                pin_r + 4.5,
                hc.gamma_multiply(0.22),
                Stroke::new(2.2, hc),
            );
        } else if is_hovered {
            p.circle_stroke(pos, pin_r + 4.0, Stroke::new(1.8, th.text));
        }

        draw_pin_shape(
            &p,
            pos,
            pin_r,
            PinPaint {
                shape: pin_geom.shape,
                fill: role_col,
                gender: opts.gender,
                x_sign,
                active,
                th,
            },
        );

        if opts.show_pin_labels {
            let label_col = if is_selected || highlight.is_some() {
                th.text
            } else if opts.dim_unhighlighted {
                th.weak.gamma_multiply(0.5)
            } else {
                th.text
            };
            if single_row_dense {
                // Stagger above/below so 30/40-pin rows stay readable without colliding
                let above = idx.is_multiple_of(2);
                let dy = if above { -(pin_r + 7.5) } else { pin_r + 7.5 };
                let font_px = if def.pins.len() >= 36 { 8.0 } else { 9.0 };
                p.text(
                    pos2(pos.x, pos.y + dy),
                    Align2::CENTER_CENTER,
                    pin_geom.number,
                    FontId::monospace(font_px),
                    label_col,
                );
            } else if pin_r >= 7.5 && pin_geom.number.len() <= 3 {
                p.text(
                    pos,
                    Align2::CENTER_CENTER,
                    pin_geom.number,
                    FontId::monospace((pin_r * 1.05).clamp(8.0, 12.0)),
                    if pin_geom.shape == PinShape::MissingKey {
                        th.weak
                    } else if th.dark {
                        Color32::from_rgb(18, 20, 24)
                    } else {
                        Color32::WHITE
                    },
                );
            } else {
                // Compact label near pin for dense dual-row (CF-50, IDE-44, DVI, HDMI)
                let below = pin_geom.y > 0.0;
                let dy = if below { pin_r + 6.0 } else { -(pin_r + 6.0) };
                if def.pins.len() <= 28 || idx.is_multiple_of(2) || active {
                    p.text(
                        pos2(pos.x, pos.y + dy),
                        Align2::CENTER_CENTER,
                        pin_geom.number,
                        FontId::monospace(if def.pins.len() > 28 { 8.0 } else { 9.0 }),
                        label_col,
                    );
                }
            }
        }

        hits.push(PinHit {
            pin: idx,
            center: pos,
            hit_radius: (pin_r + 5.0).max(8.0),
        });
    }

    hits
}

struct PinPaint {
    shape: PinShape,
    fill: Color32,
    gender: Gender,
    x_sign: f32,
    active: bool,
    th: CardTheme,
}

fn draw_pin_shape(p: &egui::Painter, pos: Pos2, r: f32, style: PinPaint) {
    let PinPaint {
        shape,
        fill,
        gender,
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
            if matches!(gender, Gender::Receptacle) {
                p.circle_filled(pos, (r * 0.36).max(1.2), th.shell_cavity);
            }
        }
        PinShape::Square => {
            let rect = Rect::from_center_size(pos, vec2(r * 1.9, r * 1.9));
            p.rect(rect, 2.0, fill, border, StrokeKind::Inside);
        }
        PinShape::Pad => {
            let rect = Rect::from_center_size(pos, vec2(r * 1.5, r * 2.1));
            p.rect(rect, 2.0, fill, border, StrokeKind::Inside);
        }
        PinShape::Blade => {
            let rect = Rect::from_center_size(pos, vec2(r * 1.65, r * 2.2));
            p.rect(rect, 1.5, fill, border, StrokeKind::Inside);
        }
        PinShape::KeyedSquare => {
            let rect = Rect::from_center_size(pos, vec2(r * 1.95, r * 1.95));
            p.rect(rect, 1.5, fill, border, StrokeKind::Inside);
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
}

fn draw_shell(
    p: &egui::Painter,
    rect: Rect,
    outline: OutlineKind,
    x_sign: f32,
    gender: Gender,
    th: CardTheme,
) {
    let border = Stroke::new(1.8, th.shell_stroke);
    match outline {
        OutlineKind::DSub => {
            let top = rect.width() * 0.50;
            let bot = rect.width() * 0.42;
            let pts = vec![
                pos2(rect.center().x - top, rect.top()),
                pos2(rect.center().x + top, rect.top()),
                pos2(rect.center().x + bot, rect.bottom()),
                pos2(rect.center().x - bot, rect.bottom()),
            ];
            p.add(Shape::convex_polygon(pts, th.shell_fill, border));
            let inset = Rect::from_center_size(
                rect.center(),
                vec2(rect.width() * 0.80, rect.height() * 0.78),
            );
            p.rect(
                inset,
                6.0,
                th.shell_cavity,
                Stroke::new(1.0, th.shell_stroke.gamma_multiply(0.6)),
                StrokeKind::Inside,
            );
        }
        OutlineKind::Circular {
            notch_top,
            latch_top,
        } => {
            let radius = rect.width().min(rect.height()) * 0.50;
            let c = rect.center();
            p.circle(c, radius, th.shell_fill, border);
            p.circle(
                c,
                radius * 0.84,
                th.shell_cavity,
                Stroke::new(1.1, th.shell_stroke.gamma_multiply(0.6)),
            );
            let notch_y = if notch_top || latch_top {
                c.y - radius * 0.86
            } else {
                c.y + radius * 0.86
            };
            let nr = Rect::from_center_size(pos2(c.x, notch_y), vec2(radius * 0.28, radius * 0.18));
            p.rect_filled(nr, 2.0, th.shell_stroke);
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
            let corner = if oval { rect.height() * 0.45 } else { 5.0 };
            p.rect(rect, corner, th.shell_fill, border, StrokeKind::Inside);
            let inner = rect.shrink2(vec2(rect.width() * 0.06, rect.height() * 0.14));
            p.rect(
                inner,
                corner * 0.6,
                th.shell_cavity,
                Stroke::NONE,
                StrokeKind::Inside,
            );
            let tongue_y = if oval {
                inner.center().y
            } else if tongue_top {
                inner.top() + inner.height() * 0.26
            } else {
                inner.bottom() - inner.height() * 0.26
            };
            let tongue = Rect::from_center_size(
                pos2(inner.center().x, tongue_y),
                vec2(inner.width() * 0.90, inner.height() * 0.26),
            );
            p.rect_filled(
                tongue,
                2.0,
                if matches!(gender, Gender::Receptacle) {
                    Color32::from_rgb(56, 118, 200).gamma_multiply(0.45)
                } else {
                    th.shell_stroke.gamma_multiply(0.30)
                },
            );
        }
        OutlineKind::AtxHousing {
            latch_top,
            has_sense_row,
        } => {
            p.rect(rect, 4.0, th.shell_fill, border, StrokeKind::Inside);
            let latch_y = if latch_top {
                rect.top() - 4.0
            } else {
                rect.bottom() + 4.0
            };
            let latch = Rect::from_center_size(pos2(rect.center().x, latch_y), vec2(28.0, 8.0));
            p.rect(latch, 2.0, th.shell_fill, border, StrokeKind::Inside);
            p.text(
                pos2(rect.center().x, latch_y - 6.0),
                Align2::CENTER_BOTTOM,
                if has_sense_row {
                    "LATCH (SENSE SIDE)"
                } else {
                    "LATCH CLIP"
                },
                FontId::proportional(9.0),
                th.weak,
            );
        }
        OutlineKind::CardEdge { notch_top_left } => {
            let cut = if notch_top_left {
                rect.width().min(rect.height()) * 0.16
            } else {
                0.0
            };
            let pts = if notch_top_left && x_sign > 0.0 {
                vec![
                    pos2(rect.left() + cut, rect.top()),
                    pos2(rect.right(), rect.top()),
                    pos2(rect.right(), rect.bottom()),
                    pos2(rect.left(), rect.bottom()),
                    pos2(rect.left(), rect.top() + cut),
                ]
            } else if notch_top_left && x_sign < 0.0 {
                vec![
                    pos2(rect.left(), rect.top()),
                    pos2(rect.right() - cut, rect.top()),
                    pos2(rect.right(), rect.top() + cut),
                    pos2(rect.right(), rect.bottom()),
                    pos2(rect.left(), rect.bottom()),
                ]
            } else {
                vec![
                    rect.left_top(),
                    rect.right_top(),
                    rect.right_bottom(),
                    rect.left_bottom(),
                ]
            };
            p.add(Shape::convex_polygon(pts, th.shell_fill, border));
        }
        OutlineKind::ModularJack { tab_bottom } => {
            p.rect(rect, 4.0, th.shell_fill, border, StrokeKind::Inside);
            let inner = rect.shrink2(vec2(rect.width() * 0.08, rect.height() * 0.14));
            p.rect(
                inner,
                2.0,
                th.shell_cavity,
                Stroke::NONE,
                StrokeKind::Inside,
            );
            let tab_y = if tab_bottom {
                rect.bottom() - 2.0
            } else {
                rect.top() + 2.0
            };
            let tab = Rect::from_center_size(
                pos2(rect.center().x, tab_y),
                vec2(rect.width() * 0.28, 8.0),
            );
            p.rect(tab, 1.5, th.shell_fill, border, StrokeKind::Inside);
        }
        OutlineKind::TrsDiagram { rings } => {
            // Clean barrel cross-section with Tip, Ring(s), Sleeve markers.
            p.rect(
                rect.shrink2(vec2(0.0, rect.height() * 0.24)),
                6.0,
                th.shell_fill,
                border,
                StrokeKind::Inside,
            );
            let bands = if rings >= 2 { 3 } else { 2 };
            for i in 0..bands {
                let frac = (i as f32 + 1.0) / (bands as f32 + 1.0);
                let x = rect.left() + frac * rect.width();
                let band_x = if x_sign < 0.0 {
                    rect.right() - frac * rect.width()
                } else {
                    x
                };
                p.vline(
                    band_x,
                    (rect.top() + rect.height() * 0.24)..=(rect.bottom() - rect.height() * 0.24),
                    Stroke::new(3.0, Color32::from_rgb(28, 30, 34)),
                );
            }
        }
        OutlineKind::DisplayShell(kind) => match kind {
            DisplayOutline::Hdmi => {
                let cut = rect.height() * 0.24;
                let pts = vec![
                    pos2(rect.left(), rect.top()),
                    pos2(rect.right(), rect.top()),
                    pos2(rect.right(), rect.bottom() - cut),
                    pos2(rect.right() - cut, rect.bottom()),
                    pos2(rect.left() + cut, rect.bottom()),
                    pos2(rect.left(), rect.bottom() - cut),
                ];
                p.add(Shape::convex_polygon(pts, th.shell_fill, border));
            }
            DisplayOutline::DisplayPort => {
                let cut = rect.height() * 0.30;
                let pts = if x_sign > 0.0 {
                    vec![
                        rect.left_top(),
                        rect.right_top(),
                        pos2(rect.right(), rect.bottom() - cut),
                        pos2(rect.right() - cut, rect.bottom()),
                        rect.left_bottom(),
                    ]
                } else {
                    vec![
                        rect.left_top(),
                        rect.right_top(),
                        rect.right_bottom(),
                        pos2(rect.left() + cut, rect.bottom()),
                        pos2(rect.left(), rect.bottom() - cut),
                    ]
                };
                p.add(Shape::convex_polygon(pts, th.shell_fill, border));
            }
            DisplayOutline::MiniDisplayPort | DisplayOutline::Scart => {
                p.rect(rect, 5.0, th.shell_fill, border, StrokeKind::Inside);
            }
            DisplayOutline::Dvi => {
                p.rect(rect, 4.0, th.shell_fill, border, StrokeKind::Inside);
                let cross_x = rect.center().x + 0.31 * rect.width() * x_sign;
                p.vline(
                    cross_x,
                    (rect.top() + 8.0)..=(rect.bottom() - 8.0),
                    Stroke::new(1.0, th.shell_stroke.gamma_multiply(0.4)),
                );
            }
            DisplayOutline::FpcRibbon => {
                p.rect(rect, 3.0, th.shell_fill, border, StrokeKind::Inside);
                let strip = Rect::from_center_size(
                    rect.center(),
                    vec2(rect.width() * 0.94, rect.height() * 0.45),
                );
                p.rect(
                    strip,
                    2.0,
                    th.shell_cavity,
                    Stroke::NONE,
                    StrokeKind::Inside,
                );
            }
        },
        OutlineKind::SataLKey => {
            p.rect(rect, 4.0, th.shell_fill, border, StrokeKind::Inside);
            let kx = rect.left()
                + if x_sign > 0.0 {
                    10.0
                } else {
                    rect.width() - 22.0
                };
            let key = Rect::from_min_size(pos2(kx, rect.bottom() - 10.0), vec2(12.0, 10.0));
            p.rect_filled(key, 1.0, th.shell_stroke);
        }
        OutlineKind::FirewireKeyed { slant_top_right } => {
            let cut = rect.height() * 0.25;
            if slant_top_right {
                let pts = if x_sign > 0.0 {
                    vec![
                        rect.left_top(),
                        pos2(rect.right() - cut, rect.top()),
                        pos2(rect.right(), rect.top() + cut),
                        rect.right_bottom(),
                        rect.left_bottom(),
                    ]
                } else {
                    vec![
                        pos2(rect.left() + cut, rect.top()),
                        rect.right_top(),
                        rect.right_bottom(),
                        rect.left_bottom(),
                        pos2(rect.left(), rect.top() + cut),
                    ]
                };
                p.add(Shape::convex_polygon(pts, th.shell_fill, border));
            } else {
                p.rect(rect, 5.0, th.shell_fill, border, StrokeKind::Inside);
            }
        }
        OutlineKind::TerminalBlock => {
            p.rect(rect, 4.0, th.shell_fill, border, StrokeKind::Inside);
        }
    }
}
