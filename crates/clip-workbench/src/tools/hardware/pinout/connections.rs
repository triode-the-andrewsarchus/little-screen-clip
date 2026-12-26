//! Each wire has its own hit area. The terminal tags refer to the physical
//! contacts on the cards, so identical rows, jumpers and fan-outs stay distinct.
use super::{
    catalog::find_connector,
    model::{CableProject, CableWire, PinRef},
    render::{RenderOptions, draw_connector},
};
use crate::tools::view;
use egui::{Align2, FontId, Rect, ScrollArea, Sense, Stroke, Ui, pos2, vec2};

#[derive(Default)]
pub(super) struct Interaction {
    pub pin: Option<PinRef>,
    pub start: Option<PinRef>,
    pub clicked: Option<usize>,
    pub released: bool,
    pub pressed: bool,
}

fn terminal(cable: &CableProject, pin: PinRef) -> String {
    let number = cable.contact(pin).map_or("?", |p| p.number);
    format!("{}·{}", ['A', 'B', 'C'][pin.end], number)
}

/// The wiring list and the checklist expose the same selectable endpoint columns.
pub(super) fn wire_cells(
    ui: &mut Ui,
    cable: &CableProject,
    wire: &CableWire,
    selected: bool,
) -> bool {
    let from = ui.selectable_label(selected, cable.describe_pin(wire.from));
    let to = ui.selectable_label(selected, cable.describe_pin(wire.to));
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(12., 12.), Sense::hover());
        ui.painter().rect_filled(r, 2., wire.color.rgb());
        ui.label(wire.color.label());
    });
    from.clicked() || to.clicked()
}

fn wire_row(ui: &mut Ui, cable: &CableProject, wire: &CableWire, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 26.), Sense::click());
    let painter = ui.painter_at(rect);
    let active = selected || response.hovered();
    let text = ui.visuals().strong_text_color();
    let accent = ui.visuals().selection.bg_fill;
    if active {
        painter.rect_filled(
            rect,
            4.,
            accent.gamma_multiply(if selected { 0.17 } else { 0.09 }),
        );
    }
    let y = rect.center().y;
    let margin = (rect.width() * 0.25).min(51.);
    let ends = [
        pos2(rect.left() + margin, y),
        pos2(rect.right() - margin, y),
    ];
    let ink = wire.color.rgb();
    painter.line_segment(
        ends,
        Stroke::new(
            if active { 6. } else { 4. },
            if active {
                accent
            } else {
                ui.visuals().weak_text_color()
            },
        ),
    );
    painter.line_segment(ends, Stroke::new(if active { 3.5 } else { 2.5 }, ink));
    if wire.shielded {
        painter.circle(
            ends[0] + vec2(12., 0.),
            3.5,
            view::plot_bg(ui),
            (1.25, text),
        );
    }
    if !wire.label.is_empty() && rect.width() > 215. {
        let label = painter.layout_no_wrap(wire.label.clone(), FontId::proportional(11.5), text);
        if label.size().x < ends[1].x - ends[0].x - 58. {
            let r = Rect::from_center_size(rect.center(), label.size());
            painter.rect_filled(r.expand2(vec2(6., 2.)), 3., view::plot_bg(ui));
            painter.galley(r.min, label, text);
        }
    }
    let (a, b) = wire.normalized_pair();
    for (pin, end, sign) in [(a, ends[0], -1.), (b, ends[1], 1.)] {
        painter.circle(end, 4., ink, (1.3, text));
        let font = FontId::monospace((margin / 3.6).clamp(8., 13.));
        painter.text(
            end + vec2(sign * (margin + 5.) * 0.5, 0.),
            Align2::CENTER_CENTER,
            terminal(cable, pin),
            font,
            text,
        );
    }
    response.on_hover_text(format!(
        "{} ↔ {}\n{}",
        cable.describe_pin(wire.from),
        cable.describe_pin(wire.to),
        wire.label
    ))
}

