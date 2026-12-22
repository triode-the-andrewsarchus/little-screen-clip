//! One room frame, in metres. X is the drummer's right, Y points into
//! the room and Z points up from the floor. Positive polar angles on a
//! playing surface still turn clockwise, as on the existing stage.
use super::*;
mod edit;
mod ray;
pub use edit::*;
#[cfg(test)]
mod tests;
use nalgebra::Vector3;
pub use ray::*;

pub type Point = Vector3<f32>;
pub const SOUND_SPEED: f32 = 343.;
pub const STAGE_WIDTH: f32 = 1.8;
const STAGE_MIDDLE: [f32; 2] = [0.5, 0.36];
const CLEARANCE: f32 = 0.01;
const LEGACY_PLANE: f32 = 0.85;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stand {
    /// None follows the dimensions of the current instrument.
    pub height: Option<f32>,
    /// Degrees from vertical toward the drummer. At 90 the batter is upright.
    pub tilt: f32,
    /// Rotation about world Z, also rotating the instrument's local axes.
    pub yaw: f32,
}

impl Stand {
    pub fn factory(id: usize) -> Self {
        let (tilt, yaw) = match kind(id) {
            KICK => (90., 0.),
            2 => (16., 12.),
            3 => (14., -12.),
            RIDE => (19., -40.),
            CRASH | SPLASH => (12., 0.),
            CHINA => (26., -48.),
            TAIKO => (28., 0.),
            ROTO => (19., 0.),
            _ => (0., 0.),
        };
        Self {
            height: None,
            tilt,
            yaw,
        }
    }

    fn valid(&self) -> bool {
        self.height.is_none_or(|z| (0.0..=10.).contains(&z))
            && (-180.0..=180.).contains(&self.tilt)
            && (-180.0..=180.).contains(&self.yaw)
    }

    pub fn nominal_height(id: usize, p: Piece) -> f32 {
        match p.role(id) {
            KICK => p.size * 0.0127 + 0.035,
            SNARE => 0.715,
            2 => 1.02,
            3 => 0.98,
            4 => 0.72,
            HAT => 0.995,
            CRASH => 1.39,
            RIDE => 1.17,
            SPLASH => 1.23,
            CHINA => 1.44,
            TIMP => 0.86,
            TAIKO => 1.06,
            ROTO => 0.96,
            _ => unreachable!(),
        }
    }
}

/// Preserve the 180 cm stage and the independent, movable stands of old kits.
/// A zero X offset places the kit on the room's centre line.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Placement {
    #[serde(deserialize_with = "super::layout::stands")]
    pub stands: [Stand; N],
    pub kit_x: f32,
    pub kit_y: f32,
    pub bar_y: f32,
    pub bar_yaw: f32,
    pub bar_tilt: f32,
    pub room_x: f32,
    pub room_yaw: f32,
    pub room_tilt: f32,
    pub room_angle: f32,
    pub room_pattern: Polar,
    /// Releasing a bar puts its two capsules on independent floor stands.
    pub overhead_stands: Option<[MicStand; 2]>,
    pub room_stands: Option<[MicStand; 2]>,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            stands: std::array::from_fn(Stand::factory),
            kit_x: 0.,
            kit_y: 1.4,
            bar_y: 0.,
            bar_yaw: 0.,
            bar_tilt: 0.,
            room_x: 0.,
            room_yaw: 0.,
            room_tilt: 100.,
            room_angle: 0.,
            room_pattern: Polar::Omni,
            room_stands: None,
            overhead_stands: None,
        }
    }
}

impl Placement {
    pub(super) fn valid(&self) -> bool {
        self.stands.iter().all(Stand::valid)
            && self
                .room_stands
                .iter()
                .chain(&self.overhead_stands)
                .flatten()
                .all(MicStand::valid)
            && [self.kit_x, self.kit_y, self.bar_y, self.room_x]
                .into_iter()
                .all(|v| v.abs() <= 30.)
            && [self.bar_yaw, self.bar_tilt, self.room_yaw, self.room_tilt]
                .into_iter()
                .all(|v| v.abs() <= 180.)
            && (0.0..=180.).contains(&self.room_angle)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub size: Point,
    pub origin: Point,
}

impl Bounds {
    pub fn new(k: &Kit) -> Self {
        let s = k.space;
        let position = &k.placement;
        Self {
            size: s.size(),
            origin: Point::new(s.width * 0.5 + position.kit_x, position.kit_y, 0.),
        }
    }

