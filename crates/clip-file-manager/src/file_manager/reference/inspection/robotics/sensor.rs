use super::{Clock, Recording, Rect, Topic, Ui, pos2};
use crate::file_manager::{reference::inspection::graph::Camera, shelf::preview::upload_texture};
use clip_file_formats::inspection::robotics::{Frame, Point, Sample, project};
use egui::{Color32, Pos2, Sense, TextureHandle, Vec2, vec2};

#[derive(Default)]
pub(super) struct Panel {
    pub(super) index: usize,
    field: usize,
    camera: Camera,
    rotation: Vec2,
    zoom: f32,
    frame: Option<(usize, TextureHandle)>,
}

impl Panel {
    pub(super) fn new(index: usize) -> Self {
        Self {
            index,
            ..Self::default()
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, rect: Rect, r: &Recording, clock: &mut Clock) {
        let rect = rect.shrink(4.);
        if !rect.is_positive() {
            return;
        }
        let topic = &r.topics[self.index];
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(rect).id_salt(self.index),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(rect));
                ui.add(egui::Label::new(egui::RichText::new(&topic.name).strong()).truncate())
                    .on_hover_text(format!(
                        "{} · {} · {} bytes",
                        topic.schema, topic.encoding, topic.bytes
                    ));
                let Some(i) = topic.at(clock.time) else {
                    if let Some(first) = topic.samples.first() {
                        if ui
                            .button(format!("First sample at {:.4} s", r.seconds(first.time)))
                            .clicked()
                        {
                            clock.seek(first.time);
                        }
                    } else {
                        ui.weak("No retained messages");
                    }
                    return;
                };
                let sample = &topic.samples[i];
                let age = (clock.time - sample.time) as f64 / 1e6;
                let time = ui.small(format!(
                    "{:.4} s · {age:.1} ms ago · {} of {} retained",
                    r.seconds(sample.time),
                    topic.samples.len(),
                    topic.count
                ));
                if let Some(source) = sample.source_time {
                    time.on_hover_text(format!("Source {source} ns\nLog {} ns", sample.time));
                }
                let h = ui.available_height();
                let with_fields = !topic.fields.is_empty();
                if let Some(frame) = &sample.frame {
                    self.draw(ui, i, frame, h * if with_fields { 0.44 } else { 0.72 });
                }
                if topic.samples.len() > 1 {
                    let height = if sample.frame.is_some() {
                        h * 0.16
                    } else {
                        h * 0.38
                    };
                    trace(ui, r, clock, topic, self.field, height);
                }
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.values(ui, topic, sample);
                    });
            },
        );
    }

    fn values(&mut self, ui: &mut Ui, t: &Topic, sample: &Sample) {
        if !sample.detail.is_empty() {
            ui.label(&sample.detail);
        }
        if t.fields.is_empty() {
            return;
        }
        egui::Grid::new("sensor fields")
            .striped(true)
            .num_columns(2)
            .max_col_width((ui.available_width() * 0.55).max(64.))
            .show(ui, |ui| {
                for (index, label) in t.fields.iter().enumerate() {
                    ui.selectable_value(&mut self.field, index, label)
                        .on_hover_text("Plot this field against log time");
                    if let Some(value) = sample.value(index) {
                        ui.monospace(number(value)).on_hover_text(value.to_string());
                    } else {
                        ui.weak("—");
                    }
                    ui.end_row();
                }
            });
    }

    fn draw(&mut self, ui: &mut Ui, i: usize, frame: &Frame, height: f32) {
        let (area, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), height.max(1.)),
            Sense::click_and_drag(),
        );
        if !area.is_positive() {
            return;
        }
        let p = ui.painter_at(area);
        p.rect_filled(area, 3., Color32::from_rgb(19, 27, 39));
        match frame {
            Frame::Image(img) => {
                if self.frame.as_ref().is_none_or(|(index, _)| *index != i) {
                    self.frame = Some((
                        i,
                        upload_texture(ui.ctx(), "camera", img, egui::TextureOptions::LINEAR),
                    ));
                }
                if response.double_clicked() {
                    self.camera = Camera::default();
                }
                self.camera.navigate(ui, area, &response);
                let bounds =
                    Rect::from_min_size(Pos2::ZERO, vec2(img.width as f32, img.height as f32));
                if let Some(t) = self
                    .camera
                    .transform_capped(area, bounds, None, f32::INFINITY)
                    && let Some((_, texture)) = &self.frame
                {
                    p.image(
                        texture.id(),
                        t * bounds,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                }
                response.on_hover_text("Drag to pan · scroll to zoom · double-click to fit");
            }
            Frame::Points(points) => {
                self.rotation += response.drag_delta() * 0.01;
                if response.hovered() {
                    self.zoom = (self.zoom.max(1.)
                        * (ui.input(|i| i.smooth_scroll_delta.y) * 0.003).exp())
                    .clamp(1., 64.);
                }
                if response.double_clicked() {
                    self.rotation = Vec2::ZERO;
                    self.zoom = 1.;
                }
                self.cloud(&p, area, points);
                response.on_hover_text("Drag to orbit · scroll to zoom · double-click to reset");
            }
        }
    }

    fn cloud(&self, p: &egui::Painter, area: Rect, points: &[Point]) {
        let mut mesh = egui::Mesh::default();
        let side = area.size().min_elem() * self.zoom.max(1.);
        let dot = Vec2::splat((side * 0.008).clamp(2., 5.));
        for ([x, y], [r, g, b]) in project(points, self.rotation.x, self.rotation.y) {
            let center = area.center() + vec2(x - 0.5, y - 0.5) * side;
            if area.contains(center) {
                mesh.add_colored_rect(
                    Rect::from_center_size(center, dot),
                    Color32::from_rgb(r, g, b),
                );
            }
        }
        p.add(mesh);
    }
}

