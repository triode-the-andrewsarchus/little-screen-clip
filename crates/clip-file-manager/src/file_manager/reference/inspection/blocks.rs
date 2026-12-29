//! The block drawing, stage picks and asset selectors use the same rows as
//! the inspection filter. Only the stage and current costume occupy textures.
use super::{
    Align2, Color32, FontId, Rect, Report, Ui, WorkbenchColors, graph::Camera, pos2, vec2,
};
use clip_file_formats::inspection::blocks::{Actor, Blocks, Brick, Sound};
use egui::{Painter, Pos2, TextureHandle, Vec2};
use little_clip_core::ImageThumbnail;
use std::ops::Range;

#[derive(Default)]
pub(super) struct State {
    generation: u64,
    stage: Option<TextureHandle>,
    art: Option<(usize, TextureHandle)>,
    camera: Camera,
    actor: usize,
}

impl State {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Report,
        program: &Blocks,
        height: f32,
        c: WorkbenchColors,
        selected: usize,
    ) -> Option<usize> {
        if self.generation != program.generation {
            *self = Self {
                generation: program.generation,
                stage: program.stage.as_ref().map(|s| upload(ui, s)),
                ..Default::default()
            };
        }
        let range = actor_rows(&program.actors, selected);
        if range.start != self.actor {
            self.actor = range.start;
            self.camera = Camera::default();
        }
        let art = program
            .costumes
            .binary_search_by_key(&selected, |item| item.row)
            .ok()
            .map(|i| &program.costumes[i]);
        let sound = program
            .sounds
            .binary_search_by_key(&selected, |item| item.row)
            .ok()
            .map(|i| &program.sounds[i]);
        let bricks = script(program, &range);
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            go = selectors(ui, doc, program, selected, &range);
            if art.is_none() && sound.is_none() && !bricks.is_empty() {
                self.camera
                    .tools(ui, bricks.iter().any(|brick| brick.row == selected));
            }
        });
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.), height),
            egui::Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4., c.recessed);
        if let Some(costume) = art {
            self.costume(ui, &painter, rect, c, selected, costume.image.as_ref());
            return go;
        }
        if let Some(sound) = sound {
            waveform(&painter, rect, sound, c);
            return go;
        }
        let click = response
            .clicked()
            .then(|| response.interact_pointer_pos())
            .flatten();
        let mut area = rect;
        if let Some(texture) = &self.stage {
            let fraction = if bricks.is_empty() { 1. } else { 0.4 };
            let (left, right) = rect.split_left_right_at_fraction(fraction);
            let stage = image(&painter, left, texture);
            go = actors(&painter, stage, program, self.actor, c, click).or(go);
            area = right;
        }
        if !bricks.is_empty() {
            if response.hover_pos().is_some_and(|pos| area.contains(pos)) || response.dragged() {
                self.camera.navigate(ui, area, &response);
            }
            go = draw(
                &painter.with_clip_rect(area),
                area,
                bricks,
                &mut self.camera,
                selected,
                c,
                click,
            )
            .or(go);
        }
        go
    }
    fn costume(
        &mut self,
        ui: &Ui,
        painter: &Painter,
        rect: Rect,
        c: WorkbenchColors,
        selected: usize,
        thumbnail: Option<&ImageThumbnail>,
    ) {
        let Some(thumbnail) = thumbnail else {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Artwork unavailable",
                FontId::proportional(13.),
                c.text_secondary,
            );
            return;
        };
        if self.art.as_ref().is_none_or(|(row, _)| *row != selected) {
            self.art = Some((selected, upload(ui, thumbnail)));
        }
        if let Some((_, texture)) = &self.art {
            image(painter, rect, texture);
        }
    }
}

fn actor_rows(actors: &[Actor], selected: usize) -> Range<usize> {
    let end = actors.partition_point(|a| a.row <= selected);
    let start = actors.get(end.saturating_sub(1)).map_or(0, |a| a.row);
    start..actors.get(end).map_or(usize::MAX, |a| a.row)
}

fn script<'a>(program: &'a Blocks, rows: &Range<usize>) -> &'a [Brick] {
    let start = program.bricks.partition_point(|b| b.row < rows.start);
    let end = program.bricks.partition_point(|b| b.row < rows.end);
    &program.bricks[start..end]
}

