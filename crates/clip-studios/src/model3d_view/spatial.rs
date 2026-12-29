//! Per-view camera-independent source controls and cached posed geometry.
use super::*;
use clip_ui::animation::Transport;
use little_clip_core::model3d::{CloudColor, DisplayPose, Mark, Rig};

#[derive(Default)]
pub(super) struct Controls {
    pub scene: super::scene::Controls,
    color: CloudColor,
    station: Option<usize>,
    hide_cameras: bool,
    pose: Option<DisplayPose>,
    joint: usize,
    transport: Transport,
    visual: bool,
    collision: bool,
    positions: Vec<f32>,
}

impl Controls {
    pub fn show(&mut self, ui: &mut egui::Ui, mesh: &Model3d) {
        self.scene.show(ui, mesh);
        if let Some(cloud) = &mesh.details.cloud {
            ui.horizontal_wrapped(|ui| {
                self.stations(ui, cloud);
                if cloud.sample_count() == 0 {
                    return;
                }
                ui.label("Point color");
                let (rgb, intensity) = cloud.channels(self.station);
                if self.color == CloudColor::Intensity && !intensity {
                    self.color = CloudColor::Elevation;
                }
                if rgb {
                    ui.selectable_value(&mut self.color, CloudColor::Source, "RGB");
                } else if self.color == CloudColor::Source {
                    self.color = CloudColor::Elevation;
                }
                ui.selectable_value(&mut self.color, CloudColor::Elevation, "Elevation");
                if intensity {
                    ui.selectable_value(&mut self.color, CloudColor::Intensity, "Intensity");
                }
                if cloud.has_classification {
                    ui.selectable_value(
                        &mut self.color,
                        CloudColor::Classification,
                        "Classification",
                    )
                    .on_hover_text(
                        "Ground is brown, vegetation green, buildings red and water blue",
                    );
                }
            });
            if let Some(station) = self.station.and_then(|i| cloud.stations.get(i)) {
                ui.small(&station.info);
            }
        }
        if let Some(rig) = &mesh.details.rig {
            self.articulation(ui, rig);
        }
    }
    fn stations(&mut self, ui: &mut egui::Ui, cloud: &little_clip_core::model3d::Cloud) {
        if cloud.stations.is_empty() {
            return;
        }
        let all = if cloud.cameras {
            "All cameras"
        } else {
            "All scans"
        };
        let label = self
            .station
            .and_then(|i| cloud.stations.get(i))
            .map_or(all, |s| s.label.as_str());
        egui::ComboBox::from_id_salt("survey-station")
            .selected_text(label)
            .width(195.)
            .truncate()
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.station, None, all);
                egui::ScrollArea::vertical().max_height(230.).show_rows(
                    ui,
                    ui.spacing().interact_size.y,
                    cloud.stations.len(),
                    |ui, range| {
                        for i in range {
                            ui.selectable_value(
                                &mut self.station,
                                Some(i),
                                &cloud.stations[i].label,
                            );
                        }
                    },
                );
            });
        if cloud.cameras && cloud.sample_count() > 0 {
            ui.checkbox(&mut self.hide_cameras, "Hide cameras");
        }
    }

    fn articulation(&mut self, ui: &mut egui::Ui, rig: &Rig) {
        if self.positions.len() != rig.joints.len() {
            self.positions = rig
                .joints
                .iter()
                .map(|j| j.limits.map_or(0., |[lo, hi]| 0f32.clamp(lo, hi)))
                .collect();
            self.visual = rig.visual;
            self.collision = !self.visual;
            self.joint = rig
                .joints
                .iter()
                .position(|j| j.limits.is_some())
                .unwrap_or(0);
            self.pose = None;
        }
        let previous = self.transport.frame;
        let frame = self.transport.show(ui, rig.frames, rig.fps);
        let mut changed = frame != previous || self.pose.is_none();
        ui.horizontal_wrapped(|ui| {
            changed |= self.picker(ui, rig);
            if rig.visual {
                changed |= ui.checkbox(&mut self.visual, "Visual").changed();
            }
            if rig.collision {
                changed |= ui.checkbox(&mut self.collision, "Collision").changed();
            }
            let joint = &rig.joints[self.joint];
            if let Some([lo, hi]) = joint.limits {
                let position = &mut self.positions[self.joint];
                let units = if joint.linear { " m" } else { " rad" };
                changed |= ui
                    .add(egui::Slider::new(position, lo..=hi).suffix(units))
                    .changed();
                if ui.button("Reset joints").clicked() {
                    for (value, joint) in self.positions.iter_mut().zip(&rig.joints) {
                        *value = joint.limits.map_or(0., |[lo, hi]| 0f32.clamp(lo, hi));
                    }
                    changed = true;
                }
            }
        });
        if changed {
            self.pose = Some(rig.pose(
                frame,
                &self.positions,
                self.visual,
                self.collision,
                Some(self.joint),
            ));
        }
        let joint = &rig.joints[self.joint];
        egui::CollapsingHeader::new("Joint details").show(ui, |ui| {
            let p = joint.offset;
            ui.label(format!("Offset   {:.3}   {:.3}   {:.3}", p.x, p.y, p.z));
            if !joint.description.is_empty() {
                ui.label(&joint.description);
            }
            if rig.frames > 0 {
                channels(ui, rig, self.joint, frame);
            }
        });
    }
    fn picker(&mut self, ui: &mut egui::Ui, rig: &Rig) -> bool {
        let old = self.joint;
        let label = |i: usize| format!("{}  {}", i + 1, rig.joints[i].name);
        egui::ComboBox::from_id_salt("joint-list")
            .selected_text(label(old))
            .width(ui.available_width().clamp(100., 185.))
            .truncate()
            .show_ui(ui, |ui| {
                egui::ScrollArea::vertical().max_height(230.).show_rows(
                    ui,
                    ui.spacing().interact_size.y,
                    rig.joints.len(),
                    |ui, range| {
                        for i in range {
                            ui.horizontal(|ui| {
                                ui.add_space(rig.joints[i].depth.min(16) as f32 * 9.);
                                ui.selectable_value(&mut self.joint, i, label(i));
                            });
                        }
                    },
                );
            });
        old != self.joint
    }
}

