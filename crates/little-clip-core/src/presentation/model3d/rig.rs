//! BVH and robot link trees use the same parent-first kinematics. Keep their
//! editable pose in the viewer so multiple instances can share one source.
mod motion;
mod robot;
mod shapes;
use super::{
    Mark, Vec3,
    import::{Geometry, Transform, number},
};
pub(super) use motion::motion;
pub use motion::{MotionHeader, motion_header};
pub(super) use robot::robot;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const MAX_BYTES: usize = 32 << 20;
const MAX_JOINTS: usize = 2048;
const MAX_STROKES: usize = 48_000;

type Result<T> = std::result::Result<T, String>;
const X: Vec3 = Vec3::new(1., 0., 0.);
const Y: Vec3 = Vec3::new(0., 1., 0.);
const Z: Vec3 = Vec3::new(0., 0., 1.);
fn translation(offset: Vec3) -> Transform {
    Transform([X, Y, Z, offset])
}
fn rotation(axis: Vec3, radians: f32) -> Transform {
    let (sin, cos) = radians.sin_cos();
    let rotate =
        |v: Vec3| v.scale(cos) + axis.cross(v).scale(sin) + axis.scale(axis.dot(v) * (1. - cos));
    Transform([rotate(X), rotate(Y), rotate(Z), Vec3::ZERO])
}

#[derive(Clone, Debug)]
pub struct Joint {
    pub name: String,
    pub description: String,
    pub parent: Option<usize>,
    pub depth: usize,
    pub offset: Vec3,
    pub limits: Option<[f32; 2]>,
    pub linear: bool,
    rest: Transform,
    axis: Vec3,
    pivot: Transform,
    channels: Vec<Channel>,
    shapes: Vec<Shape>,
}

impl Joint {
    fn new(name: &str, parent: Option<usize>, depth: usize, rest: Transform) -> Self {
        Self {
            name: name.chars().take(160).collect(),
            description: String::new(),
            parent,
            depth,
            offset: rest.0[3],
            limits: None,
            linear: false,
            rest,
            axis: X,
            pivot: Transform::IDENTITY,
            channels: Vec::new(),
            shapes: Vec::new(),
        }
    }
    fn local(&self, step: &[f32], value: f32) -> Transform {
        let mut t = self.rest;
        for c in &self.channels {
            let v = step[c.index];
            t = t.compose(if c.linear {
                translation(c.axis.scale(v))
            } else {
                rotation(c.axis, v.to_radians())
            });
        }
        if let Some([min, max]) = self.limits {
            let v = value.clamp(min, max);
            let offset = if self.linear {
                translation(self.axis.scale(v))
            } else {
                rotation(self.axis, v)
            };
            t = t
                .compose(self.pivot)
                .compose(offset)
                .compose(self.pivot.rigid_inverse());
        }
        t
    }
}

#[derive(Clone, Debug)]
struct Shape {
    collision: bool,
    lines: Vec<Mark>,
}

#[derive(Clone, Debug)]
struct Channel {
    axis: Vec3,
    linear: bool,
    index: usize,
    label: String,
}

#[derive(Clone, Debug, Default)]
pub struct Rig {
    pub joints: Vec<Joint>,
    pub frames: usize,
    pub fps: f32,
    pub visual: bool,
    pub collision: bool,
    width: usize,
    values: Vec<f32>,
}

#[derive(Default)]
pub struct DisplayPose {
    pub marks: Vec<Mark>,
    pub positions: Vec<Vec3>,
}

impl Rig {
    pub(super) fn retained_bytes(&self) -> usize {
        self.values.capacity() * size_of::<f32>()
            + self.joints.capacity() * size_of::<Joint>()
            + self
                .joints
                .iter()
                .map(|j| {
                    j.name.capacity()
                        + j.description.capacity()
                        + j.channels.capacity() * size_of::<Channel>()
                        + j.shapes.capacity() * size_of::<Shape>()
                        + j.shapes
                            .iter()
                            .map(|s| s.lines.capacity() * size_of::<Mark>())
                            .sum::<usize>()
                })
                .sum::<usize>()
    }
    pub fn channels(&self, index: usize, frame: usize) -> impl Iterator<Item = (&str, f32)> {
        self.joints
            .get(index)
            .into_iter()
            .flat_map(|joint| &joint.channels)
            .filter_map(move |c| {
                self.values
                    .get(frame.checked_mul(self.width)?.checked_add(c.index)?)
                    .map(|v| (c.label.as_str(), *v))
            })
    }
    /// Recompute only the lightweight display lines of one requested pose.
    pub fn pose(
        &self,
        frame: usize,
        values: &[f32],
        visual: bool,
        collision: bool,
        selected: Option<usize>,
    ) -> DisplayPose {
        let start = frame.min(self.frames.saturating_sub(1)) * self.width;
        let step = &self.values[start..start + self.width];
        let mut world: Vec<Transform> = Vec::with_capacity(self.joints.len());
        let mut pose = DisplayPose::default();
        for (i, joint) in self.joints.iter().enumerate() {
            let parent = joint.parent.map(|j| world[j]);
            let displacement = values.get(i).copied().unwrap_or_default();
            let t = parent
                .unwrap_or(Transform::IDENTITY)
                .compose(joint.local(step, displacement));
            let location = t.0[3];
            let highlight = (Some(i) == selected).then_some([255, 195, 52]);
            pose.positions.push(location);
            pose.marks.push(Mark {
                start: location,
                end: None,
                color: highlight.or(Some([232, 155, 77])),
            });
            if let Some(p) = parent {
                pose.marks.push(Mark {
                    start: p.0[3],
                    end: Some(location),
                    color: highlight.or(Some([67, 176, 229])),
                });
            }
            for shape in &joint.shapes {
                if if shape.collision { collision } else { visual } {
                    pose.marks.extend(shape.lines.iter().map(|line| Mark {
                        start: t.point(line.start),
                        end: line.end.map(|p| t.point(p)),
                        color: highlight.or(line.color),
                    }));
                }
            }
            world.push(t);
        }
        pose
    }
    fn geometry(self, mut data: Geometry) -> Result<Geometry> {
        if self.joints.is_empty() {
            return Err("No joints or links".into());
        }
        data.details.marks = self.pose(0, &[], self.visual, !self.visual, None).marks;
        data.details.rig = Some(Box::new(self));
        Ok(data)
    }
}
