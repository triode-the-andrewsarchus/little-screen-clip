//! Rotated and standard keycap canvas renderer with dual-role hold/tap highlights,
//! key-chord/combo pills, hit-testing, and legends.
use super::{
    boards::KeyGeom,
    keymap::{Binding, KeyLegends, KeymapDoc},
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
pub(in crate::tools::hardware::keys) enum BoardAction {
    ClickKey(usize),
    ClickCombo(usize),
    SwapKeys { from: usize, to: usize, copy: bool },
    SelectLayerKey { layer: usize, key: usize },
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
    pub heatmap: bool,
    pub listening: bool,
    pub down: &'a BTreeSet<String>,
    pub hits: &'a BTreeMap<String, usize>,
    pub sim_held_keys: &'a BTreeSet<usize>,
    pub hovered_drop: bool,
}

pub(in crate::tools::hardware::keys) fn draw_all_layers(
    ui: &mut Ui,
    state: &RenderState<'_>,
    drag_from: &mut Option<usize>,
) -> Option<BoardAction> {
    let mut action = None;
    for (li, layer) in state.doc.layers.iter().enumerate() {
        let tri_tag = state
            .doc
            .conditional_layers
            .iter()
            .find(|c| c.then_layer as usize == li)
            .map(|c| {
                let lhs: Vec<String> = c.if_layers.iter().map(u8::to_string).collect();
                format!("   [tri: {}]", lhs.join("+"))
            })
            .unwrap_or_default();
        ui.horizontal(|ui| {
            if li == state.active_layer {
                ui.strong(format!("▶ Layer {li}: {}{tri_tag}", layer.name));
            } else {
                ui.weak(format!("Layer {li}: {}{tri_tag}", layer.name));
            }
        });
        let layer_state = RenderState {
            doc: state.doc,
            active_layer: li,
            os_layout: state.os_layout,
            mode: state.mode,
            selected: if li == state.active_layer {
                state.selected
            } else {
                None
            },
            selected_combo: state.selected_combo,
            picking_combo_keys: false,
            show_combos: state.show_combos,
            heatmap: state.heatmap,
            listening: li == state.active_layer && state.listening,
            down: state.down,
            hits: state.hits,
            sim_held_keys: state.sim_held_keys,
            hovered_drop: li == 0 && state.hovered_drop,
        };
        if let Some(ev) = draw_board(ui, &layer_state, 200.0, drag_from) {
            action = Some(match ev {
                BoardAction::ClickKey(key) => BoardAction::SelectLayerKey { layer: li, key },
                other => other,
            });
        }
        ui.add_space(6.0);
    }
    action
}

pub(in crate::tools::hardware::keys) fn draw_board(
    ui: &mut Ui,
    state: &RenderState<'_>,
    max_height: f32,
    drag_from: &mut Option<usize>,
) -> Option<BoardAction> {
    let bw = state.doc.board.width_units();
    let bh = state.doc.board.height_units();
    let avail_w = ui.available_width().max(120.);
    let unit = (avail_w / bw)
        .min((max_height.max(140.) / bh).clamp(16., 76.))
        .clamp(14., 76.);
    let sense = if state.mode == Mode::Edit && !state.picking_combo_keys {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let (board_rect, resp) = ui.allocate_exact_size(vec2(avail_w, unit * bh), sense);
    let origin = pos2(
        board_rect.center().x - bw * unit * 0.5 - state.doc.board.bounds[0] * unit,
        board_rect.top() - state.doc.board.bounds[1] * unit,
    );
    let to_screen = |pt: [f32; 2]| pos2(origin.x + pt[0] * unit, origin.y + pt[1] * unit);

    let hover_pt = resp.hover_pos();
    let mut hovered_idx = None;
    let mut action = None;

    let active_combo_keys: &[usize] = state
        .selected_combo
        .and_then(|ci| state.doc.combos.get(ci))
        .map_or(&[], |c| c.keys.as_slice());

    let enc_slots = state.doc.board.encoder_indices();
    let max_hits = if state.heatmap {
        (0..state.doc.board.keys.len())
            .map(|i| {
                state
                    .doc
                    .match_state(state.active_layer, i, state.down, state.hits)
                    .hit_count
            })
            .max()
            .unwrap_or(1)
            .max(1)
    } else {
        1
    };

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
                action = Some(BoardAction::ClickKey(k.index));
            }
        }

        let m = state
            .doc
            .match_state(state.active_layer, k.index, state.down, state.hits);
        let sim_held = state.sim_held_keys.contains(&k.index);
        let held = m.tap_held || sim_held;
        let hold_held = m.hold_held && !m.tap_held && !sim_held;
        let hit = m.hit_count;
        let in_active_combo = active_combo_keys.contains(&k.index);
        let is_selected = state.mode == Mode::Edit && state.selected == Some(k.index);
        let is_drag_target =
            state.mode == Mode::Edit && drag_from.is_some_and(|from| from != k.index && is_hovered);
        let binding = state.doc.binding_at(state.active_layer, k.index);
        let is_layer_fn = matches!(
            binding,
            Binding::MomentaryLayer(_)
                | Binding::ToggleLayer(_)
                | Binding::ToLayer(_)
                | Binding::StickyLayer(_)
                | Binding::LayerTap { .. }
                | Binding::LayerMod { .. }
                | Binding::TapToggleLayer(_)
                | Binding::DefaultLayer(_)
        );
        let is_special = matches!(
            binding,
            Binding::SpaceCadet(_)
                | Binding::ModTap { .. }
                | Binding::Modified { .. }
                | Binding::GraveEsc
                | Binding::TapDance(_)
                | Binding::StickyMod(_)
                | Binding::KeyToggle(_)
                | Binding::Macro(_)
        );

        let fill = if held {
            accent
        } else if hold_held {
            base_bg.lerp_to_gamma(hold_color, 0.42)
        } else if state.heatmap && hit > 0 {
            let t = (hit as f32 / max_hits as f32).sqrt().clamp(0.0, 1.0);
            base_bg.lerp_to_gamma(heatmap_color(t), 0.72)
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

        let stroke = if is_drag_target {
            Stroke::new(2.2, v.hyperlink_color)
        } else if in_active_combo && state.mode == Mode::Edit {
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
            if let Some(enc_slot) = enc_slots.iter().position(|&ki| ki == k.index)
                && let Some(enc) = state
                    .doc
                    .layers
                    .get(state.active_layer)
                    .and_then(|l| l.encoders.get(enc_slot))
            {
                let (ccw_lbl, _) = enc.ccw.short_labels(state.os_layout);
                let (cw_lbl, _) = enc.cw.short_labels(state.os_layout);
                let efs = (unit * 0.21).clamp(7.0, 10.5);
                painter.text(
                    center_px + vec2(-rad * 0.85, rad * 0.85),
                    Align2::LEFT_CENTER,
                    format!("↺{ccw_lbl}"),
                    FontId::proportional(efs),
                    v.hyperlink_color,
                );
                painter.text(
                    center_px + vec2(rad * 0.85, rad * 0.85),
                    Align2::RIGHT_CENTER,
                    format!("↻{cw_lbl}"),
                    FontId::proportional(efs),
                    hold_color,
                );
            }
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

        let legs = state
            .doc
            .three_legends(state.active_layer, k.index, state.os_layout);
        paint_legends(
            ui,
            painter,
            center_px,
            k,
            unit,
            &legs,
            ink,
            if hold_held {
                hold_color
            } else {
                v.weak_text_color()
            },
            v.hyperlink_color,
        );

        if hit > 0 && !held && !hold_held {
            let angle = k.r.to_radians();
            if state.heatmap {
                let badge_pos =
                    center_px + rotate_vec(vec2(-k.w * unit * 0.31, -k.h * unit * 0.28), angle);
                painter.text(
                    badge_pos,
                    Align2::CENTER_CENTER,
                    hit.to_string(),
                    FontId::proportional((unit * 0.20).clamp(6.5, 9.5)),
                    ink,
                );
            } else {
                let offset = rotate_vec(vec2(0., k.h * unit * 0.34), angle);
                painter.circle_filled(center_px + offset, (unit * 0.042).max(1.8), accent);
            }
        }
    }

    // Drag-to-swap / Ctrl+or+Shift-drag-to-copy visual feedback & commit
    if state.mode == Mode::Edit && !state.picking_combo_keys {
        if resp.drag_started() {
            *drag_from = hovered_idx;
        }
        if resp.dragged()
            && let Some(from) = *drag_from
            && let Some(from_pt) = key_centers.get(from).copied()
            && let Some(ptr) = hover_pt
        {
            let to_pt = hovered_idx
                .and_then(|ti| key_centers.get(ti).copied())
                .unwrap_or(ptr);
            let copy = ui.input(|i| i.modifiers.shift || i.modifiers.ctrl);
            let line_col = if copy { v.hyperlink_color } else { accent };
            painter.circle_stroke(from_pt, unit * 0.28, Stroke::new(1.8, line_col));
            painter.line_segment([from_pt, to_pt], Stroke::new(2.0, line_col));
            painter.text(
                ptr + vec2(12., -12.),
                Align2::LEFT_BOTTOM,
                if copy { "Copy key" } else { "Swap keys" },
                FontId::proportional(11.0),
                line_col,
            );
        }
        if resp.drag_stopped() {
            if let Some(from) = drag_from.take()
                && let Some(to) = hovered_idx
                && from != to
            {
                let copy = ui.input(|i| i.modifiers.shift || i.modifiers.ctrl);
                action = Some(BoardAction::SwapKeys { from, to, copy });
            }
        }
    } else {
        *drag_from = None;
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
                    action = Some(BoardAction::ClickCombo(ci));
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
        let legs = state
            .doc
            .three_legends(state.active_layer, idx, state.os_layout);
        let matrix = k
            .matrix
            .map_or_else(String::new, |[r, c]| format!(" · R{r}C{c}"));
        let sub_txt = legs
            .hold
            .map_or_else(String::new, |s| format!(" / hold {s}"));
        let enc_txt = enc_slots
            .iter()
            .position(|&ki| ki == idx)
            .and_then(|slot| {
                state
                    .doc
                    .layers
                    .get(state.active_layer)
                    .and_then(|l| l.encoders.get(slot))
            })
            .map_or_else(String::new, |e| {
                format!("\nEncoder ↺ {}  |  ↻ {}", e.ccw.to_qmk(), e.cw.to_qmk())
            });
        let custom_tag = if state.doc.custom_assigns.contains_key(&idx) {
            " · custom override"
        } else {
            ""
        };
        let drag_hint = if state.mode == Mode::Edit && !state.picking_combo_keys {
            "\nDrag onto another key to swap (Shift/Ctrl+drag to copy)"
        } else {
            ""
        };
        let tip = format!(
            "#{idx}{matrix}: {}{sub_txt}\nQMK: {}   |   ZMK: {}{enc_txt}\nTester key: {os_code}{custom_tag}   ·   ×{}{drag_hint}",
            legs.primary,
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
            "Drop QMK (.json/.c), Vial (.vil), ZMK (.keymap), KLE, or custom layout",
        );
    }

    action
}

fn heatmap_color(t: f32) -> Color32 {
    let cool = Color32::from_rgb(46, 125, 155);
    let mid = Color32::from_rgb(229, 169, 60);
    let hot = Color32::from_rgb(224, 82, 82);
    if t < 0.5 {
        cool.lerp_to_gamma(mid, t * 2.0)
    } else {
        mid.lerp_to_gamma(hot, (t - 0.5) * 2.0)
    }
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
    legs: &KeyLegends,
    ink: Color32,
    sub_ink: Color32,
    top_right_ink: Color32,
) {
    let cap_w = (k.w * unit - unit * 0.14).max(8.);
    let angle = k.r.to_radians();
    let chars = legs.primary.chars().count().max(1) as f32;
    let fs = (unit * 0.34).min(20.).min(cap_w * 1.48 / chars).max(7.5);
    let main_offset = if legs.hold.is_some() {
        vec2(0., -unit * 0.10)
    } else {
        Vec2::ZERO
    };
    paint_rotated_label(
        ui,
        painter,
        center,
        k.r,
        angle,
        main_offset,
        &legs.primary,
        fs,
        ink,
    );

    if let Some(sub_txt) = &legs.hold {
        let sub_chars = sub_txt.chars().count().max(1) as f32;
        let sub_fs = (unit * 0.22).min(12.).min(cap_w * 1.4 / sub_chars).max(6.5);
        paint_rotated_label(
            ui,
            painter,
            center,
            k.r,
            angle,
            vec2(0., k.h * unit * 0.25),
            sub_txt,
            sub_fs,
            sub_ink,
        );
    }

    if let Some(tr_txt) = &legs.top_right {
        let tr_chars = tr_txt.chars().count().max(1) as f32;
        let tr_fs = (unit * 0.19)
            .min(10.5)
            .min(cap_w * 0.85 / tr_chars)
            .max(6.0);
        paint_rotated_label(
            ui,
            painter,
            center,
            k.r,
            angle,
            vec2(k.w * unit * 0.26, -k.h * unit * 0.29),
            tr_txt,
            tr_fs,
            top_right_ink,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_rotated_label(
    ui: &Ui,
    painter: &egui::Painter,
    center: Pos2,
    angle_deg: f32,
    angle_rad: f32,
    local_offset: Vec2,
    text: &str,
    fs: f32,
    color: Color32,
) {
    let target = center + rotate_vec(local_offset, angle_rad);
    if angle_deg.abs() < 1e-4 {
        painter.text(
            target,
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(fs),
            color,
        );
    } else {
        let galley =
            ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), FontId::proportional(fs), color));
        let top_left = target - rotate_vec(galley.size() * 0.5, angle_rad);
        painter.add(TextShape::new(top_left, galley, color).with_angle(angle_rad));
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
