use super::*;
use egui::{Align2, FontId, Painter, Pos2, Response, Sense, TextureOptions, Vec2};

const INK: Color32 = Color32::from_gray(222);
const AXES: [Color32; 3] = [
    Color32::from_rgb(255, 132, 116),
    Color32::from_rgb(104, 220, 173),
    Color32::from_rgb(118, 187, 255),
];

impl Explorer {
    pub(super) fn sections(&mut self, ui: &mut Ui, area: Rect, study: &Arc<Study>, series: usize) {
        if area.width() < 50. || area.height() < 50. {
            return;
        }
        ui.allocate_rect(area, Sense::hover());
        let v = &study.volumes[series];
        let single = v.single_plane();
        let expanded = self.expanded;
        for (i, plane) in Plane::ALL.into_iter().enumerate() {
            if single.is_some_and(|p| p != plane) || expanded.is_some_and(|j| j != i) {
                continue;
            }
            let rect = if single.is_some() || expanded.is_some() {
                area
            } else {
                cell(area, i)
            };
            let response = ui.interact(
                rect,
                ui.scope_id().with(("plane", i)),
                Sense::click_and_drag(),
            );
            self.section(ui, &response, study, series, plane);
            if response.double_clicked() && single.is_none() {
                self.expanded = expanded.is_none().then_some(i);
            }
        }
        if single.is_none() && expanded.is_none_or(|i| i == 3) {
            let rect = if expanded.is_some() {
                area
            } else {
                cell(area, 3)
            };
            let response = ui.interact(
                rect,
                ui.scope_id().with("projection"),
                Sense::click_and_drag(),
            );
            self.volume(ui, &response, study, series);
            if response.double_clicked() {
                self.expanded = expanded.is_none().then_some(3);
            }
        }
    }

    fn section(
        &mut self,
        ui: &Ui,
        response: &Response,
        study: &Arc<Study>,
        series: usize,
        plane: Plane,
    ) {
        let v = &study.volumes[series];
        let rect = response.rect;
        let painter = ui.painter_at(rect);
        let [u, t, w] = plane.axes();
        let extent = v.grid.extent();
        let size = v.grid.size;
        let area = picture(rect, vec2(extent[u], extent[t]));
        if !area.is_positive() {
            return;
        }
        self.navigate(ui, response, area, plane, size);
        let slice = self.point[w];
        let display = self.display;
        let frame = &mut self.slices[w];
        let owned = study.clone();
        frame.update(
            ui,
            (slice, display),
            TextureOptions::NEAREST,
            move |cancel| owned.volumes[series].slice(plane, slice, display, cancel),
        );
        let name = plane.name(v.grid.anatomical);
        let count = v.grid.original[w];
        let shown = frame.shown.as_ref().map_or(slice, |s| s.0.0);
        let mut p = self.point;
        p[w] = shown;
        let at = v.grid.original_point(p)[w] + 1;
        let title = if count > 1 {
            format!("{name}   {at} / {count}")
        } else {
            name.to_owned()
        };
        paint(&painter, rect, area, frame, &title, AXES[w]);
        if self.crosshair && frame.shown.is_some() {
            crosshair(&painter, area, plane, self.point, size);
        }
        if v.grid.anatomical && rect.width() > 96. && rect.height() > 88. {
            orientation(&painter, rect, plane);
        }
        if v.grid.mm && rect.width() > 130. && rect.height() > 95. {
            scale(&painter, rect, area.width() / extent[u]);
        }
    }

    fn navigate(
        &mut self,
        ui: &Ui,
        response: &Response,
        area: Rect,
        plane: Plane,
        size: [usize; 3],
    ) {
        let [u, t, w] = plane.axes();
        if response.hovered() && size[w] > 1 {
            self.wheel[w] += ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y)) / 24.;
            let steps = self.wheel[w].trunc() as isize;
            self.wheel[w] -= steps as f32;
            self.point[w] = self.point[w].saturating_add_signed(steps).min(size[w] - 1);
        }
        if (response.clicked() || response.dragged())
            && let Some(pos) = response
                .interact_pointer_pos()
                .filter(|p| area.contains(*p) || response.dragged())
        {
            let uv = (pos - area.min) / area.size();
            self.point[u] = ((uv.x * size[u] as f32) as usize).min(size[u] - 1);
            self.point[t] = (((1. - uv.y) * size[t] as f32) as usize).min(size[t] - 1);
            self.crosshair = true;
        }
    }

    fn volume(&mut self, ui: &Ui, response: &Response, study: &Arc<Study>, series: usize) {
        let delta = response.drag_delta();
        if response.hovered() {
            let scroll = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            self.camera.zoom = (self.camera.zoom * (scroll * 0.005).exp()).clamp(0.5, 8.);
        }
        self.camera.yaw -= delta.x * 0.015;
        self.camera.pitch = (self.camera.pitch + delta.y * 0.015).clamp(-1.57, 1.57);
        let rect = response.rect;
        let area = picture(rect, Vec2::splat(1.));
        let (camera, display) = (self.camera, self.display);
        let edge = if response.dragged() {
            96
        } else {
            (area.width() * ui.ctx().pixels_per_point()).clamp(128., 256.) as usize
        };
        let owned = study.clone();
        self.projection.update(
            ui,
            (camera, display, edge),
            TextureOptions::LINEAR,
            move |cancel| owned.volumes[series].project(camera, display, edge, cancel),
        );
        let title = if camera.maximum {
            "3D · Maximum"
        } else {
            "3D · Volume"
        };
        paint(
            &ui.painter_at(rect),
            rect,
            area,
            &self.projection,
            title,
            INK,
        );
    }
}

