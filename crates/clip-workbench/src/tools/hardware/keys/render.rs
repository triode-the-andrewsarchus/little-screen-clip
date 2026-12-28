//! Rotated and standard keycap canvas renderer with dual-role hold/tap highlights,
//! key-chord/combo pills, hit-testing, and legends.
use super::{
    boards::KeyGeom,
    keymap::{Binding, KeymapDoc},
    layouts::LayoutId,
};
use crate::tools::file_input::drop_overlay;
use egui::{
    Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
    epaint::TextShape, pos2, vec2,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::tools::hardware::keys) enum Mode {
    #[default]
    Test,
    Edit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tools::hardware::keys) enum BoardClick {
    Key(usize),
    Combo(usize),
}

pub(in crate::tools::hardware::keys) struct RenderState<'a> {
    pub doc: &'a KeymapDoc,
    pub active_layer: usize,
    pub os_layout: LayoutId,
    pub mode: Mode,
    pub selected: Option<usize>,
    pub selected_combo: Option<usize>,
    pub picking_combo_keys: bool,
    pub show_combos: bool,
    pub listening: bool,
    pub down: &'a BTreeSet<String>,
    pub hits: &'a BTreeMap<String, usize>,
    pub hovered_drop: bool,
}

pub(in crate::tools::hardware::keys) fn draw_board(
    ui: &mut Ui,
    state: &RenderState<'_>,
    max_height: f32,
) -> Option<BoardClick> {
    let bw = state.doc.board.width_units();
    let bh = state.doc.board.height_units();
    let avail_w = ui.available_width().max(120.);
    let unit = (avail_w / bw)
        .min((max_height.max(140.) / bh).clamp(16., 76.))
        .clamp(14., 76.);
    let (board_rect, resp) = ui.allocate_exact_size(vec2(avail_w, unit * bh), Sense::click());
    let origin = pos2(
        board_rect.center().x - bw * unit * 0.5 - state.doc.board.bounds[0] * unit,
        board_rect.top() - state.doc.board.bounds[1] * unit,
    );
    let to_screen = |pt: [f32; 2]| pos2(origin.x + pt[0] * unit, origin.y + pt[1] * unit);

    let hover_pt = resp.hover_pos();
    let mut hovered_idx = None;
    let mut clicked = None;

    let active_combo_keys: &[usize] = state
        .selected_combo
        .and_then(|ci| state.doc.combos.get(ci))
        .map_or(&[], |c| c.keys.as_slice());

    let v = ui.visuals();
    let accent = v.selection.bg_fill;
    let hold_color = v.warn_fg_color;
    let base_bg = v.widgets.inactive.bg_fill;
    let painter = ui.painter();

    let mut key_centers: Vec<Pos2> = Vec::with_capacity(state.doc.board.keys.len());

    for k in &state.doc.board.keys {
        let center_px = to_screen(k.center_units());
        key_centers.push(center_px);
        let poly_pts: Vec<Pos2> = k.polygon_units(0.045).into_iter().map(to_screen).collect();
        let is_hovered = hover_pt.is_some_and(|p| point_in_poly(p, &poly_pts));
        if is_hovered {
            hovered_idx = Some(k.index);
            if resp.clicked() {
                clicked = Some(BoardClick::Key(k.index));
            }
        }

        let m = state
            .doc
            .match_state(state.active_layer, k.index, state.down, state.hits);
        let held = m.tap_held;
        let hold_held = m.hold_held && !m.tap_held;
        let hit = m.hit_count;
        let in_active_combo = active_combo_keys.contains(&k.index);
        let is_selected = state.mode == Mode::Edit && state.selected == Some(k.index);
        let binding = state.doc.binding_at(state.active_layer, k.index);
        let is_layer_fn = matches!(
            binding,
            Binding::MomentaryLayer(_)
                | Binding::ToggleLayer(_)
                | Binding::ToLayer(_)
                | Binding::StickyLayer(_)
                | Binding::LayerTap { .. }
        );
        let is_special = matches!(
            binding,
            Binding::SpaceCadet(_)
                | Binding::ModTap { .. }
                | Binding::Modified { .. }
                | Binding::GraveEsc
                | Binding::TapDance(_)
                | Binding::StickyMod(_)
        );

        let fill = if held {
            accent
        } else if hold_held {
            base_bg.lerp_to_gamma(hold_color, 0.42)
        } else if in_active_combo && state.mode == Mode::Edit {
            base_bg.lerp_to_gamma(
                hold_color,
                if state.picking_combo_keys { 0.36 } else { 0.22 },
            )
        } else if is_selected {
            base_bg.lerp_to_gamma(accent, if state.listening { 0.42 } else { 0.25 })
        } else if hit > 0 {
            base_bg.lerp_to_gamma(accent, 0.38)
        } else if matches!(binding, Binding::None) {
            base_bg.gamma_multiply(0.55)
        } else if matches!(binding, Binding::Trans) && state.active_layer > 0 {
            base_bg.gamma_multiply(0.80)
        } else if is_layer_fn {
            base_bg.lerp_to_gamma(v.hyperlink_color, 0.14)
        } else if is_special {
            base_bg.lerp_to_gamma(v.hyperlink_color, 0.07)
        } else {
            base_bg
        };

        let stroke = if in_active_combo && state.mode == Mode::Edit {
            Stroke::new(2.0, hold_color)
        } else if is_selected {
            Stroke::new(2.0, if state.listening { hold_color } else { accent })
        } else if hold_held {
            Stroke::new(1.8, hold_color)
        } else if is_hovered {
            Stroke::new(1.5, v.widgets.hovered.bg_stroke.color)
        } else if hit > 0 {
            Stroke::new(1.0, accent)
        } else {
            Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color)
        };

        let ink = if held {
            v.selection.stroke.color
        } else if matches!(binding, Binding::None) {
            v.weak_text_color()
        } else {
            v.text_color()
        };

        if k.encoder {
            let rad = (k.w.min(k.h) * unit * 0.42).max(6.);
            painter.circle(center_px, rad, fill, stroke);
            let notch = center_px + vec2(0., -rad * 0.55);
            painter.circle_filled(notch, (rad * 0.16).max(1.5), ink);
        } else if k.iso_enter && k.r.abs() < 1e-4 {
            paint_iso_enter(painter, origin, k, unit, fill, stroke);
        } else if k.r.abs() < 1e-4 && !k.iso_enter {
            let r = Rect::from_min_size(
                pos2(origin.x + k.x * unit, origin.y + k.y * unit),
                vec2(k.w, k.h) * unit,
            )
            .shrink(unit * 0.045);
            painter.rect(r, unit * 0.11, fill, stroke, StrokeKind::Inside);
        } else {
            painter.add(Shape::convex_polygon(poly_pts, fill, stroke));
        }

        let (primary, sub) = state
            .doc
            .legends(state.active_layer, k.index, state.os_layout);
        paint_legends(
            ui,
            painter,
            center_px,
            k,
            unit,
            &primary,
            sub.as_deref(),
            ink,
            if hold_held {
                hold_color
            } else {
                v.weak_text_color()
            },
        );

        if hit > 0 && !held && !hold_held {
            let angle = k.r.to_radians();
            let offset = rotate_vec(vec2(0., k.h * unit * 0.34), angle);
            painter.circle_filled(center_px + offset, (unit * 0.042).max(1.8), accent);
        }
    }

    // Key-chord / multi-key combo pills overlay
    let mut hovered_combo: Option<usize> = None;
    if state.show_combos && !state.doc.combos.is_empty() {
        let mut placed_pills: Vec<Pos2> = Vec::new();
        for (ci, combo) in state.doc.combos.iter().enumerate() {
            if combo.keys.len() < 2
                || (!combo.layers.is_empty() && !combo.layers.contains(&(state.active_layer as u8)))
            {
                continue;
            }
            let pts: Vec<Pos2> = combo
                .keys
                .iter()
                .filter_map(|&ki| key_centers.get(ki).copied())
                .collect();
            if pts.len() < 2 {
                continue;
            }
            let sum = pts.iter().fold(Vec2::ZERO, |acc, p| acc + vec2(p.x, p.y));
            let mut mid = pos2(sum.x / pts.len() as f32, sum.y / pts.len() as f32);
            while placed_pills
                .iter()
                .any(|p| p.distance(mid) < (unit * 0.55).max(18.))
            {
                mid.y += (unit * 0.48).max(16.);
            }
            placed_pills.push(mid);

            let (combo_held, combo_hits) =
                state
                    .doc
                    .combo_active(combo, state.active_layer, state.down, state.hits);
            let combo_selected = state.mode == Mode::Edit && state.selected_combo == Some(ci);
            let (out_lbl, out_sub) = combo.output.short_labels(state.os_layout);
            let pill_text = match out_sub {
                Some(s) => format!("{s}·{out_lbl}"),
                None => out_lbl,
            };
            let pill_fs = (unit * 0.27).clamp(8.5, 13.0);
            let pill_w = (pill_text.chars().count().max(2) as f32 * pill_fs * 0.68 + 10.).max(26.);
            let pill_h = (pill_fs + 7.).max(17.);
            let pill_rect = Rect::from_center_size(mid, vec2(pill_w, pill_h));

            let line_col = if combo_held {
                accent
            } else if combo_selected {
                hold_color
            } else {
                v.hyperlink_color.gamma_multiply(0.65)
            };
            for pt in pts {
                painter.line_segment([pt, mid], Stroke::new(1.3, line_col));
            }
            let pill_fill = if combo_held {
                accent
            } else if combo_selected {
                base_bg.lerp_to_gamma(hold_color, 0.35)
            } else if combo_hits > 0 {
                base_bg.lerp_to_gamma(accent, 0.35)
            } else {
                v.window_fill()
            };
            let pill_ink = if combo_held {
                v.selection.stroke.color
            } else {
                v.text_color()
            };
            painter.rect(
                pill_rect,
                pill_h * 0.45,
                pill_fill,
                Stroke::new(
                    if combo_selected || combo_held {
                        1.6
                    } else {
                        1.0
                    },
                    line_col,
                ),
                StrokeKind::Inside,
            );
            painter.text(
                pill_rect.center(),
                Align2::CENTER_CENTER,
                pill_text,
                FontId::proportional(pill_fs),
                pill_ink,
            );

            if hover_pt.is_some_and(|p| pill_rect.contains(p)) {
                hovered_combo = Some(ci);
                if resp.clicked() {
                    clicked = Some(BoardClick::Combo(ci));
                }
            }
        }
    }

    if let Some(ci) = hovered_combo {
        let combo = &state.doc.combos[ci];
        let keys_desc = combo
            .keys
            .iter()
            .map(|ki| format!("#{ki}"))
            .collect::<Vec<_>>()
            .join(" + ");
        let tip = format!(
            "Combo `{}` ({keys_desc})\nOutput: {}  |  ZMK: {}",
            combo.name,
            combo.output.to_qmk(),
            combo.output.to_zmk()
        );
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tip);
    } else if let Some(idx) = hovered_idx {
        let k = &state.doc.board.keys[idx];
        let b = state.doc.binding_at(state.active_layer, idx);
        let os_code = state
            .doc
            .effective_os_code(state.active_layer, idx)
            .unwrap_or_else(|| "—".into());
        let m = state
            .doc
            .match_state(state.active_layer, idx, state.down, state.hits);
        let (primary, sub) = state.doc.legends(state.active_layer, idx, state.os_layout);
        let matrix = k
            .matrix
            .map_or_else(String::new, |[r, c]| format!(" · R{r}C{c}"));
        let sub_txt = sub.map_or_else(String::new, |s| format!(" / hold {s}"));
        let custom_tag = if state.doc.custom_assigns.contains_key(&idx) {
            " · custom override"
        } else {
            ""
        };
        let tip = format!(
            "#{idx}{matrix}: {primary}{sub_txt}\nQMK: {}   |   ZMK: {}\nTester key: {os_code}{custom_tag}   ·   ×{}",
            b.to_qmk(),
            b.to_zmk(),
            m.hit_count
        );
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tip);
    }

    if state.hovered_drop {
        drop_overlay(
            ui,
            board_rect,
            "Drop QMK (.json/.c), ZMK (.keymap), KLE, or custom layout",
        );
    }

    clicked
}