    pub fn world(&self, [x, y]: [f32; 2], z: f32) -> Point {
        self.origin
            + Point::new(
                (x - STAGE_MIDDLE[0]) * STAGE_WIDTH,
                (STAGE_MIDDLE[1] - y) * STAGE_WIDTH,
                z,
            )
    }

    pub fn stage(&self, position: Point) -> [f32; 2] {
        let d = (position - self.origin) / STAGE_WIDTH;
        [STAGE_MIDDLE[0] + d.x, STAGE_MIDDLE[1] - d.y]
    }

    fn fit(&self, position: Point, radius: Point) -> Point {
        Point::from_fn(|i, _| {
            let extent = (radius[i] + CLEARANCE).min(self.size[i] * 0.5);
            position[i].clamp(extent, self.size[i] - extent)
        })
    }
}

/// Orthonormal local axes. At zero tilt, toward points at the player.
/// At 90 degrees it points down the batter of the kick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub right: Point,
    pub toward: Point,
    pub normal: Point,
}
impl Frame {
    pub fn new(tilt: f32, yaw: f32) -> Self {
        let (s, c) = tilt.to_radians().sin_cos();
        // Preserve exact nulls for orthogonal axes (sin π, cos π/2).
        let snap = |x: f32| if x.abs() < 1e-7 { 0. } else { x };
        let (s, c) = (snap(s), snap(c));
        let (sy, cy) = yaw.to_radians().sin_cos();
        let (sy, cy) = (snap(sy), snap(cy));
        let right = Point::new(cy, sy, 0.);
        let normal = Point::new(s * sy, -s * cy, c);
        Self {
            right,
            toward: right.cross(&normal),
            normal,
        }
    }
    pub fn radial(&self, angle: f32) -> Point {
        let (s, c) = angle.sin_cos();
        self.right * c + self.toward * s
    }
    pub fn local(&self, world: Point) -> Point {
        Point::new(
            self.right.dot(&world),
            self.toward.dot(&world),
            self.normal.dot(&world),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instrument {
    pub role: usize,
    pub axes: Frame,
    pub anchor: Point,
    pub center: Point,
    pub faces: [Point; 2],
    pub radius: f32,
    pub depth: f32,
    pub limit: Option<Limit>,
}

impl Instrument {
    fn new(id: usize, k: &Kit, room: &Bounds) -> Self {
        let mount = k.placement.stands[id];
        let p = k.pieces[id];
        let axes = Frame::new(mount.tilt, mount.yaw);
        let radius = p.size * 0.0127;
        // Hi-hat closure is internal to the pair. Its moving gap affects
        // radiation and contact, not the stand or the room geometry.
        let depth = if metal(p.role(id)) {
            if p.role(id) == HAT {
                0.012
            } else {
                p.thickness * 0.001
            }
        } else {
            p.shell_cm() * 0.01
        };
        let front = axes.normal * (depth * 0.5);
        let from_center = if p.role(id) == KICK {
            Point::zeros()
        } else {
            front
        };
        let z = mount.height.unwrap_or_else(|| Stand::nominal_height(id, p));
        let requested = room.world(k.positions.0[id], z) - from_center;
        // The projection of a cylinder onto each world axis bounds both
        // the edges of tilted heads and the full width of an upright kick.
        let extents = axes
            .normal
            .map(|x| radius * (1. - x * x).max(0.).sqrt() + x.abs() * depth * 0.5);
        let center = room.fit(requested, extents);
        Self {
            role: p.role(id),
            axes,
            anchor: center + from_center,
            center,
            faces: [center + front, center - front],
            radius,
            depth,
            limit: Limit::between(requested, center),
        }
    }

    pub fn strike(&self, radius: f32, angle: f32) -> Point {
        self.faces[0] + self.axes.radial(angle) * (radius * self.radius)
    }

    pub fn contains(&self, point: Point) -> bool {
        let p = self.axes.local(point - self.center);
        p.z.abs() < self.depth * 0.5 && p.x.hypot(p.y) < self.radius
    }

    /// Estimate the excess path around the head on the last leg to
    /// an external capsule. Return zero when the segment clears the rim.
    pub fn head_detour(&self, bottom: bool, from: Point, to: Point) -> f32 {
        let face = self.faces[usize::from(bottom)];
        let outward = if bottom {
            -self.axes.normal
        } else {
            self.axes.normal
        };
        let near = (to - face).dot(&outward);
        let far = (face - from).dot(&outward);
        if far <= 0. || near < 0. || near + far < 1e-6 {
            return 0.;
        }
        let crossing = to + (from - to) * (near / (near + far));
        // Project the rim clearance onto the plane normal to the ray.
        // This is exact for normal incidence. It underestimates the path
        // around a tilted disc but stays continuous through its centre.
        let cosine = (near + far) / (to - from).norm();
        let offset = (self.radius - (crossing - face).norm()).max(0.) * cosine;
        let excess = |height: f32| {
            let along = height / cosine;
            along.hypot(offset) - along
        };
        excess(near) + excess(far)
    }

    pub fn close(&self, room: &Bounds, mic: Piece, bottom: bool) -> Capsule {
        let radial = self.axes.radial(mic.azimuth.to_radians());
        let internal = mic.inside.is_some();
        let outward = if bottom || internal {
            -self.axes.normal
        } else {
            self.axes.normal
        };
        let r = if internal {
            mic.radial.min(0.96)
        } else {
            mic.radial
        };
        let face = self.faces[usize::from(bottom)];
        let position = face + radial * (r * self.radius) + outward * (mic.close * 0.01);
        let (s, c) = mic.angle.to_radians().sin_cos();
        let mut capsule = Capsule::new(room, position, -outward * c - radial * s, mic.polar);
        if !internal && self.contains(capsule.position) {
            // Clip along the line from the head instead of sliding a
            // tilted under-mic through the shell at a wall or the floor.
            let delta = position - face;
            let fraction = (0..3)
                .filter(|&i| delta[i] != 0.)
                .map(|i| (capsule.position[i] - face[i]) / delta[i])
                .fold(1., f32::min);
            capsule.position = face + delta * fraction.clamp(0., 1.);
        }
        capsule.internal = internal;
        if r != mic.radial {
            capsule.limit.get_or_insert(Limit::Shell);
        }
        capsule
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Capsule {
    pub position: Point,
    pub axis: Point,
    pub pattern: Polar,
    pub limit: Option<Limit>,
    pub internal: bool,
}
impl Capsule {
    fn new(room: &Bounds, point: Point, axis: Point, pattern: Polar) -> Self {
        let position = room.fit(point, Point::zeros());
        Self {
            position,
            axis,
            pattern,
            limit: Limit::between(point, position),
            internal: false,
        }
    }
    pub fn cosine(&self, origin: Point) -> f32 {
        self.axis.dot(&unit(origin - self.position)).clamp(-1., 1.)
    }
    pub fn gain(&self, origin: Point) -> f32 {
        self.pattern.response(self.cosine(origin))
    }
}

pub fn unit(v: Point) -> Point {
    v.try_normalize(1e-7).unwrap_or_default()
}

struct Bar {
    center: Point,
    spacing: f32,
    frame: Frame,
    angle: f32,
    polar: Polar,
}
impl Bar {
    fn capsules(&self, bounds: &Bounds, independent: Option<[MicStand; 2]>) -> [Capsule; 2] {
        if let Some(stands) = independent {
            return stands.map(|s| {
                Capsule::new(
                    bounds,
                    s.position.into(),
                    Frame::new(s.tilt, s.yaw).normal,
                    self.polar,
                )
            });
        }
        let (s, c) = (self.angle.to_radians() * 0.5).sin_cos();
        [-1., 1.].map(|side| {
            let position = self.center + self.frame.right * (0.5 * side * self.spacing);
            let axis = self.frame.normal * c + self.frame.right * (side * s);
            Capsule::new(bounds, position, axis, self.polar)
        })
    }
}

// The pressure sampled by a close capsule is a patch of the playing
// surface, offset toward the microphone's axis. Radii below refer to the
// head (or plate), not to a second instrument coordinate system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footprint {
    pub height: f32,
    pub radius: f32,
    pub azimuth: f32,
    pub close_cm: f32,
    pub radial: f32,
    pub lift: f32,
}

impl Footprint {
    pub fn pair(p: Piece) -> [Self; 2] {
        [p.close_mic(), p.underside()].map(Self::from)
    }
}

impl From<Piece> for Footprint {
    // Free-standing measurements, and exact local coordinates for an
    // unconstrained mic. Rigid translation or rotation must not turn into
    // a stream of tiny changes to the pickup coefficients.
    fn from(mic: Piece) -> Self {
        let height = mic.close / (mic.size * 1.27);
        let offset = 0.90 * mic.polar.gradient() * height * mic.angle.to_radians().sin();
        Self {
            height,
            radius: (mic.radial - offset).max(0.),
            azimuth: mic.azimuth.to_radians(),
            close_cm: mic.close,
            radial: mic.radial,
            lift: mic.bass_lift(mic.close, mic.axis_cosine()),
        }
    }
}

impl Instrument {
    pub fn footprint(&self, mic: Piece, bottom: bool, capsule: Capsule) -> Footprint {
        if capsule.limit.is_none() {
            return Footprint::from(mic);
        }
        // A wall clamp can change both azimuth and radius while the
        // capsule still points in its original direction. Do the offset
        // in the tangent plane before converting back to polar form.
        let face = self.faces[usize::from(bottom)];
        let p = self.axes.local(capsule.position - face) / self.radius;
        let height = p.z.abs();
        let axis = self.axes.local(capsule.axis);
        let patch = p.xy() + axis.xy() * (0.90 * mic.polar.gradient() * height);
        let close_cm = height * self.radius * 100.;
        Footprint {
            height,
            radius: if patch.dot(&p.xy()) > 0. {
                patch.norm()
            } else {
                0.
            },
            azimuth: patch.y.atan2(patch.x),
            close_cm,
            radial: p.xy().norm(),
            lift: mic.bass_lift(close_cm, capsule.cosine(face)),
        }
    }
}

#[derive(Clone)]
pub struct Geometry {
    pub bounds: Bounds,
    pub instruments: [Instrument; N],
    pub close: [[Capsule; 2]; N],
    pub footprints: [[Footprint; 2]; N],
    pub overhead: [Capsule; 2],
    pub room: [Capsule; 2],
}

impl Kit {
    // Older kits store bar height in cm above a nominal drum plane.
    // Only this conversion knows about that plane. All acoustic paths
    // and the editor use height above the physical floor.
    pub fn overhead_height(&self) -> f32 {
        self.height * 0.01 + LEGACY_PLANE
    }
    // Project the displacement onto the stereo baseline. Move the
    // whole bar within its plane. No electronic delay is involved.
    pub fn balance_overheads(&mut self, id: usize) {
        let g = Geometry::new(self);
        let m = &mut self.placement;
        if let Some(stands) = &mut m.overhead_stands {
            // Shrink the longer arm, never push a capsule through a boundary.
            let source = g.instruments[id].anchor;
            let arms = g.overhead.map(|c| c.position - source);
            let far = usize::from(arms[1].norm_squared() > arms[0].norm_squared());
            stands[far].position = (source + unit(arms[far]) * arms[1 - far].norm()).into();
            return;
        }
        let center = Point::new(self.bar.offset * 0.01, m.bar_y, 0.);
        let baseline = Frame::new(0., m.bar_yaw).right;
        let offset = baseline.dot(&(g.instruments[id].anchor - g.bounds.origin - center));
        let balanced = center + baseline * offset;
        self.bar.offset = (balanced.x * 100.).clamp(-90., 90.);
        m.bar_y = balanced.y;
    }
    pub fn set_overhead_height(&mut self, z: f32) {
        self.height = ((z - LEGACY_PLANE) * 100.).clamp(40., 250.);
    }
}

impl Geometry {
    pub fn new(k: &Kit) -> Self {
        let bounds = Bounds::new(k);
        let instruments = std::array::from_fn(|i| Instrument::new(i, k, &bounds));
        let close = std::array::from_fn(|i| {
            [false, true]
                .map(|bottom| instruments[i].close(&bounds, k.pieces[i].mic(bottom), bottom))
        });
        let m = &k.placement;
        let overhead = Bar {
            center: bounds.origin + Point::new(k.bar.offset * 0.01, m.bar_y, k.overhead_height()),
            spacing: k.spread * 0.01,
            frame: Frame::new(180. - m.bar_tilt, m.bar_yaw),
            angle: k.bar.angle,
            polar: k.bar.pattern,
        }
        .capsules(&bounds, m.overhead_stands);
        let room = Bar {
            center: bounds.origin + Point::new(m.room_x, k.space.distance, k.space.height),
            spacing: k.space.spacing,
            frame: Frame::new(m.room_tilt, m.room_yaw),
            angle: m.room_angle,
            polar: m.room_pattern,
        }
        .capsules(&bounds, m.room_stands);
        Self {
            bounds,
            instruments,
            close,
            footprints: std::array::from_fn(|i| {
                [false, true].map(|bottom| {
                    instruments[i].footprint(
                        k.pieces[i].mic(bottom),
                        bottom,
                        close[i][usize::from(bottom)],
                    )
                })
            }),
            overhead,
            room,
        }
    }
}
