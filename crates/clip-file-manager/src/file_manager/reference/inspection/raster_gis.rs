use super::{Color32, Rect, Report, Ui, graph::Camera, pos2, refinement::Frame, vec2};
use clip_file_formats::inspection::raster_gis::{Display, Mode, Raster};
use egui::{Pos2, TextureHandle, Vec2};
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct State {
    source: Weak<Raster>,
    display: Option<Display>,
    camera: Camera,
    frame: Frame<Display>,
    outlines: bool,
    pinned: Option<[f32; 2]>,
}

impl State {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        poster: Option<&TextureHandle>,
        doc: &Report,
        r: &Arc<Raster>,
    ) {
        if !self.source.ptr_eq(&Arc::downgrade(r)) {
            *self = Self {
                source: Arc::downgrade(r),
                ..Self::default()
            };
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(&doc.summary);
            self.camera.tools(ui, false);
            if !r.borders.is_empty() {
                ui.checkbox(&mut self.outlines, "Country borders");
            }
        });
        let view = self.display.get_or_insert_with(|| r.initial());
        controls(ui, r, view);
        let view = *view;
        if view == r.initial() && poster.is_some() {
            self.frame = Frame::default();
        } else {
            let raster = r.clone();
            self.frame
                .update(ui, view, egui::TextureOptions::NEAREST, move |cancel| {
                    raster.render(view, cancel)
                });
        }
        if let Some(e) = &self.frame.error {
            ui.label(e);
        }
        let (sidebar, area) = super::panes(ui);
        let point = self.map(ui, area, poster, r);
        ui.scope_builder(egui::UiBuilder::new().max_rect(sidebar), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(sidebar));
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    inspector(ui, r, point, self.pinned.is_some(), view);
                });
        });
    }

    fn map(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        poster: Option<&TextureHandle>,
        r: &Raster,
    ) -> [f32; 2] {
        let fallback = self.pinned.unwrap_or([0.5; 2]);
        if !area.is_positive() {
            return fallback;
        }
        let response = ui.allocate_rect(area, egui::Sense::click_and_drag());
        self.camera.navigate(ui, area, &response);
        let [w, h] = r.size.map(|n| n as f32);
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
        let Some(t) = self
            .camera
            .transform_capped(area, bounds, None, f32::INFINITY)
        else {
            return fallback;
        };
        let image = t * bounds;
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 3., ui.visuals().faint_bg_color);
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        if let Some(texture) = self.frame.shown.as_ref().map(|s| &s.1).or(poster) {
            painter.image(texture.id(), image, uv, Color32::WHITE);
        }
        let hover = response
            .hover_pos()
            .filter(|p| image.contains(*p))
            .map(|p| {
                let uv = (p - image.min) / image.size();
                [uv.x, uv.y]
            });
        if response.clicked() {
            self.pinned = if self.pinned.is_some() { None } else { hover }
        }
        let point = self.pinned.or(hover).unwrap_or(fallback);
        let xy = |v: [f32; 2]| image.min + image.size() * Vec2::from(v);
        if self.outlines {
            let clip = painter.with_clip_rect(image);
            for [a, b] in &r.borders {
                let line = [xy(*a), xy(*b)];
                if !clip
                    .clip_rect()
                    .intersects(Rect::from_two_pos(line[0], line[1]))
                {
                    continue;
                }
                clip.line_segment(line, (2.5, Color32::BLACK.gamma_multiply(0.6)));
                clip.line_segment(line, (1., Color32::WHITE));
            }
        }
        if self.pinned.is_some() || hover.is_some() {
            painter.circle_stroke(xy(point), 6., (3., Color32::BLACK));
            painter.circle_stroke(xy(point), 6., (1.5, Color32::WHITE));
        }
        if self.frame.updating() {
            egui::Spinner::new().paint_at(
                ui,
                Rect::from_min_size(area.min + Vec2::splat(8.), Vec2::splat(16.)),
            );
        }
        point
    }
}