fn channels(ui: &mut egui::Ui, rig: &Rig, joint: usize, frame: usize) {
    ui.horizontal_wrapped(|ui| {
        for (n, (name, value)) in rig.channels(joint, frame).enumerate() {
            ui.vertical(|ui| {
                ui.small(format!("{name}  {value:.2}"));
                let (rect, _) = ui.allocate_exact_size(Vec2::new(115., 30.), egui::Sense::hover());
                let paint = ui.painter_at(rect);
                let steps = rig.frames.clamp(2, 128) - 1;
                let values = (0..=steps)
                    .map(|i| {
                        rig.channels(joint, i * (rig.frames - 1) / steps)
                            .nth(n)
                            .map_or(0., |(_, v)| v)
                    })
                    .collect::<Vec<_>>();
                let lo = values.iter().copied().fold(f32::INFINITY, f32::min);
                let hi = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let points = values
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        Pos2::new(
                            rect.left() + rect.width() * i as f32 / steps as f32,
                            rect.center().y
                                - rect.height() * 0.45 * (2. * v - lo - hi) / (hi - lo).max(1e-6),
                        )
                    })
                    .collect();
                paint.add(egui::Shape::line(
                    points,
                    Stroke::new(1.4, ui.visuals().hyperlink_color),
                ));
                let x = rect.left() + rect.width() * frame as f32 / (rig.frames - 1).max(1) as f32;
                paint.vline(
                    x,
                    rect.y_range(),
                    Stroke::new(1., ui.visuals().text_color()),
                );
            });
        }
    });
}

pub(super) struct ProjectedMarks<'a> {
    pub controls: Option<&'a Controls>,
    pub moving: bool,
    pub zoom: f32,
    pub budget: usize,
}

impl ProjectedMarks<'_> {
    fn samples(&self, mesh: &Model3d) -> usize {
        if mesh.details.cloud.is_none() || self.controls.is_none() {
            return self.budget;
        }
        if self.moving {
            return self.budget.min(20_000);
        }
        // Zoom exposes a smaller area. Increase the density of surviving samples
        // while rejecting points outside the clip rectangle before tessellation.
        self.budget
            .min((72_000. * self.zoom.max(1.).powi(2)) as usize)
    }

    // Keep camera edges intact when reducing point density during motion.
    fn ranges(&self, mesh: &Model3d, n: usize) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let Some(cloud) = &mesh.details.cloud else {
            return (0..n, 0..0);
        };
        let selected = self
            .controls
            .and_then(|state| state.station)
            .and_then(|i| cloud.stations.get(i));
        if !cloud.cameras {
            return (selected.map_or(0..n, |s| s.marks.clone()), 0..0);
        }
        let points = cloud.sample_count();
        let edges = if self.controls.is_some_and(|state| state.hide_cameras) {
            0..0
        } else {
            selected.map_or(points..n, |s| s.marks.clone())
        };
        (0..points, edges)
    }
    pub fn paint(
        &self,
        mesh: &Model3d,
        painter: &egui::Painter,
        accent: Color32,
        project: impl Fn(&Vec3) -> (Pos2, f32),
    ) {
        let pose = self.controls.and_then(|c| c.pose.as_ref());
        let marks: &[Mark] = pose.map_or(&mesh.details.marks, |p| &p.marks);
        let (points, lines) = self.ranges(mesh, marks.len());
        let step = triangle_sample_step(points.len(), self.samples(mesh));
        let mut dots = egui::epaint::Mesh::default();
        let visible = painter.clip_rect().expand(3.);
        for i in points.step_by(step).chain(lines) {
            let mark = &marks[i];
            let start = project(&mark.start).0;
            if mark.end.is_none() && !visible.contains(start) {
                continue;
            }
            let rgb = match (&mesh.details.cloud, self.controls) {
                (Some(c), Some(state)) if mark.end.is_none() => {
                    Some(c.color(state.color, i, mark.start.z))
                }
                _ => mark.color,
            };
            let color = rgb.map_or(accent, |[r, g, b]| Color32::from_rgb(r, g, b));
            if let Some(end) = mark.end {
                painter.line_segment(
                    [start, project(&end).0],
                    Stroke::new(
                        if mesh.details.rig.is_some() {
                            2.0
                        } else {
                            1.25
                        },
                        color,
                    ),
                );
            } else {
                let side = if mesh.details.rig.is_some() { 6. } else { 2.5 };
                dots.add_colored_rect(
                    egui::Rect::from_center_size(start, Vec2::splat(side)),
                    color,
                );
            }
        }
        if !dots.is_empty() {
            painter.add(dots);
        }
        if let (Some(pose), Some(state)) = (pose, self.controls)
            && let Some(p) = pose.positions.get(state.joint)
        {
            painter.circle_stroke(project(p).0, 6., Stroke::new(2., accent));
        }
    }
}