fn selectors(
    ui: &mut Ui,
    doc: &Report,
    b: &Blocks,
    selected: usize,
    range: &Range<usize>,
) -> Option<usize> {
    if b.actors.is_empty() {
        return None;
    }
    let mut go = None;
    egui::ComboBox::from_id_salt("actor")
        .selected_text(&doc.rows[range.start].name)
        .show_ui(ui, |ui| {
            for actor in &b.actors {
                if ui
                    .selectable_label(actor.row == range.start, &doc.rows[actor.row].name)
                    .clicked()
                {
                    go = Some(actor.row);
                }
            }
        });
    if ui.button("Stage").clicked() {
        go = Some(range.start);
    }
    if let Some(first) = script(b, range).first()
        && ui.button("Scripts").clicked()
    {
        go = Some(first.row);
    }
    let costumes = b
        .costumes
        .iter()
        .map(|t| t.row)
        .filter(|i| range.contains(i));
    let sounds = b.sounds.iter().map(|s| s.row).filter(|i| range.contains(i));
    go.or(picker(ui, doc, selected, "Costumes", costumes))
        .or(picker(ui, doc, selected, "Sounds", sounds))
}

fn picker(
    ui: &mut Ui,
    doc: &Report,
    selected: usize,
    title: &str,
    rows: impl Iterator<Item = usize>,
) -> Option<usize> {
    let mut rows = rows.peekable();
    rows.peek()?;
    let mut go = None;
    egui::ComboBox::from_id_salt(title)
        .selected_text(title)
        .show_ui(ui, |ui| {
            for i in rows {
                if ui
                    .selectable_label(i == selected, &doc.rows[i].name)
                    .clicked()
                {
                    go = Some(i);
                }
            }
        });
    go
}

fn upload(ui: &Ui, t: &ImageThumbnail) -> TextureHandle {
    super::super::upload_texture(ui.ctx(), "scratch-art", t, egui::TextureOptions::LINEAR)
}

fn image(p: &Painter, area: Rect, texture: &TextureHandle) -> Rect {
    let size = texture.resolution_vec2();
    let rect = Rect::from_center_size(
        area.center(),
        size * ((area.size() - Vec2::splat(8.)).max(Vec2::splat(1.)) / size).min_elem(),
    );
    p.image(
        texture.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        Color32::WHITE,
    );
    rect
}

fn actors(
    p: &Painter,
    stage: Rect,
    b: &Blocks,
    selected: usize,
    c: WorkbenchColors,
    click: Option<Pos2>,
) -> Option<usize> {
    let mut hit = None;
    let map = |x, y| stage.min + vec2(x, y) * (stage.width() / 480.);
    for actor in b.actors.iter().skip(1) {
        let Some([x, y, right, bottom]) = actor.bounds else {
            continue;
        };
        let r = Rect::from_min_max(map(x, y), map(right, bottom)).intersect(stage);
        if !r.is_positive() {
            continue;
        }
        if actor.row == selected {
            p.rect_stroke(r, 2., (2., c.accent), egui::StrokeKind::Inside);
        }
        if click.is_some_and(|at| r.contains(at)) {
            hit = Some(actor.row);
        }
    }
    hit
}

fn waveform(p: &Painter, area: Rect, sound: &Sound, c: WorkbenchColors) {
    if sound.peaks.is_empty() {
        p.text(
            area.center(),
            Align2::CENTER_CENTER,
            "Waveform unavailable",
            FontId::proportional(13.),
            c.text_secondary,
        );
        return;
    }
    let width = area.width() / sound.peaks.len() as f32;
    for (i, peak) in sound.peaks.iter().enumerate() {
        let center = area.left_center() + vec2((i as f32 + 0.5) * width, 0.);
        let height = vec2(0., (peak * area.height() * 0.46).max(0.5));
        p.line_segment(
            [center - height, center + height],
            (width.max(1.), c.accent),
        );
    }
}

fn draw(
    p: &Painter,
    rect: Rect,
    bricks: &[Brick],
    camera: &mut Camera,
    selected: usize,
    c: WorkbenchColors,
    click: Option<Pos2>,
) -> Option<usize> {
    let bounds = |b: &Brick| Rect::from_min_size(Pos2::from(b.pos), Vec2::from(b.size));
    let all = bricks.iter().map(bounds).fold(Rect::NOTHING, Rect::union);
    let target = bricks
        .iter()
        .find(|b| b.row == selected)
        .map(|b| bounds(b).min + vec2(b.size[0] * 0.5, 15.));
    let ts = camera.transform(rect, all, target)?;
    let mut hit = None;
    for brick in bricks {
        let r = ts.mul_rect(bounds(brick));
        if !r.intersects(rect) {
            continue;
        }
        let face = paint(p, r, brick, ts.scaling, c, brick.row == selected);
        if click.is_some_and(|at| face.contains(at)) {
            hit = Some(brick.row);
        }
    }
    hit
}

