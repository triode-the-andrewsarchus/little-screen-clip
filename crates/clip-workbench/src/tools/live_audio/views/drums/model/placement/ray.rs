//! Direct and specular paths. The source departure and receiver look
//! directions are both in the room frame. Unfold only during construction.
use super::{Bounds, Capsule, Point, SOUND_SPEED, unit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wall {
    Left,
    Right,
    Back,
    Front,
    Floor,
    Ceiling,
}
impl Wall {
    pub const ALL: [Self; 6] = [
        Self::Left,
        Self::Right,
        Self::Back,
        Self::Front,
        Self::Floor,
        Self::Ceiling,
    ];

    pub fn axis(self) -> usize {
        self as usize / 2
    }
    fn plane(self, bounds: &Bounds) -> f32 {
        if (self as usize).is_multiple_of(2) {
            0.
        } else {
            bounds.size[self.axis()]
        }
    }
    fn image(self, bounds: &Bounds, mut point: Point) -> Point {
        point[self.axis()] = 2. * self.plane(bounds) - point[self.axis()];
        point
    }
    // Trace from the capsule back to the unfolded source. In the two
    // wall case only the path that hits the chosen last wall first exists.
    fn intercept(self, bounds: &Bounds, start: Point, end: Point) -> Option<Point> {
        let axis = self.axis();
        let offset = end - start;
        let t = (self.plane(bounds) - start[axis]) / offset[axis];
        const EPS: f32 = 2e-6;
        if !(-EPS..=1. + EPS).contains(&t) {
            return None;
        }
        let mut point = start + offset * t.clamp(0., 1.);
        point[axis] = self.plane(bounds);
        (0..3)
            .all(|i| (-EPS..=bounds.size[i] + EPS).contains(&point[i]))
            .then_some(point)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounce {
    pub wall: Wall,
    pub point: Point,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub distance: f32,
    /// Direction from the source toward the first interaction.
    pub departure: Point,
    /// Direction from the capsule back toward the last interaction.
    pub arrival: Point,
    pub bounces: [Option<Bounce>; 2],
}

impl Ray {
    pub fn direct(source: Point, receiver: Point) -> Self {
        let difference = receiver - source;
        let departure = unit(difference);
        Self {
            distance: difference.norm(),
            departure,
            arrival: -departure,
            bounces: [None; 2],
        }
    }
    pub fn reflected(
        bounds: &Bounds,
        source: Point,
        receiver: Point,
        first: Wall,
        last: Option<Wall>,
    ) -> Option<Self> {
        let first_image = first.image(bounds, source);
        let mut bounces = [None; 2];
        let image = if let Some(wall) = last {
            if first == wall {
                return None;
            }
            let image = wall.image(bounds, first_image);
            let point = wall.intercept(bounds, receiver, image)?;
            bounces[1] = Some(Bounce { wall, point });
            image
        } else {
            first_image
        };
        let via = bounces[1].map_or(receiver, |b| b.point);
        let point = first.intercept(bounds, via, first_image)?;
        // When both walls meet at the impact point, two orders produce
        // the same image. Keep one path, including on positive planes.
        if let Some(last) = bounces[1]
            && (last.point - point).norm_squared() < 2e-11
            && first.axis() > last.wall.axis()
        {
            return None;
        }
        bounces[0] = Some(Bounce { wall: first, point });
        Some(Self {
            distance: (receiver - image).norm(),
            departure: unit(point - source),
            arrival: unit(image - receiver),
            bounces,
        })
    }
    /// Transform a vector attached to the radiator into the unfolded
    /// image seen at the receiver, including arbitrary off-axis tilt.
    pub fn image_vector(&self, mut axis: Point) -> Point {
        for bounce in self.bounces.iter().flatten() {
            axis[bounce.wall.axis()] *= -1.;
        }
        axis
    }
    pub fn incidence(&self, mic: Capsule) -> f32 {
        self.arrival.dot(&mic.axis).clamp(-1., 1.)
    }
    pub fn response(&self, mic: Capsule) -> f32 {
        mic.pattern.response(self.incidence(mic))
    }
}

pub fn milliseconds(metres: f32) -> f32 {
    metres * (1000. / SOUND_SPEED)
}
