//! Standalone Keymap-Drawer-style SVG cheat-sheet exporter.
//!
//! Renders every layer stacked vertically with rotated keycaps, 3-position legends
//! (tap / hold / shift-or-double-tap), rotary encoder CW/CCW bindings, combo overlays,
//! and a summary footer for tri-layers and key overrides.

use super::{
    keymap::{Binding, KeymapDoc},
    layouts::LayoutId,
};
use std::fmt::Write;

const UNIT: f32 = 44.0;
const PAD: f32 = 24.0;
const HEADER_H: f32 = 28.0;
const LAYER_GAP: f32 = 26.0;

pub(in crate::tools::hardware::keys) fn export_svg_cheatsheet(
    doc: &KeymapDoc,
    os_layout: LayoutId,
    show_combos: bool,
) -> String {
    let bw = doc.board.width_units().max(1.0);
    let bh = doc.board.height_units().max(1.0);
    let board_w = bw * UNIT;
    let board_h = bh * UNIT;
    let layer_count = doc.layers.len().max(1);
    let enc_slots = doc.board.encoder_indices();

    let mut summary_lines: Vec<String> = Vec::new();
    if !doc.conditional_layers.is_empty() {
        let items: Vec<String> = doc
            .conditional_layers
            .iter()
            .map(|c| {
                let lhs: Vec<String> = c.if_layers.iter().map(u8::to_string).collect();
                format!("{} ({} -> L{})", c.name, lhs.join("+"), c.then_layer)
            })
            .collect();
        summary_lines.push(format!("Tri-layers: {}", items.join("  |  ")));
    }
    if !doc.overrides.is_empty() {
        let items: Vec<String> = doc
            .overrides
            .iter()
            .take(6)
            .map(|o| {
                format!(
                    "{}+{} -> {}",
                    o.trigger_mod,
                    o.trigger_key,
                    o.replacement.to_qmk()
                )
            })
            .collect();
        summary_lines.push(format!("Overrides: {}", items.join("  |  ")));
    }

    let footer_h = if summary_lines.is_empty() {
        0.0
    } else {
        16.0 + summary_lines.len() as f32 * 18.0
    };
    let card_w = (board_w + PAD * 2.0).max(520.0);
    let total_w = card_w + PAD * 2.0;
    let layer_block_h = HEADER_H + board_h + 18.0;
    let total_h = PAD * 2.0
        + 36.0
        + layer_count as f32 * layer_block_h
        + (layer_count.saturating_sub(1)) as f32 * LAYER_GAP
        + footer_h;

    let mut svg = String::with_capacity(16_384);
    let _ = writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{total_w:.0}\" height=\"{total_h:.0}\" viewBox=\"0 0 {total_w:.1} {total_h:.1}\">"
    );
    svg.push_str("<style>\n");
    svg.push_str("  text { font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Inter, sans-serif; }\n");
    svg.push_str("  .title { font-size: 16px; font-weight: 700; fill: #e6edf3; }\n");
    svg.push_str("  .subtitle { font-size: 11px; fill: #8b949e; }\n");
    svg.push_str("  .layer-hdr { font-size: 13px; font-weight: 600; fill: #d0d7de; }\n");
    svg.push_str("  .pri { font-size: 11px; font-weight: 600; fill: #f0f6fc; text-anchor: middle; dominant-baseline: central; }\n");
    svg.push_str("  .hold { font-size: 8.5px; font-weight: 600; fill: #f0b36b; text-anchor: middle; dominant-baseline: central; }\n");
    svg.push_str("  .topr { font-size: 8px; fill: #7dc4e4; text-anchor: end; dominant-baseline: central; }\n");
    svg.push_str("  .combo-txt { font-size: 8.5px; font-weight: 600; fill: #e6edf3; text-anchor: middle; dominant-baseline: central; }\n");
    svg.push_str("  .foot { font-size: 10.5px; fill: #9ba7b4; }\n");
    svg.push_str("</style>\n");
    let _ = writeln!(
        svg,
        "<rect x=\"0\" y=\"0\" width=\"{total_w:.1}\" height=\"{total_h:.1}\" fill=\"#12161c\" rx=\"10\"/>"
    );
    let _ = writeln!(
        svg,
        "<text x=\"{PAD:.1}\" y=\"{:.1}\" class=\"title\">{}</text>",
        PAD + 14.0,
        xml_escape(&doc.name)
    );
    let _ = writeln!(
        svg,
        "<text x=\"{PAD:.1}\" y=\"{:.1}\" class=\"subtitle\">{} · {} keys · {} layers · {}</text>",
        PAD + 29.0,
        xml_escape(&doc.board.name),
        doc.board.keys.len(),
        doc.layers.len(),
        xml_escape(os_layout.label())
    );

    let mut cur_y = PAD + 40.0;
    for (li, layer) in doc.layers.iter().enumerate() {
        let card_x = PAD;
        let _ = writeln!(
            svg,
            "<rect x=\"{card_x:.1}\" y=\"{cur_y:.1}\" width=\"{card_w:.1}\" height=\"{layer_block_h:.1}\" rx=\"8\" fill=\"#181d25\" stroke=\"#2b3442\" stroke-width=\"1\"/>"
        );
        let tri_note = doc
            .conditional_layers
            .iter()
            .find(|c| c.then_layer as usize == li)
            .map(|c| {
                let lhs: Vec<String> = c.if_layers.iter().map(u8::to_string).collect();
                format!("  [tri: {}]", lhs.join("+"))
            })
            .unwrap_or_default();
        let _ = writeln!(
            svg,
            "<text x=\"{:.1}\" y=\"{:.1}\" class=\"layer-hdr\">Layer {li}: {}{}</text>",
            card_x + 14.0,
            cur_y + 18.0,
            xml_escape(&layer.name),
            xml_escape(&tri_note)
        );

        let ox = card_x + (card_w - board_w) * 0.5 - doc.board.bounds[0] * UNIT;
        let oy = cur_y + HEADER_H - doc.board.bounds[1] * UNIT;
        let to_px = |u: [f32; 2]| (ox + u[0] * UNIT, oy + u[1] * UNIT);

        for k in &doc.board.keys {
            let binding = doc.binding_at(li, k.index);
            let (fill, stroke) = key_palette(binding, li);
            let (cx, cy) = to_px(k.center_units());

            if k.encoder {
                let rad = (k.w.min(k.h) * UNIT * 0.42).max(6.0);
                let _ = writeln!(
                    svg,
                    "<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"{rad:.1}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"1.2\"/>"
                );
                let _ = writeln!(
                    svg,
                    "<circle cx=\"{cx:.1}\" cy=\"{:.1}\" r=\"2.2\" fill=\"#8b949e\"/>",
                    cy - rad * 0.55
                );
                if let Some(enc_slot) = enc_slots.iter().position(|&ki| ki == k.index)
                    && let Some(enc) = layer.encoders.get(enc_slot)
                {
                    let (ccw_lbl, _) = enc.ccw.short_labels(os_layout);
                    let (cw_lbl, _) = enc.cw.short_labels(os_layout);
                    let _ = writeln!(
                        svg,
                        "<text x=\"{:.1}\" y=\"{:.1}\" class=\"topr\">↺ {}</text>",
                        cx - 2.0,
                        cy + rad + 8.0,
                        xml_escape(&ccw_lbl)
                    );
                    let _ = writeln!(
                        svg,
                        "<text x=\"{:.1}\" y=\"{:.1}\" class=\"hold\">↻ {}</text>",
                        cx + 10.0,
                        cy + rad + 8.0,
                        xml_escape(&cw_lbl)
                    );
                }
            } else if k.r.abs() < 1e-4 && !k.iso_enter {
                let x = ox + k.x * UNIT + 2.0;
                let y = oy + k.y * UNIT + 2.0;
                let w = k.w * UNIT - 4.0;
                let h = k.h * UNIT - 4.0;
                let _ = writeln!(
                    svg,
                    "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" rx=\"5\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"1\"/>"
                );
            } else {
                let pts: String = k
                    .polygon_units(0.045)
                    .into_iter()
                    .map(|p| {
                        let (px, py) = to_px(p);
                        format!("{px:.1},{py:.1}")
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                let _ = writeln!(
                    svg,
                    "<polygon points=\"{pts}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"1\"/>"
                );
            }

            let legs = doc.three_legends(li, k.index, os_layout);
            let rot_attr = if k.r.abs() > 0.1 {
                format!(" transform=\"rotate({:.1} {cx:.1} {cy:.1})\"", k.r)
            } else {
                String::new()
            };
            let pri_y = if legs.hold.is_some() {
                cy - k.h * UNIT * 0.11
            } else {
                cy
            };
            if !legs.primary.is_empty() {
                let _ = writeln!(
                    svg,
                    "<text x=\"{cx:.1}\" y=\"{pri_y:.1}\" class=\"pri\"{rot_attr}>{}</text>",
                    xml_escape(&legs.primary)
                );
            }
            if let Some(hold) = &legs.hold {
                let _ = writeln!(
                    svg,
                    "<text x=\"{cx:.1}\" y=\"{:.1}\" class=\"hold\"{rot_attr}>{}</text>",
                    cy + k.h * UNIT * 0.25,
                    xml_escape(hold)
                );
            }
            if let Some(tr) = &legs.top_right {
                let _ = writeln!(
                    svg,
                    "<text x=\"{:.1}\" y=\"{:.1}\" class=\"topr\"{rot_attr}>{}</text>",
                    cx + k.w * UNIT * 0.38,
                    cy - k.h * UNIT * 0.29,
                    xml_escape(tr)
                );
            }
        }

        if show_combos && !doc.combos.is_empty() {
            paint_svg_combos(&mut svg, doc, li, os_layout, &to_px);
        }

        cur_y += layer_block_h + LAYER_GAP;
    }

    if !summary_lines.is_empty() {
        let mut fy = cur_y - LAYER_GAP + 18.0;
        for line in summary_lines {
            let _ = writeln!(
                svg,
                "<text x=\"{PAD:.1}\" y=\"{fy:.1}\" class=\"foot\">{}</text>",
                xml_escape(&line)
            );
            fy += 18.0;
        }
    }

    svg.push_str("</svg>\n");
    svg
}

fn paint_svg_combos(
    svg: &mut String,
    doc: &KeymapDoc,
    layer: usize,
    os_layout: LayoutId,
    to_px: &dyn Fn([f32; 2]) -> (f32, f32),
) {
    let mut placed: Vec<(f32, f32)> = Vec::new();
    for combo in &doc.combos {
        if combo.keys.len() < 2
            || (!combo.layers.is_empty() && !combo.layers.contains(&(layer as u8)))
        {
            continue;
        }
        let pts: Vec<(f32, f32)> = combo
            .keys
            .iter()
            .filter_map(|&ki| doc.board.keys.get(ki).map(|k| to_px(k.center_units())))
            .collect();
        if pts.len() < 2 {
            continue;
        }
        let (sx, sy) = pts
            .iter()
            .fold((0.0_f32, 0.0_f32), |a, b| (a.0 + b.0, a.1 + b.1));
        let mx = sx / pts.len() as f32;
        let mut my = sy / pts.len() as f32;
        while placed
            .iter()
            .any(|&(px, py)| ((px - mx).hypot(py - my)) < 22.0)
        {
            my += 18.0;
        }
        placed.push((mx, my));
        for (px, py) in pts {
            let _ = writeln!(
                svg,
                "<line x1=\"{px:.1}\" y1=\"{py:.1}\" x2=\"{mx:.1}\" y2=\"{my:.1}\" stroke=\"#58a6ff\" stroke-width=\"1.2\" stroke-opacity=\"0.7\"/>"
            );
        }
        let (out_lbl, out_sub) = combo.output.short_labels(os_layout);
        let pill = match out_sub {
            Some(s) => format!("{s}·{out_lbl}"),
            None => out_lbl,
        };
        let pw = (pill.chars().count().max(2) as f32 * 5.8 + 10.0).max(24.0);
        let ph = 15.0;
        let _ = writeln!(
            svg,
            "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{pw:.1}\" height=\"{ph:.1}\" rx=\"7\" fill=\"#0f141b\" stroke=\"#58a6ff\" stroke-width=\"1\"/>",
            mx - pw * 0.5,
            my - ph * 0.5
        );
        let _ = writeln!(
            svg,
            "<text x=\"{mx:.1}\" y=\"{my:.1}\" class=\"combo-txt\">{}</text>",
            xml_escape(&pill)
        );
    }
}

fn key_palette(binding: &Binding, layer: usize) -> (&'static str, &'static str) {
    match binding {
        Binding::None => ("#161a21", "#252c38"),
        Binding::Trans if layer > 0 => ("#1c222b", "#2d3544"),
        Binding::MomentaryLayer(_)
        | Binding::ToggleLayer(_)
        | Binding::ToLayer(_)
        | Binding::StickyLayer(_)
        | Binding::LayerTap { .. }
        | Binding::LayerMod { .. }
        | Binding::TapToggleLayer(_)
        | Binding::DefaultLayer(_) => ("#1d2c3f", "#446c98"),
        Binding::ModTap { .. }
        | Binding::Modified { .. }
        | Binding::StickyMod(_)
        | Binding::SpaceCadet(_)
        | Binding::GraveEsc
        | Binding::TapDance(_)
        | Binding::Macro(_)
        | Binding::KeyToggle(_) => ("#272538", "#5b5183"),
        _ => ("#242c38", "#3b4658"),
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::hardware::keys::{
        boards::BoardId,
        keymap::{Combo, ConditionalLayer, EncoderBinding, KeyOverride, TapDanceDef},
    };

    #[test]
    fn svg_cheatsheet_includes_layers_encoders_combos_three_legends_and_xml_escaping() {
        let board = BoardId::Sofle.build();
        let mut doc = KeymapDoc::default_for(board);
        doc.name = "Sofle <Custom & Test>".into();
        doc.layers[0].bindings[0] = Binding::Key("KC_LT".into());
        doc.layers[0].bindings[1] = Binding::TapDance("TD0".into());
        doc.tap_dances.push(TapDanceDef {
            name: "TD0".into(),
            on_tap: Binding::Key("KC_Q".into()),
            on_hold: Binding::None,
            on_double_tap: Binding::Key("KC_ESC".into()),
            on_tap_hold: Binding::None,
            tapping_term_ms: 200,
        });
        doc.layers[0].encoders[0] = EncoderBinding {
            cw: Binding::Key("KC_VOLU".into()),
            ccw: Binding::Key("KC_VOLD".into()),
        };
        doc.combos.push(Combo {
            name: "jk".into(),
            keys: vec![19, 20],
            output: Binding::Key("KC_ESC".into()),
            layers: vec![],
            timeout_ms: None,
        });
        doc.conditional_layers.push(ConditionalLayer {
            name: "adjust".into(),
            if_layers: vec![1, 2],
            then_layer: 0,
        });
        doc.overrides.push(KeyOverride {
            name: "bspc_del".into(),
            trigger_mod: "LSFT".into(),
            trigger_key: "KC_BSPC".into(),
            replacement: Binding::Key("KC_DEL".into()),
            layers: vec![],
        });

        let svg = export_svg_cheatsheet(&doc, LayoutId::QwertyUs, true);
        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>\n"));
        assert!(svg.contains("Sofle &lt;Custom &amp; Test&gt;"));
        assert!(svg.contains("Layer 0:"));
        assert!(svg.contains("↺ Vol−"));
        assert!(svg.contains("↻ Vol+"));
        assert!(svg.contains("Tri-layers:"));
        assert!(svg.contains("Overrides:"));
        assert!(svg.contains("<line "));
    }
}
