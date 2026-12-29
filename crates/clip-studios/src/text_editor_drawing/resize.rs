//! Native corner handles and retained live artwork transforms.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Grip {
    Corner { index: usize, proportional: bool },
    Turn,
}

pub(super) fn corners(bounds: Bounds) -> [[f64; 2]; 4] {
    let [w, h] = [bounds.width, bounds.height];
    [[0., 0.], [w, 0.], [w, h], [0., h]].map(|p| bounds.to_world(p))
}

fn knob(bounds: Bounds, scale: f64) -> [f64; 2] {
    bounds.to_world([bounds.width / 2., -30. / scale])
}

impl Grip {
    pub fn adjust(self, original: Bounds, point: [f64; 2], snap: bool) -> Bounds {
        match self {
            Self::Corner {
                index,
                proportional,
            } => resized(original, point, index, proportional),
            Self::Turn => {
                let [cx, cy] = original.center();
                if distance(point, [cx, cy]) < 1e-6 {
                    return original;
                }
                let angle = (point[0] - cx).atan2(cy - point[1]);
                if (angle - original.angle).sin().abs() < 1e-10
                    && (angle - original.angle).cos() > 0.
                {
                    return original;
                }
                let step = if snap { 15. } else { 0.1 };
                let degrees = (angle.to_degrees() / step).round() * step;
                turned(original, degrees)
            }
        }
    }
}

pub(super) fn turned(original: Bounds, degrees: f64) -> Bounds {
    let angle = degrees.rem_euclid(360.).to_radians();
    if (angle - original.angle).abs() < 1e-10 {
        return original;
    }
    Bounds { angle, ..original }
}

fn resized(original: Bounds, point: [f64; 2], index: usize, proportional: bool) -> Bounds {
    if distance(corners(original)[index], point) < 1e-8 {
        return original;
    }
    let [x, y] = original.to_local(point);
    let left = index == 0 || index == 3;
    let top = index < 2;
    let mut width = if left { original.width - x } else { x }.max(1.);
    let mut height = if top { original.height - y } else { y }.max(1.);
    if proportional {
        let scale = (width / original.width).max(height / original.height);
        width = original.width * scale;
        height = original.height * scale;
    }
    // The opposite corner stays fixed in the original local axes. Shift the
    // pivot with the new center before converting back to Excalidraw's box.
    let center = original.to_world([
        if left {
            original.width - width / 2.
        } else {
            width / 2.
        },
        if top {
            original.height - height / 2.
        } else {
            height / 2.
        },
    ]);
    Bounds {
        x: center[0] - width / 2.,
        y: center[1] - height / 2.,
        width,
        height,
        ..original
    }
}

/// Map native artwork from the old world axes to the new ones about the
/// moving center, expressed relative to the export's (often nonzero) origin.
fn affine(old: Bounds, next: Bounds, origin: [f64; 2]) -> [f32; 6] {
    let (s, c) = old.angle.sin_cos();
    let (sn, cn) = next.angle.sin_cos();
    let ratio = |a: f64, b: f64| if a == b { 1. } else { a / b };
    let (sx, sy) = (ratio(next.width, old.width), ratio(next.height, old.height));
    let a = cn * sx * c + sn * sy * s;
    let b = sn * sx * c - cn * sy * s;
    let d = cn * sx * s - sn * sy * c;
    let e = sn * sx * s + cn * sy * c;
    let [x, y] = old.center();
    let [u, v] = next.center();
    [
        a,
        b,
        d,
        e,
        u - origin[0] - a * (x - origin[0]) - d * (y - origin[1]),
        v - origin[1] - b * (x - origin[0]) - e * (y - origin[1]),
    ]
    .map(|n| n as f32)
}

