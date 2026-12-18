//! Retain a small reciprocal graph of first-order mechanical returns.
//! Neither side of this graph knows about the microphone array.
use super::*;
use acoustics::Quality;

fn enabled(t: &acoustics::Treatment) -> bool {
    t.reflected_coupling && t.quality != Quality::Direct
}

pub(in super::super) fn boundary_change(a: &Room, b: &Room) -> bool {
    let settings = |s: &Room| enabled(&s.treatment).then(|| (s.size(), s.treatment.surfaces()));
    settings(a) != settings(b)
}

// A separate quota for low overheads and nearby walls keeps them from
// disappearing behind a hard floor. Take the union of both endpoints'
// best paths, never an independent choice in each direction.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Image {
    ends: [usize; 2],
    ray: Ray,
    pressure: acoustics::Bands,
    floor: bool,
    score: f32,
}

impl Image {
    fn new(k: &Kit, g: &Geometry, ends: [usize; 2], wall: Wall) -> Option<Self> {
        let [a, b] = ends;
        let ray = Ray::reflected(
            &g.bounds,
            g.instruments[a].center,
            g.instruments[b].center,
            wall,
            None,
        )?;
        let pressure = k.space.treatment.pressure(ray);
        // Reciprocity of a small, thin plate favours a return normal to
        // the plate for both transmission and reception.
        let strength = pressure.iter().map(|v| v * v).sum::<f32>().sqrt();
        let polar = |id, angle| directivity(g, id, angle).abs();
        let score =
            strength * spreading(ray.distance) * polar(a, ray.departure) * polar(b, ray.arrival);
        (score > 0.).then_some(Self {
            ends,
            ray,
            pressure,
            floor: wall == Wall::Floor,
            score,
        })
    }

    fn direction(&self, side: usize) -> Ray {
        let mut ray = self.ray;
        if side == 1 {
            // The bounce point and path length are exactly the same.
            std::mem::swap(&mut ray.arrival, &mut ray.departure);
        }
        ray
    }
}

fn selected(k: &Kit, g: &Geometry) -> Vec<Image> {
    if !enabled(&k.space.treatment) {
        return Vec::new();
    }
    let quota = match k.space.treatment.quality {
        Quality::Direct => [0, 0],
        Quality::Live => [1, 0],
        Quality::Studio => [1, 1],
        Quality::Detailed => [2, 4],
    };
    let mut choices = Vec::new();
    for a in (0..N).filter(|&i| k.has(i)) {
        for b in (a + 1..N).filter(|&i| k.has(i) && percussion(i) == percussion(a)) {
            for wall in Wall::ALL {
                if (wall == Wall::Floor || quota[1] != 0)
                    && let Some(edge) = Image::new(k, g, [a, b], wall)
                {
                    choices.push(edge);
                }
            }
        }
    }
    choices.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut left: [[usize; 2]; N] = [quota; N];
    choices.retain(|p| {
        let slot = usize::from(!p.floor);
        let keep = p.ends.iter().any(|&i| left[i][slot] != 0);
        for i in p.ends {
            left[i][slot] = left[i][slot].saturating_sub(1);
        }
        keep
    });
    choices
}

pub(super) struct Return {
    image: Image,
    pub links: [Link; 2],
}

impl Return {
    pub fn edges(&self) -> impl Iterator<Item = (usize, usize, &Link)> {
        let [a, b] = self.image.ends;
        [(b, a, &self.links[0]), (a, b, &self.links[1])].into_iter()
    }
}

impl Network {
    pub(super) fn reflections(&mut self, k: &Kit, g: &Geometry, moved: u32, tuned: u32) {
        // Reuse the costly signed overlaps whenever the endpoints and
        // material at the actual bounce are unchanged.
        let old = &self.returns;
        self.returns = selected(k, g)
            .into_iter()
            .map(|image| {
                let prior = old.iter().find(|p| p.image == image);
                let links = std::array::from_fn(|side| {
                    let from = image.ends[side];
                    let to = image.ends[1 - side];
                    if let Some(previous) = prior
                        && ((moved | tuned) & (1 << to) | moved & (1 << from)) == 0
                    {
                        return previous.links[side];
                    }
                    let receiver = self.receivers[to].as_ref().unwrap();
                    Link::new(
                        g,
                        [from, to],
                        receiver,
                        k.pieces[from].two_heads(from),
                        image.direction(side),
                        image.pressure,
                    )
                });
                Return { image, links }
            })
            .collect();
    }
}

#[cfg(test)]
mod tests;