fn controls(ui: &mut Ui, r: &Raster, view: &mut Display) {
    ui.horizontal_wrapped(|ui| {
        for (mode, name) in [
            (Mode::Color, "RGB"),
            (Mode::Gray, "Gray"),
            (Mode::Terrain, "Terrain"),
            (Mode::Relief, "Relief"),
            (Mode::Palette, "Palette"),
        ] {
            if mode == Mode::Color && r.bands.len() < 3 || mode == Mode::Palette && !r.has_palette()
            {
                continue;
            }
            clip_ui::buttons::choice(ui, &mut view.mode, mode, name);
        }
        if view.mode != Mode::Palette && r.bands.len() > 1 {
            let labels = if view.mode == Mode::Color {
                &["R", "G", "B"][..]
            } else {
                &["Band"][..]
            };
            for (label, channel) in labels.iter().zip(&mut view.channels) {
                ui.label(*label);
                egui::ComboBox::from_id_salt(("raster band", label))
                    .width(52.)
                    .selected_text((*channel + 1).to_string())
                    .show_ui(ui, |ui| {
                        for (i, b) in r.bands.iter().enumerate() {
                            ui.selectable_value(channel, i, format!("{} · {}", i + 1, b.name));
                        }
                    });
            }
        }
        if matches!(view.mode, Mode::Color | Mode::Gray) {
            ui.checkbox(&mut view.stretch, "Stretch")
                .on_hover_text("Map each channel’s sampled range to black and white");
        }
        if ui.small_button("Original").clicked() {
            *view = r.initial();
        }
    });
}

fn inspector(ui: &mut Ui, r: &Raster, point: [f32; 2], pinned: bool, view: Display) {
    let sample = r.sample(point);
    let [x, y] = sample.pixel;
    ui.strong(format!("Column {x} · Row {y}"));
    ui.weak(if pinned {
        "Click to release"
    } else {
        "Hover to inspect · click to pin"
    });
    if let Some(location) = sample.location {
        let [east, north] = location.native;
        ui.monospace(format!("X  {east:.5}\nY  {north:.5}"));
        if r.epsg != Some(4326)
            && let Some([lon, lat]) = location.longitude_latitude
        {
            ui.label(format!("Lat {lat:.6}°\nLon {lon:.6}°"));
        }
    }
    ui.separator();
    if r.size != r.preview.map(|x| x as u32) {
        ui.weak(format!(
            "Nearest preview sample · {} × {}",
            r.preview[0], r.preview[1]
        ));
    }
    for (index, (band, value)) in r.bands.iter().zip(sample.values).enumerate() {
        ui.horizontal(|ui| {
            ui.strong(
                value
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "No data".into()),
            );
            ui.add(egui::Label::new(&band.name).truncate());
        });
        if let Some([lo, hi]) = band.range {
            let color = if view.mode == Mode::Color {
                let rgb = view.channels.map(|c| if c == index { 207 } else { 92 });
                Color32::from_rgb(rgb[0], rgb[1], rgb[2])
            } else {
                ui.visuals().selection.bg_fill
            };
            let (track, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 5.), egui::Sense::hover());
            ui.painter()
                .rect_filled(track, 2., ui.visuals().extreme_bg_color);
            if let Some(v) = value {
                let width = if hi > lo { (v - lo) / (hi - lo) } else { 0.5 };
                let bar =
                    Rect::from_min_size(track.min, vec2(track.width() * width, track.height()));
                ui.painter().rect_filled(bar, 2., color);
            }
            ui.weak(format!("{lo} to {hi}"));
        }
        ui.add_space(4.);
    }
    if let Some([left, bottom, right, top]) = r.bounds {
        ui.separator();
        ui.strong("Extent");
        ui.label(format!(
            "X  {left:.5} to {right:.5}\nY  {bottom:.5} to {top:.5}"
        ));
    }
    if let Some(no) = r.nodata {
        ui.label(format!("No data · {no}"));
    }
}

#[test]
fn a_new_channel_selection_replaces_the_previous_preview() {
    let doc = super::fixture("ridge.tif");
    let super::Visual::Raster(r) = &doc.visual else {
        panic!()
    };
    let context = egui::Context::default();
    let mut state = State::default();
    let paint = |state: &mut State, width: f32| {
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 540.))),
                    ..Default::default()
                },
                |ui| state.show(ui, None, &doc, r),
            )
            .drop_without_applying_deltas();
    };
    paint(&mut state, 1000.);
    state.frame.started -= 1.;
    paint(&mut state, 1000.);
    let display = Display {
        channels: [3, 0, 1],
        ..r.initial()
    };
    state.display = Some(display);
    state.outlines = true;
    paint(&mut state, 400.);
    state.frame.started -= 1.;
    crate::file_manager::tests::wait_for_preview(|| {
        paint(&mut state, 400.);
        state.frame.shown.as_ref().is_some_and(|s| s.0 == display)
    });
    assert!(state.frame.error.is_none());
}