fn paint(p: &Painter, r: Rect, b: &Brick, scale: f32, c: WorkbenchColors, selected: bool) -> Rect {
    let tone = match b.category.as_str() {
        "motion" | "math" => c.link,
        "control" | "controls" | "event" => c.warning,
        "operator" | "logic" | "text" => c.success,
        "looks" | "sound" | "variables" => c.danger,
        _ => c.accent,
    };
    let color = c.panel.lerp_to_gamma(tone, 0.32);
    let face = Rect::from_min_size(r.min, vec2(r.width(), 30. * scale));
    let round = (scale * 5.).clamp(1., 8.);
    if b.nested {
        p.rect_filled(
            Rect::from_min_max(r.min, pos2(r.left() + 15. * scale, r.bottom())),
            round,
            color,
        );
        p.rect_filled(
            Rect::from_min_max(pos2(r.left(), r.bottom() - 10. * scale), r.right_bottom()),
            round,
            color,
        );
    }
    p.rect_filled(face, round, color);
    let notch = Rect::from_min_size(face.min + vec2(14., -1.) * scale, vec2(18., 5.) * scale);
    if b.category == "event" {
        p.rect_filled(notch.translate(vec2(0., -4. * scale)), round, tone);
    } else {
        p.rect_filled(notch, round, c.recessed);
    }
    let width = if selected { 2.5 } else { 0.9 };
    p.rect_stroke(
        face,
        round,
        (width, if selected { c.text_primary } else { tone }),
        egui::StrokeKind::Inside,
    );
    if face.height() > 9. {
        p.with_clip_rect(face).text(
            face.left_center() + vec2(7. * scale, 0.),
            Align2::LEFT_CENTER,
            &b.label,
            FontId::proportional((13. * scale).min(20.)),
            c.text_primary,
        );
    }
    face
}

pub(super) fn strip(ui: &Ui, rect: Rect, program: &Blocks, c: WorkbenchColors) {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 3., c.recessed);
    if let Some(first) = program.bricks.first() {
        let rows = actor_rows(&program.actors, first.row);
        let bricks = script(program, &rows);
        draw(
            &p,
            rect,
            &bricks[..bricks.len().min(384)],
            &mut Camera::default(),
            usize::MAX,
            c,
            None,
        );
    } else {
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            format!(
                "{} sprites · {} sounds",
                program.actors.len().saturating_sub(1),
                program.sounds.len()
            ),
            FontId::proportional(13.),
            c.text_primary,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Visual, fixture};
    use super::*;

    #[test]
    fn scratch_selection_resolves_stage_and_nested_bricks_to_record_rows() {
        let report = fixture("harbor.sb3");
        let Visual::Blocks(b) = &report.visual else {
            panic!()
        };
        let mut state = State::default();
        let ctx = egui::Context::default();
        let c = WorkbenchColors::from_palette(&little_clip_core::palette::AppPalette::default());
        let actor = b.actors[1].row;
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(480., 360.));
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.painter_at(rect);
            assert_eq!(
                actors(&painter, rect, b, 0, c, Some(pos2(288., 198.))),
                Some(actor)
            );
            let stack = script(b, &actor_rows(&b.actors, actor));
            let bounds = stack
                .iter()
                .map(|n| Rect::from_min_size(n.pos.into(), n.size.into()))
                .fold(Rect::NOTHING, Rect::union);
            let mut camera = Camera::default();
            let ts = camera.transform(rect, bounds, None).unwrap();
            let target = Pos2::from(stack[2].pos) + vec2(14., 14.);
            assert_eq!(
                draw(
                    &painter,
                    rect,
                    stack,
                    &mut camera,
                    0,
                    c,
                    Some(ts.mul_pos(target))
                ),
                Some(stack[2].row)
            );
        })
        .drop_without_applying_deltas();
        for selected in [
            0,
            actor,
            b.costumes[2].row,
            b.sounds[0].row,
            b.bricks[2].row,
        ] {
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let (strip_rect, _) = ui.allocate_exact_size(vec2(600., 88.), egui::Sense::hover());
                strip(ui, strip_rect, b, c);
                state.show(ui, &report, b, 260., c, selected);
            });
            assert!(!output.shapes.is_empty());
            output.drop_without_applying_deltas();
        }
        assert_eq!(state.actor, actor);
        assert_eq!(state.art.as_ref().unwrap().0, b.costumes[2].row);
    }
}