pub(super) fn canvas(
    ui: &mut Ui,
    cable: &CableProject,
    selected: Option<usize>,
    draft: Option<PinRef>,
    probe: Option<&[PinRef]>,
) -> Interaction {
    let branch = cable.ends.len() == 3;
    let height = if branch { 320. } else { 274. };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let middle = Rect::from_center_size(
        rect.center(),
        vec2((rect.width() * 0.29).clamp(130., 320.), height),
    );
    let mut active = selected;
    let mut input = Interaction::default();
    // The cards already reserved the full canvas. A scope here would
    // advance the parent cursor to the last wire and overlap the lower card.
    {
        let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("lanes").max_rect(middle));
        let spacing = 3.;
        ui.spacing_mut().item_spacing.y = spacing;
        let count = if probe.is_some() {
            1
        } else {
            cable.wires.len()
        };
        ui.add_space(((height - count as f32 * (26. + spacing)) * 0.5).max(0.));
        ScrollArea::vertical()
            .id_salt("connections")
            .show_rows(ui, 26., count, |ui, range| {
                for row in range {
                    let i = if probe.is_some() {
                        selected.unwrap_or(0)
                    } else {
                        row
                    };
                    let response = wire_row(ui, cable, &cable.wires[i], Some(i) == selected);
                    if response.hovered() {
                        active = Some(i);
                    }
                    if response.clicked() {
                        input.clicked = Some(i);
                    }
                }
            });
    }

    let size = vec2(middle.left() - rect.left() - 8., height);
    let mut right = Rect::from_min_size(pos2(middle.right() + 8., rect.top()), size);
    if branch {
        right.max.y = rect.center().y - 4.;
    }
    let cards = [
        Rect::from_min_size(rect.min, size),
        right,
        right.translate(vec2(0., right.height() + 8.)),
    ];
    let accent = ui.visuals().selection.bg_fill;
    let mut origin = None;
    for (i, (end, card)) in cable.ends.iter().zip(cards).enumerate() {
        let Some(def) = find_connector(&end.connector_id) else {
            continue;
        };
        let wire = active.and_then(|index| cable.wires.get(index));
        let highlights: Vec<_> = wire
            .into_iter()
            .flat_map(|w| [w.from, w.to])
            .filter(|p| p.end == i)
            .map(|p| (p.pin, accent))
            .chain(
                probe
                    .iter()
                    .flat_map(|net| net.iter())
                    .filter(|p| p.end == i)
                    .map(|p| (p.pin, ui.visuals().warn_fg_color)),
            )
            .collect();
        let profile = def.profile(&end.profile_id);
        let hits = draw_connector(
            ui,
            card,
            def,
            profile,
            &RenderOptions {
                face: end.face,
                gender: end.gender,
                title: Some(format!("{}  {}", ['A', 'B', 'C'][i], end.label)),
                selected_pin: draft.filter(|p| p.end == i).map(|p| p.pin),
                highlighted_pins: highlights,
                dim_unhighlighted: probe.is_some(),
                ..Default::default()
            },
        );
        if probe.is_some() {
            continue;
        }
        for hit in &hits {
            let pin = PinRef {
                end: i,
                pin: hit.pin,
            };
            if draft == Some(pin) {
                origin = Some(hit.center);
            }
        }
        let response = ui.interact(
            card,
            ui.scope_id().with(("cable_end", i)),
            Sense::click_and_drag(),
        );
        let nearest = |pt: egui::Pos2| {
            hits.iter()
                .filter(|h| h.center.distance(pt) <= h.hit_radius)
                .min_by(|a, b| a.center.distance(pt).total_cmp(&b.center.distance(pt)))
                .map(|h| PinRef { end: i, pin: h.pin })
                .filter(|p| cable.contact(*p).is_some())
        };
        if response.drag_started_by(egui::PointerButton::Primary) {
            input.start = ui.input(|i| i.pointer.press_origin()).and_then(nearest);
        }
        input.released |= response.drag_stopped_by(egui::PointerButton::Primary);
        input.pressed |= response.clicked();
        if let Some(pt) = ui
            .ctx()
            .pointer_hover_pos()
            .filter(|p| card.intersect(ui.clip_rect()).contains(*p))
            && let Some(pin) = nearest(pt)
        {
            input.pin = Some(pin);
            response.on_hover_text(cable.describe_pin(pin));
            ui.painter_at(card).circle_stroke(
                hits[pin.pin].center,
                hits[pin.pin].hit_radius,
                Stroke::new(2., accent),
            );
        }
    }
    if let (Some(from), Some(to)) = (origin, ui.ctx().pointer_hover_pos()) {
        ui.painter_at(rect)
            .line_segment([from, to], Stroke::new(2.5, accent));
    }
    input
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::hardware::pinout::catalog::cable_presets;

    #[test]
    fn serial_and_branch_rows_have_separate_targets_and_reserve_the_full_card() {
        for (name, height, count) in [("Straight-Through", 274., 9), ("TRS Insert", 320., 4)] {
            let project = cable_presets()
                .iter()
                .find(|c| c.name.contains(name))
                .unwrap();
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1120., 600.))),
                ..Default::default()
            };
            let output = clip_ui::test_support::run_frame(&ctx, input, |ctx| {
                ctx.root_ui(|ui| {
                    let top = ui.cursor().top();
                    canvas(ui, project, Some(0), None, None);
                    assert!(ui.cursor().top() >= top + height, "{name}");
                });
            });
            let rows: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text().starts_with("A·") => Some(t.pos.y),
                    _ => None,
                })
                .collect();
            assert_eq!(rows.len(), count, "{name}");
            assert!(
                rows.windows(2).all(|pair| pair[1] - pair[0] >= 26.),
                "{name}"
            );
        }
    }
}
