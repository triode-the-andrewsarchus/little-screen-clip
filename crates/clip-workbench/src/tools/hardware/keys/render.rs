//! Rotated and standard keycap canvas renderer with dual-role hold/tap highlights,
//! key-chord/combo pills, hit-testing, and legends.
use super::{
    boards::KeyGeom,
    keymap::{Binding, Combo, KeyLegends, KeyMatch, KeymapDoc},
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
    SwapKeys {
        layer: usize,
        from: usize,
        to: usize,
        copy: bool,
    },
    SelectLayerKey {
        layer: usize,
        key: usize,
    },
}

pub(in crate::tools::hardware::keys) struct RenderState<'a> {
    pub doc: &'a KeymapDoc,
    pub active_layer: usize,
    pub layers: &'a [usize],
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
    pub sim_held_keys: &'a BTreeMap<usize, u8>,
    pub hovered_drop: bool,
}

pub(in crate::tools::hardware::keys) fn draw_all_layers(
    ui: &mut Ui,
    state: &RenderState<'_>,
    drag_from: &mut Option<usize>,
) -> Option<BoardAction> {
    let mut action = None;
    for li in 0..state.doc.layers.len() {
        let heading = state.doc.layer_heading(li);
        if li == state.active_layer {
            ui.strong(format!("▶ {heading}"));
        } else {
            ui.weak(heading);
        }
        let layer_state = RenderState {
            doc: state.doc,
            active_layer: li,
            layers: if li == state.active_layer {
                state.layers
            } else {
                &[li, 0]
            },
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

    if !ui.is_rect_visible(board_rect) {
        return None;
    }
    let canvas = BoardCanvas::new(ui, state, origin, unit);
    let hovered = canvas.paint_keys(resp.hover_pos(), *drag_from);
    let dragged = canvas.drag(&resp, hovered, drag_from);
    let combo = state
        .show_combos
        .then(|| canvas.paint_combos(resp.hover_pos()))
        .flatten();
    let clicked = resp.clicked();
    canvas.tooltip(resp, hovered, combo);
    if state.hovered_drop {
        drop_overlay(
            ui,
            board_rect,
            "Drop QMK (.json/.c), Vial (.vil), ZMK (.keymap), KLE, or custom layout",
        );
    }

    if clicked {
        combo
            .map(BoardAction::ClickCombo)
            .or_else(|| hovered.map(BoardAction::ClickKey))
    } else {
        dragged
    }
}

struct BoardCanvas<'a> {
    ui: &'a Ui,
    state: &'a RenderState<'a>,
    origin: Pos2,
    unit: f32,
    centers: Vec<Pos2>,
    encoders: Vec<usize>,
    matches: Vec<KeyMatch>,
    max_hits: usize,
}

impl<'a> BoardCanvas<'a> {
    fn new(ui: &'a Ui, state: &'a RenderState<'a>, origin: Pos2, unit: f32) -> Self {
        let board = &state.doc.board;
        let centers = board
            .keys
            .iter()
            .map(|k| {
                let [x, y] = k.center_units();
                origin + vec2(x, y) * unit
            })
            .collect();
        let matches: Vec<_> = (0..board.keys.len())
            .map(|i| {
                state
                    .doc
                    .match_state_on_layers(state.layers, i, state.down, state.hits)
            })
            .collect();
        let max_hits = matches
            .iter()
            .map(|m| m.hit_count)
            .max()
            .unwrap_or(0)
            .max(1);
        Self {
            ui,
            state,
            origin,
            unit,
            centers,
            encoders: board.encoder_indices(),
            matches,
            max_hits,
        }
    }

    fn paint_keys(&self, hover: Option<Pos2>, drag_from: Option<usize>) -> Option<usize> {
        let state = self.state;
        let mut hovered_idx = None;
        let active_combo_keys: &[usize] = state
            .selected_combo
            .and_then(|ci| state.doc.combos.get(ci))
            .map_or(&[], |c| c.keys.as_slice());

        for k in &state.doc.board.keys {
            let poly = k
                .polygon_units(0.045)
                .into_iter()
                .map(|[x, y]| self.origin + vec2(x, y) * self.unit)
                .collect::<Vec<_>>();
            let hovered = hover.is_some_and(|p| point_in_poly(p, &poly));
            if hovered {
                hovered_idx = Some(k.index);
            }
            let m = &self.matches[k.index];
            let held = m.tap_held || state.sim_held_keys.contains_key(&k.index);
            let flags = KeyFlags {
                held,
                hold_held: m.hold_held && !held,
                hit: m.hit_count,
                combo: state.mode == Mode::Edit && active_combo_keys.contains(&k.index),
                selected: state.mode == Mode::Edit && state.selected == Some(k.index),
                hovered,
                drag_target: hovered && drag_from.is_some_and(|from| from != k.index),
            };
            self.paint_key(k, poly, flags);
        }
        hovered_idx
    }

    fn paint_key(&self, k: &KeyGeom, poly_pts: Vec<Pos2>, flags: KeyFlags) {
        let Self {
            ui,
            state,
            origin,
            unit,
            ..
        } = *self;
        let center_px = self.centers[k.index];
        let hit = flags.hit;
        let hold_held = flags.hold_held;
        let held = flags.held;
        let enc_slots = &self.encoders;
        let v = ui.visuals();
        let accent = v.selection.bg_fill;
        let hold_color = v.warn_fg_color;
        let painter = ui.painter();

        let binding = self.display_binding(k.index);
        let fill = flags.fill(v, state, binding, self.max_hits);
        let stroke = flags.stroke(v, state.listening);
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
            .three_legends_on_layers(state.layers, k.index, state.os_layout);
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

    fn display_binding(&self, index: usize) -> &Binding {
        let s = self.state;
        if s.mode == Mode::Test {
            s.doc.effective_binding_on_layers(s.layers, index)
        } else {
            s.doc.binding_at(s.active_layer, index)
        }
    }

    fn drag(
        &self,
        resp: &egui::Response,
        hovered_idx: Option<usize>,
        drag_from: &mut Option<usize>,
    ) -> Option<BoardAction> {
        let Self {
            state, ui, unit, ..
        } = *self;
        if state.mode != Mode::Edit || state.picking_combo_keys {
            *drag_from = None;
            return None;
        }
        let painter = ui.painter();
        let key_centers = &self.centers;
        let hover_pt = resp.hover_pos();
        let v = ui.visuals();
        let accent = v.selection.bg_fill;
        if resp.drag_started() {
            *drag_from = hovered_idx;
        }
        let copy = ui.input(|i| i.modifiers.shift || i.modifiers.ctrl);
        if resp.drag_stopped() {
            return Some(BoardAction::SwapKeys {
                layer: state.active_layer,
                from: drag_from.take()?,
                to: hovered_idx?,
                copy,
            });
        }
        if resp.dragged() {
            let from_pt = *key_centers.get((*drag_from)?)?;
            let ptr = hover_pt?;
            let to_pt = hovered_idx
                .and_then(|ti| key_centers.get(ti).copied())
                .unwrap_or(ptr);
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

        None
    }

    fn paint_combos(&self, hover_pt: Option<Pos2>) -> Option<usize> {
        let Self { state, unit, .. } = *self;
        let key_centers = &self.centers;
        let mut hovered_combo = None;
        let mut placed_pills: Vec<Pos2> = Vec::new();
        for (ci, combo) in state.doc.combos.iter().enumerate() {
            if !combo.visible_on(state.active_layer) {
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

            // Place in a bounded number of rows even for coincident chords.
            for _ in 0..placed_pills.len() * 2 {
                if !placed_pills
                    .iter()
                    .any(|p| p.distance(mid) < (unit * 0.55).max(18.))
                {
                    break;
                }
                mid.y += (unit * 0.48).max(16.);
            }
            placed_pills.push(mid);
            let pill_rect = self.paint_combo(combo, ci, mid, &pts);
            if hover_pt.is_some_and(|p| pill_rect.contains(p)) {
                hovered_combo = Some(ci);
            }
        }
        hovered_combo
    }

    fn paint_combo(&self, combo: &Combo, ci: usize, mid: Pos2, pts: &[Pos2]) -> Rect {
        let Self {
            state, ui, unit, ..
        } = *self;
        let v = ui.visuals();
        let accent = v.selection.bg_fill;
        let hold_color = v.warn_fg_color;
        let painter = ui.painter();
        let (combo_held, combo_hits) =
            state
                .doc
                .combo_active_on_layers(combo, state.layers, state.down, state.hits);
        let combo_selected = state.mode == Mode::Edit && state.selected_combo == Some(ci);
        let pill_text = combo.caption(state.os_layout);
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
        for &pt in pts {
            painter.line_segment([pt, mid], Stroke::new(1.3, line_col));
        }
        let base_bg = v.widgets.inactive.bg_fill;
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

        pill_rect
    }

    fn tooltip(
        &self,
        resp: egui::Response,
        hovered_idx: Option<usize>,
        hovered_combo: Option<usize>,
    ) {
        let state = self.state;
        let enc_slots = &self.encoders;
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

            let b = self.display_binding(idx);
            let os_code = state
                .doc
                .effective_os_code_on_layers(state.layers, idx)
                .unwrap_or("—");
            let m = &self.matches[idx];
            let legs = state
                .doc
                .three_legends_on_layers(state.layers, idx, state.os_layout);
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
    }
}

struct KeyFlags {
    held: bool,
    hold_held: bool,
    hit: usize,
    combo: bool,
    selected: bool,
    hovered: bool,
    drag_target: bool,
}

impl KeyFlags {
    fn fill(
        &self,
        v: &egui::Visuals,
        state: &RenderState<'_>,
        binding: &Binding,
        max_hits: usize,
    ) -> Color32 {
        let Self {
            held,
            hold_held,
            hit,
            combo: in_active_combo,
            selected: is_selected,
            ..
        } = *self;
        let accent = v.selection.bg_fill;
        let hold_color = v.warn_fg_color;
        let base_bg = v.widgets.inactive.bg_fill;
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

        if held {
            accent
        } else if hold_held {
            base_bg.lerp_to_gamma(hold_color, 0.42)
        } else if state.heatmap && hit > 0 {
            let t = (hit as f32 / max_hits as f32).sqrt().clamp(0.0, 1.0);
            base_bg.lerp_to_gamma(heatmap_color(t), 0.72)
        } else if in_active_combo {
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
        }
    }

    fn stroke(&self, v: &egui::Visuals, listening: bool) -> Stroke {
        let Self {
            drag_target: is_drag_target,
            combo: in_active_combo,
            selected: is_selected,
            hold_held,
            hovered: is_hovered,
            hit,
            ..
        } = *self;
        let accent = v.selection.bg_fill;
        let hold_color = v.warn_fg_color;
        if is_drag_target {
            Stroke::new(2.2, v.hyperlink_color)
        } else if in_active_combo {
            Stroke::new(2.0, hold_color)
        } else if is_selected {
            Stroke::new(2.0, if listening { hold_color } else { accent })
        } else if hold_held {
            Stroke::new(1.8, hold_color)
        } else if is_hovered {
            Stroke::new(1.5, v.widgets.hovered.bg_stroke.color)
        } else if hit > 0 {
            Stroke::new(1.0, accent)
        } else {
            Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color)
        }
    }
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