impl DrawingEditor {
    pub(super) fn resize_handle(&self, model: &Scene, point: [f64; 2]) -> Option<Gesture> {
        if self.tool.is_some() || !self.resize_available {
            return None;
        }
        let item = self.single().filter(|i| !i.is_connector())?;
        let original = item.bounds;
        let turn = knob(original, self.camera.scale);
        let (grip, anchor) =
            if item.can_rotate() && distance(turn, point) * self.camera.scale <= 11. {
                (Grip::Turn, turn)
            } else {
                let (index, corner) = corners(original)
                    .into_iter()
                    .enumerate()
                    .find(|(_, p)| distance(*p, point) * self.camera.scale <= 8.)?;
                let proportional = matches!(item.kind, Kind::Text | Kind::Image);
                (
                    Grip::Corner {
                        index,
                        proportional,
                    },
                    corner,
                )
            };
        model.resize(&item.id, original).ok()?;
        Some(Gesture::Resize {
            id: item.id.clone(),
            original,
            current: original,
            grip,
            grab: [anchor[0] - point[0], anchor[1] - point[1]],
        })
    }

    pub(super) fn resize_motion(
        &mut self,
        ctx: &egui::Context,
        model: &Arc<Scene>,
        lines: &Arc<Lines>,
        id: &str,
        bounds: Bounds,
        origin: [f64; 2],
    ) -> Result<clip_ui::vectors::svg::Changes, String> {
        let plan = model.resize(id, bounds).map_err(|e| e.to_string())?;
        let old = model
            .items
            .iter()
            .find(|item| item.id == id)
            .ok_or("Resize element disappeared")?
            .bounds;
        let mut changes = self.movement_artwork(ctx, model, lines, plan.movement, origin);
        changes
            .transforms
            .insert(group_id("element", id), affine(old, bounds, origin));
        if let Some((label, target)) = plan.label {
            let before = model
                .items
                .iter()
                .find(|i| i.id == label)
                .ok_or("Bound label disappeared")?
                .bounds;
            // The native renderer uses the container angle even when an
            // imported label's own angle field is zero.
            let before = Bounds {
                angle: old.angle,
                ..before
            };
            changes
                .transforms
                .insert(group_id("element", &label), affine(before, target, origin));
        }
        Ok(changes)
    }

    pub(super) fn movement_artwork(
        &mut self,
        ctx: &egui::Context,
        model: &Arc<Scene>,
        lines: &Arc<Lines>,
        movement: little_clip_core::diagram::drawing::Movement,
        origin: [f64; 2],
    ) -> clip_ui::vectors::svg::Changes {
        clip_ui::vectors::svg::Changes {
            translations: movement
                .offsets
                .into_iter()
                .map(|(id, [x, y])| (group_id("element", &id), [x as f32, y as f32]))
                .collect(),
            replacements: self
                .connections
                .update(ctx, model, lines, movement.paths, origin),
            ..Default::default()
        }
    }