fn paint_iso_enter(
    painter: &egui::Painter,
    origin: Pos2,
    k: &KeyGeom,
    unit: f32,
    fill: Color32,
    stroke: Stroke,
) {
    let r = Rect::from_min_size(
        pos2(origin.x + k.x * unit, origin.y + k.y * unit),
        vec2(k.w, 1.0) * unit,
    )
    .shrink(unit * 0.045);
    let mut stem = r.translate(vec2(0., unit));
    stem.min.x += unit * 0.25;
    stem.min.y = r.bottom();
    painter.rect_filled(r, 0., fill);
    painter.rect_filled(stem, 0., fill);
    painter.add(Shape::closed_line(
        vec![
            r.left_top(),
            r.right_top(),
            stem.right_bottom(),
            stem.left_bottom(),
            stem.left_top(),
            r.left_bottom(),
        ],
        stroke,
    ));
}

#[allow(clippy::too_many_arguments)]
fn paint_legends(
    ui: &Ui,
    painter: &egui::Painter,
    center: Pos2,
    k: &KeyGeom,
    unit: f32,
    primary: &str,
    sub: Option<&str>,
    ink: Color32,
    sub_ink: Color32,
) {
    let cap_w = (k.w * unit - unit * 0.14).max(8.);
    let chars = primary.chars().count().max(1) as f32;
    let fs = (unit * 0.34).min(20.).min(cap_w * 1.48 / chars).max(7.5);
    let angle = k.r.to_radians();
    let main_offset = if sub.is_some() {
        rotate_vec(vec2(0., -unit * 0.12), angle)
    } else {
        Vec2::ZERO
    };
    let main_center = center + main_offset;

    if k.r.abs() < 1e-4 {
        painter.text(
            main_center,
            Align2::CENTER_CENTER,
            primary,
            FontId::proportional(fs),
            ink,
        );
    } else {
        let galley =
            ui.fonts_mut(|f| f.layout_no_wrap(primary.to_owned(), FontId::proportional(fs), ink));
        let half = galley.size() * 0.5;
        let top_left = main_center - rotate_vec(half, angle);
        painter.add(TextShape::new(top_left, galley, ink).with_angle(angle));
    }

    if let Some(sub_txt) = sub {
        let sub_chars = sub_txt.chars().count().max(1) as f32;
        let sub_fs = (unit * 0.22).min(12.).min(cap_w * 1.4 / sub_chars).max(6.5);
        let sub_center = center + rotate_vec(vec2(0., k.h * unit * 0.25), angle);
        if k.r.abs() < 1e-4 {
            painter.text(
                sub_center,
                Align2::CENTER_CENTER,
                sub_txt,
                FontId::proportional(sub_fs),
                sub_ink,
            );
        } else {
            let galley = ui.fonts_mut(|f| {
                f.layout_no_wrap(sub_txt.to_owned(), FontId::proportional(sub_fs), sub_ink)
            });
            let half = galley.size() * 0.5;
            let top_left = sub_center - rotate_vec(half, angle);
            painter.add(TextShape::new(top_left, galley, sub_ink).with_angle(angle));
        }
    }
}

fn rotate_vec(v: Vec2, angle: f32) -> Vec2 {
    if angle.abs() < 1e-5 {
        return v;
    }
    let (s, c) = angle.sin_cos();
    vec2(c * v.x - s * v.y, s * v.x + c * v.y)
}

fn point_in_poly(pt: Pos2, poly: &[Pos2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let a = poly[i];
        let b = poly[j];
        if ((a.y > pt.y) != (b.y > pt.y))
            && (pt.x < (b.x - a.x) * (pt.y - a.y) / (b.y - a.y + 1e-9) + a.x)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}
