//! CMSIS-SVD field selection. The display describes declarations, not live state.
use super::*;
use clip_file_formats::inspection::graph::Graph;

fn register(doc: &Report, g: &Graph, index: usize) -> Option<usize> {
    let layout = doc.register_bits.get(index)?;
    if layout.width == 0 {
        return None;
    }
    if layout.bits.is_empty() {
        Some(index)
    } else {
        g.nodes.get(index)?.parent
    }
}

pub(super) fn show(
    ui: &mut Ui,
    doc: &Report,
    g: &Graph,
    c: WorkbenchColors,
    selected: usize,
    height: f32,
) -> (f32, Option<usize>) {
    let Some(reg) = register(doc, g, selected) else {
        return (0., None);
    };
    let width = usize::from(doc.register_bits[reg].width);
    if width == 0 {
        return (0., None);
    }
    let mut fields = vec![None; width];
    for (i, _) in g
        .nodes
        .iter()
        .enumerate()
        .skip(reg + 1)
        .take_while(|(_, n)| n.parent == Some(reg))
    {
        for &bit in &doc.register_bits[i].bits {
            if let Some(field) = fields.get_mut(usize::from(bit)) {
                *field = Some(i);
            }
        }
    }
    let columns = width.min(if ui.available_width() < 560. { 16 } else { 32 });
    let rows = width.div_ceil(columns);
    let line = (height * 0.5 / rows as f32).clamp(12., 26.);
    let size = vec2(ui.available_width(), line * rows as f32);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let step = size.x / columns as f32;
    let p = ui.painter_at(rect);
    let mut hit = None;
    for (bit, &field) in fields.iter().enumerate() {
        let col = columns - 1 - bit % columns;
        let row = rows - 1 - bit / columns;
        let cell = Rect::from_min_size(
            rect.min + vec2(step * col as f32, line * row as f32),
            vec2(step, line),
        );
        let active = field == Some(selected);
        let fill = match field {
            Some(_) if active => c.accent,
            Some(i) => [c.link, c.accent, c.text_secondary][i % 3].gamma_multiply(0.42),
            None => c.recessed,
        };
        p.rect_filled(cell.shrink(0.6), 2, fill);
        if step > 15. {
            p.text(
                cell.center(),
                Align2::CENTER_CENTER,
                bit.to_string(),
                FontId::monospace((line - 2.).min(11.)),
                if active { c.canvas } else { c.text_primary },
            );
        }
        if response.hover_pos().is_some_and(|pos| cell.contains(pos)) {
            hit = Some((bit, field));
            p.rect_stroke(cell, 2, (1., c.text_primary), egui::StrokeKind::Inside);
        }
    }
    let clicked = response.clicked();
    if let Some((bit, field)) = hit {
        let name = field.map_or("No declared field", |i| doc.rows[i].name.as_str());
        response.on_hover_text(format!("{} · bit {bit}\n{name}", doc.rows[reg].name));
        if clicked {
            return (size.y, Some(field.unwrap_or(reg)));
        }
    }
    (size.y, None)
}
