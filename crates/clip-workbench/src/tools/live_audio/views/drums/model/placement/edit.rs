//! Edit the physical stands in the same room frame used for propagation.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Destination {
    Close(usize, bool),
    Overhead(usize),
    Room(usize),
}

impl Bounds {
    pub fn place(&self, k: &mut Kit, id: usize, position: Point) {
        let [x, y] = self.stage(position);
        k.move_piece(id, [x.clamp(0., 1.), y.clamp(0., 0.72)]);
    }
}

impl Destination {
    pub fn mic(self, g: &Geometry) -> Capsule {
        match self {
            Self::Close(i, bottom) => g.close[i][usize::from(bottom)],
            Self::Overhead(side) => g.overhead[side],
            Self::Room(side) => g.room[side],
        }
    }

    pub fn pair(self) -> Option<(Pair, usize)> {
        match self {
            Self::Overhead(i) => Some((Pair::Overheads, i)),
            Self::Room(i) => Some((Pair::Room, i)),
            Self::Close(..) => None,
        }
    }

    pub fn move_to(self, k: &mut Kit, g: &Geometry, position: Point) {
        if let Some((pair, side)) = self.pair() {
            if let Some(stands) = pair.stands(&mut k.placement) {
                stands[side].position = g.bounds.fit(position, Point::zeros()).into();
            } else {
                pair.translate(k, position - self.mic(g).position);
            }
        } else if let Self::Close(id, bottom) = self {
            let body = &g.instruments[id];
            let mic = &mut k.pieces[id];
            let local = body.axes.local(position - body.faces[usize::from(bottom)]);
            let mut settings = mic.mic(bottom);
            let [min, max] = settings.mic_limits();
            let inside = settings.inside.is_some();
            let radius = local.x.hypot(local.y);
            // Keep the last azimuth at the pole so a tilted mic doesn't
            // swivel midway through a drag straight toward the centre.
            if radius > 1e-6 {
                settings.azimuth = local.y.atan2(local.x).to_degrees();
            }
            settings.radial = (radius / body.radius).min(if inside { 0.96 } else { 1. });
            let axis = if bottom || inside { -local.z } else { local.z };
            settings.close = (axis * 100.).clamp(min, max);
            mic.position_mic(settings, bottom);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Surface(Wall),
    Shell,
}

impl Limit {
    pub(super) fn between(requested: Point, actual: Point) -> Option<Self> {
        let delta = actual - requested;
        (requested != actual).then(|| {
            let axis = delta.iamax();
            Self::Surface(Wall::ALL[2 * axis + usize::from(delta[axis] < 0.)])
        })
    }
}

/// A stand stays in the room when someone moves the kit. A stereo bar
/// travels with the kit. Restoring it recalls the previous bar settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MicStand {
    pub position: [f32; 3],
    pub tilt: f32,
    pub yaw: f32,
}

impl MicStand {
    fn from_capsule(c: Capsule) -> Self {
        let mut stand = Self {
            position: c.position.into(),
            tilt: 0.,
            yaw: 0.,
        };
        stand.aim(c.axis);
        stand
    }

    pub fn aim(&mut self, direction: Point) {
        let horizontal = direction.x.hypot(direction.y);
        if horizontal > 1e-6 {
            self.yaw = direction.x.atan2(-direction.y).to_degrees();
        }
        if direction.norm_squared() > 1e-12 {
            self.tilt = horizontal.atan2(direction.z).to_degrees();
        }
    }

    pub(super) fn valid(&self) -> bool {
        self.position.into_iter().all(|x| (0.0..=12.).contains(&x))
            && (0.0..=180.).contains(&self.tilt)
            && self.yaw.abs() <= 180.
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pair {
    Overheads,
    Room,
}

impl Pair {
    pub fn stands(self, m: &mut Placement) -> &mut Option<[MicStand; 2]> {
        match self {
            Self::Overheads => &mut m.overhead_stands,
            Self::Room => &mut m.room_stands,
        }
    }

    pub fn capsules(self, g: &Geometry) -> [Capsule; 2] {
        match self {
            Self::Overheads => g.overhead,
            Self::Room => g.room,
        }
    }

    pub fn unlink(self, k: &mut Kit, g: &Geometry) {
        *self.stands(&mut k.placement) = Some(self.capsules(g).map(MicStand::from_capsule));
    }

    fn translate(self, k: &mut Kit, delta: Point) {
        match self {
            Self::Overheads => {
                k.bar.offset = (k.bar.offset + delta.x * 100.).clamp(-90., 90.);
                k.placement.bar_y = (k.placement.bar_y + delta.y).clamp(-30., 30.);
                k.set_overhead_height(k.overhead_height() + delta.z);
            }
            Self::Room => {
                let s = &mut k.space;
                k.placement.room_x = (k.placement.room_x + delta.x).clamp(-30., 30.);
                s.distance = (s.distance + delta.y).clamp(0.9, s.depth - 1.7);
                s.height = (s.height + delta.z).clamp(0.35, s.ceiling - 0.2);
            }
        }
    }
}