fn number(x: f64) -> String {
    if x == 0. {
        return "0".into();
    }
    if (1e-4..1e8).contains(&x.abs()) {
        format!("{x:.6}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    } else {
        format!("{x:.4e}")
    }
}

/// Missing measurements split the trace. An opaque channel has event ticks
/// instead of a fabricated numeric value.
fn trace(ui: &mut Ui, r: &Recording, clock: &mut Clock, t: &Topic, field: usize, height: f32) {
    let (area, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), height.max(1.)),
        Sense::click_and_drag(),
    );
    let plot = area.shrink(5.);
    if !plot.is_positive() {
        return;
    }
    let [a, b] = r.interval;
    let span = (b - a).max(1) as f64;
    let x = |time: u64| plot.left() + plot.width() * ((time - a) as f64 / span) as f32;
    if let Some(pos) = response.interact_pointer_pos() {
        let fraction = ((pos.x - plot.left()) / plot.width()).clamp(0., 1.);
        clock.seek(
            a.saturating_add((span * fraction as f64).round() as u64)
                .min(b),
        );
    }
    let p = ui.painter_at(area);
    p.rect_filled(area, 3., ui.visuals().faint_bg_color);
    let color = ui.visuals().hyperlink_color;
    let (min, max) = t
        .samples
        .iter()
        .filter_map(|s| s.value(field))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        });
    let mut line = Vec::new();
    for s in &t.samples {
        let left = x(s.time);
        if let Some(v) = s.value(field) {
            let normalized = if max > min && (max - min).is_finite() {
                ((v - min) / (max - min)) as f32
            } else {
                0.5
            };
            line.push(pos2(left, plot.bottom() - plot.height() * normalized));
        } else if t.fields.is_empty() {
            p.vline(left, plot.y_range(), (1., color));
        } else {
            segment(&p, std::mem::take(&mut line), color);
        }
    }
    segment(&p, line, color);
    p.vline(
        x(clock.time),
        area.y_range(),
        (1.5, ui.visuals().strong_text_color()),
    );
    if let Some(name) = t.fields.get(field) {
        response.on_hover_text(format!(
            "{name}   {} … {}\nDrag to seek",
            number(min),
            number(max)
        ));
    }
}

fn segment(p: &egui::Painter, line: Vec<Pos2>, color: Color32) {
    if line.len() == 1 {
        p.circle_filled(line[0], 2., color);
    } else if !line.is_empty() {
        p.add(egui::Shape::line(line, (1.6, color)));
    }
}