    pub(super) fn paint_resize_handles(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        accent: Color32,
    ) {
        let (Some(model), Some(item)) = (&self.model, self.single().filter(|i| !i.is_connector()))
        else {
            return;
        };
        let id = &item.id;
        let bounds = match self.gesture.as_ref().or(self.ghost.as_ref()) {
            Some(Gesture::Resize { current, .. }) => *current,
            Some(Gesture::Move { .. }) => return,
            _ => item.bounds,
        };
        if self.tool.is_some() || !self.resize_available || model.resize(id, bounds).is_err() {
            return;
        }
        if item.can_rotate() {
            self.paint_turn(painter, rect, bounds, accent);
        }
        for corner in corners(bounds) {
            let point = self.camera.screen(corner, rect);
            painter.rect_filled(
                Rect::from_center_size(point, egui::vec2(8.0, 8.0)),
                1.0,
                Color32::WHITE,
            );
            painter.rect_stroke(
                Rect::from_center_size(point, egui::vec2(8.0, 8.0)),
                1.0,
                egui::Stroke::new(1.0_f32, accent),
                egui::StrokeKind::Middle,
            );
        }
    }
    fn paint_turn(&self, painter: &egui::Painter, rect: Rect, bounds: Bounds, accent: Color32) {
        let active = matches!(
            self.gesture,
            Some(Gesture::Resize {
                grip: Grip::Turn,
                ..
            })
        );
        let center = self.camera.screen(knob(bounds, self.camera.scale), rect);
        let top = self
            .camera
            .screen(bounds.to_world([bounds.width / 2., 0.]), rect);
        let hovered = painter
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|p| rect.contains(p) && p.distance(center) <= 11.);
        if hovered || active {
            painter.ctx().set_cursor_icon(if active {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }
        let stroke = egui::Stroke::new(1.4, accent);
        painter.line_segment([top, center], stroke);
        let disc = if active || hovered { 11. } else { 9. };
        painter.circle(center, disc, Color32::WHITE, stroke);
        clip_ui::icons::Icon::RotateCw.paint(
            painter,
            Rect::from_center_size(center, Vec2::splat(13.)),
            accent,
        );
        if active {
            let size = egui::vec2(64., 22.).min(rect.size());
            let safe = rect.shrink2(size / 2.);
            let badge = Rect::from_center_size(safe.clamp(center - egui::vec2(0., 29.)), size);
            painter.rect_filled(badge, 5., Color32::from_black_alpha(210));
            painter.text(
                badge.center(),
                egui::Align2::CENTER_CENTER,
                format!("{:.1}°", bounds.angle.to_degrees()),
                egui::FontId::proportional(13.),
                Color32::WHITE,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corners_hold_the_opposite_anchor_and_proportional_resize_preserves_aspect() {
        let original = Bounds {
            x: -20.0,
            y: 15.0,
            width: 100.0,
            height: 50.0,
            angle: 0.0,
        };
        for corner in 0..4 {
            let point = corners(original)[corner];
            let moved = [
                point[0]
                    + if corner == 0 || corner == 3 {
                        -40.0
                    } else {
                        40.0
                    },
                point[1] + if corner < 2 { -30.0 } else { 30.0 },
            ];
            let next = resized(original, moved, corner, false);
            assert_eq!(
                corners(next)[(corner + 2) % 4],
                corners(original)[(corner + 2) % 4]
            );
            assert_eq!((next.width, next.height), (140.0, 80.0));
            let proportional = resized(original, moved, corner, true);
            assert!((proportional.width / proportional.height - 2.0).abs() < 1e-9);
        }
    }

    const BOARD: &str = include_str!("../../../../docs/examples/diagrams/drawing.excalidraw");
    fn selected_box(zoom: f64) -> (DrawingEditor, Arc<Scene>, Arc<Lines>) {
        let model = Arc::new(Scene::parse(BOARD).unwrap());
        let lines = Arc::new(clip_diagrams::diagram::retained::drawing_lines(BOARD).unwrap());
        let mut editor = DrawingEditor {
            model: Some(model.clone()),
            resize_available: true,
            selected: selection::roots(&model, &["capture".into(), "capture-label".into()])
                .unwrap(),
            ..Default::default()
        };
        editor.camera.scale = zoom;
        (editor, model, lines)
    }

    #[test]
    fn native_handles_plan_actual_artwork_and_bound_paths_without_source_mutation() {
        let (mut editor, model, lines) = selected_box(1.);
        assert_eq!(editor.selected, ["capture"]);
        let handle = editor.resize_handle(&model, [180.0, 150.0]).unwrap();
        assert!(matches!(
            handle,
            Gesture::Resize {
                grip: Grip::Corner { index: 2, .. },
                ..
            }
        ));
        let bounds = Bounds {
            x: 0.0,
            y: 40.0,
            width: 220.0,
            height: 130.0,
            angle: 0.0,
        };
        let changes = editor
            .resize_motion(
                &egui::Context::default(),
                &model,
                &lines,
                "capture",
                bounds,
                [-10.0, 30.0],
            )
            .unwrap();
        let expected = [
            220.0 / 180.0,
            0.0,
            0.0,
            130.0 / 110.0,
            10.0 - (220.0 / 180.0) * 10.0,
            10.0 - (130.0 / 110.0) * 10.0,
        ];
        for (actual, expected) in changes.transforms[&group_id("element", "capture")]
            .iter()
            .zip(expected)
        {
            assert!((f64::from(*actual) - expected).abs() < 1e-5);
        }
        assert!(
            !changes
                .translations
                .contains_key(&group_id("element", "capture"))
        );
        assert_eq!(model.source(), BOARD);
    }

    #[test]
    fn any_rotated_corner_can_resize_without_walking_the_opposite_corner() {
        let start = Bounds {
            x: -101.,
            y: 32.,
            width: 134.,
            height: 52.,
            angle: 0.,
        };
        let origin = [121., -57.];
        for degrees in [15., 90., 146.7, 230., 359.] {
            let old = turned(start, degrees);
            for (i, corner) in corners(old).into_iter().enumerate() {
                let point = [corner[0] + 14., corner[1] - 12.];
                let new = resized(old, point, i, false);
                assert!(distance(corners(old)[(i + 2) % 4], corners(new)[(i + 2) % 4]) < 1e-7);
                assert!(distance(corners(new)[i], point) < 1e-7);
                assert_eq!(resized(old, corner, i, false), old);
                let [a, b, c, d, e, f] = affine(old, new, origin).map(f64::from);
                for (x, y) in corners(old).into_iter().zip(corners(new)) {
                    let u = x[0] - origin[0];
                    let v = x[1] - origin[1];
                    let transformed =
                        [a * u + c * v + e + origin[0], b * u + d * v + f + origin[1]];
                    assert!(
                        distance(transformed, y) < 1e-4,
                        "{x:?} -> {transformed:?}, expected {y:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn shift_snaps_the_rotation_ring_at_any_zoom_and_a_click_keeps_precision() {
        let old = Bounds {
            x: 18.,
            y: -57.,
            width: 120.,
            height: 77.,
            angle: 0.7123456789,
        };
        for zoom in [0.25, 1., 8.] {
            let center = old.center();
            let knob_pos = knob(old, zoom);
            assert_eq!(Grip::Turn.adjust(old, knob_pos, false), old);
            assert!((distance(knob_pos, old.to_world([60., 0.])) * zoom - 30.).abs() < 1e-8);
            let point = knob(turned(old, -37.), zoom);
            let next = Grip::Turn.adjust(old, point, true);
            assert_eq!(next.center(), center);
            assert!((next.angle.to_degrees() - 330.).abs() < 1e-8);
            let free = Grip::Turn.adjust(old, point, false);
            assert!((free.angle.to_degrees() - 323.).abs() < 1e-8);
            assert_eq!(Grip::Turn.adjust(old, center, true), old);
        }
    }

    #[test]
    fn vector_artwork_follows_the_turn_including_the_bound_text() {
        let (mut editor, model, lines) = selected_box(1.5);
        let old = model.items[0].bounds;
        let gesture = editor
            .resize_handle(&model, knob(old, editor.camera.scale))
            .unwrap();
        assert!(matches!(
            gesture,
            Gesture::Resize {
                grip: Grip::Turn,
                ..
            }
        ));
        let origin = [17., -9.];
        let changes = editor
            .resize_motion(
                &egui::Context::default(),
                &model,
                &lines,
                "capture",
                turned(old, 90.),
                origin,
            )
            .unwrap();
        let shape = changes.transforms[&group_id("element", "capture")];
        let label = changes.transforms[&group_id("element", "capture-label")];
        for ([a, b, c, d, e, f], expected) in
            [(shape, [0., 1., -1., 0., 177., 31.]), (label, shape)]
        {
            for (v, target) in [a, b, c, d, e, f].into_iter().zip(expected) {
                assert!((v - target).abs() < 1e-5, "{v} vs {target}");
            }
        }
        assert_eq!(changes.transforms.len(), 2);
        assert_eq!(model.source(), BOARD);
    }
}