pub(super) fn cell(area: Rect, i: usize) -> Rect {
    let size = (area.size() - Vec2::splat(4.)) * 0.5;
    let shift = vec2((i % 2) as f32, (i / 2) as f32) * (size + Vec2::splat(4.));
    Rect::from_min_size(area.min + shift, size)
}

fn picture(mut rect: Rect, extent: Vec2) -> Rect {
    rect.min.y += 17.;
    rect = rect.shrink2(vec2(13., 6.));
    Rect::from_center_size(
        rect.center(),
        extent * (rect.size() / extent).min_elem().max(0.),
    )
}

fn paint<K: Copy + PartialEq>(
    p: &Painter,
    rect: Rect,
    area: Rect,
    frame: &Frame<K>,
    title: &str,
    color: Color32,
) {
    p.rect_filled(rect, 3., Color32::BLACK);
    if let Some((_, tex)) = &frame.shown {
        let tint = if frame.updating() {
            Color32::from_gray(155)
        } else {
            Color32::WHITE
        };
        p.image(
            tex.id(),
            area,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            tint,
        );
    }
    p.text(
        rect.left_top() + vec2(7., 4.),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(12.),
        color,
    );
    if let Some(error) = &frame.error {
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            error,
            FontId::proportional(12.),
            INK,
        );
    } else if frame.updating() {
        let here = if frame.shown.is_some() {
            rect.right_top() + vec2(-10., 11.)
        } else {
            rect.center()
        };
        p.circle_filled(here, 3., color);
    }
}

fn crosshair(p: &Painter, rect: Rect, plane: Plane, point: [usize; 3], size: [usize; 3]) {
    let [u, t, _] = plane.axes();
    let fraction = |i: usize| (point[i] as f32 + 0.5) / size[i] as f32;
    let center = rect.min + rect.size() * vec2(fraction(u), 1. - fraction(t));
    let p = p.with_clip_rect(rect);
    for (axis, d) in [(u, Vec2::Y), (t, Vec2::X)] {
        for dir in [d, -d] {
            let line = [center + dir * 5., center + dir * rect.size().max_elem()];
            p.line_segment(line, (2.5, Color32::BLACK.gamma_multiply(0.65)));
            p.line_segment(line, (1., AXES[axis]));
        }
    }
}

fn orientation(p: &Painter, rect: Rect, plane: Plane) {
    let mut r = rect.shrink(7.);
    r.min.y += 11.;
    let anchors = [
        r.left_center(),
        r.right_center(),
        r.center_top(),
        r.center_bottom(),
    ];
    for (pos, label) in anchors.into_iter().zip(plane.axis_labels()) {
        p.rect_filled(
            Rect::from_center_size(pos, vec2(12., 13.)),
            1.,
            Color32::from_black_alpha(175),
        );
        p.text(
            pos,
            Align2::CENTER_CENTER,
            label,
            FontId::monospace(11.),
            INK,
        );
    }
}

fn scale(p: &Painter, r: Rect, px_per_mm: f32) {
    let target = (r.width() * 0.25).min(86.) / px_per_mm;
    let (m, _) =
        little_clip_core::geography::units::Units::Metric.scale_bar(f64::from(target) * 0.001);
    let mm = (1000. * m) as f32;
    let end = r.right_bottom() - vec2(9., 8.);
    let start = end - vec2(px_per_mm * mm, 0.);
    if start.x < r.center().x {
        return;
    }
    let label = if mm < 0.1 {
        format!("{} μm", mm * 1000.)
    } else {
        format!("{mm} mm")
    };
    let text = p.layout_no_wrap(label, FontId::monospace(10.), INK);
    let pos = end - text.size() - vec2(0., 4.);
    p.rect_filled(
        Rect::from_min_max(pos.min(start) - vec2(3., 1.), end + vec2(3., 3.)),
        2.,
        Color32::from_black_alpha(170),
    );
    p.galley(pos, text, INK);
    p.line_segment([start, end], (1.4, INK));
}
