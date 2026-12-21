//! Independent tips and held beaters on one moving surface.
//!
//! Each contact samples a patch Pᵢ in the SAME modal velocity vector.
//! A unit impulse at j changes the speed measured at i by
//! Gᵢⱼ = Pᵢ M⁻¹ Pⱼᵀ. Keeping the (signed) off-diagonal terms lets two
//! hands push one another without stepping any resonator twice.
use super::*;

const LIMIT: usize = 4;
const DT: f32 = 1. / RATE;
type Row = [f32; LIMIT];

#[derive(Clone, Default)]
pub(super) struct Hand {
    pub tip: Axes<PARTS>,
    pub stick: Stick,
    pub plate: plate::Blow,
    // Mass-normalized lever of this tip about the hi-hat clutch.
    pub arm: Pair,
    pub deflection: f32,
    pub pressed: bool,
    pub elapsed: u32,
    foot: Option<Pair>,
}

impl Hand {
    fn loaded(&self) -> bool {
        self.stick.active() || self.foot.is_some()
    }

    fn contact(&self, bank: &Motion, count: usize, pivot: Pair) -> Pair {
        let [speed, mobility] = bank.contact(count, &self.tip);
        [
            speed + dot(self.arm, pivot),
            mobility + dot(self.arm, self.arm),
        ]
    }

    fn push(&self, bank: &mut Motion, count: usize, pivot: &mut Pair, impulse: f32) {
        bank.impulse(count, &self.tip, impulse);
        pivot[0] += self.arm[0] * impulse;
        pivot[1] += self.arm[1] * impulse;
    }

    fn yield_to_next(&self, bank: &mut Motion, count: usize, pivot: &mut Pair) {
        if self.elapsed == 0 && self.stick.active() {
            let [speed, mass] = self.contact(bank, count, *pivot);
            self.push(bank, count, pivot, self.stick.yield_impulse(speed, mass));
        }
    }
}

#[derive(Clone)]
pub(super) struct Pool {
    // The newest tip also supplies the patch for the display / brush.
    pub points: [Hand; LIMIT],
    pub pivot: Resonator,
    used: usize,
}

impl Default for Pool {
    fn default() -> Self {
        Self {
            points: Default::default(),
            pivot: Resonator::default(),
            used: 1,
        }
    }
}

impl Pool {
    pub fn idle(&self) -> bool {
        self.used == 1 && !self.points[0].loaded()
    }

    pub fn supported(&self) -> bool {
        self.points[..self.used]
            .iter()
            .any(|h| h.foot.is_some() && !h.stick.active())
    }

    pub fn clear(&mut self) {
        self.used = 1;
        self.pivot.x = [0.; 2];
        self.pivot.y = [0.; 2];
        self.points[0] = Hand::default();
    }

    // A new stroke at a pedal lifts *that* foot. Allow one other,
    // spatially distinct, beater to stay buried in the batter.
    fn lift(&mut self, xy: Pair, diameter: f32) {
        let mut keep = None;
        for (i, h) in self.points[..self.used].iter().enumerate() {
            if let Some([x, y]) = h.foot
                && (x - xy[0]).hypot(y - xy[1]) > diameter
                && keep.is_none_or(|j: usize| h.elapsed < self.points[j].elapsed)
            {
                keep = Some(i);
            }
        }
        for (i, h) in self.points[..self.used].iter_mut().enumerate() {
            if Some(i) != keep {
                h.foot = None;
            }
        }
    }

    fn vacant(&mut self, bank: &mut Motion, count: usize) -> usize {
        if self.used < LIMIT {
            self.used += 1;
            return self.used - 1;
        }
        // A fifth hand releases the oldest unheld body. Never erase an
        // unprocessed simultaneous blow, even from an overfull MIDI chord.
        let index = (0..LIMIT)
            .max_by_key(|&i| {
                let h = &self.points[i];
                (h.foot.is_none(), h.elapsed)
            })
            .unwrap_or(0);
        self.points[index].yield_to_next(bank, count, &mut self.pivot.y);
        index
    }

    pub fn enter(&mut self, bank: &mut Motion, count: usize, pedal: Option<(Pair, f32)>) {
        if let Some((xy, d)) = pedal {
            self.lift(xy, d);
        }
        self.prune();
        if self.points[0].loaded() {
            let slot = self.vacant(bank, count);
            self.points.swap(0, slot);
        }
        self.points[0] = Hand {
            foot: pedal.map(|(xy, _)| xy),
            ..Default::default()
        };
    }

    fn prune(&mut self) {
        let mut i = 1;
        while i < self.used {
            if self.points[i].loaded() {
                i += 1;
            } else {
                self.used -= 1;
                self.points.swap(i, self.used);
            }
        }
    }

    /// Return collision impulses alone. Support reactions feed the
    /// membrane, but never trigger a second transient or wire attack.
    pub fn step(&mut self, bank: &mut Motion, count: usize, p: Piece, load: f32) -> Row {
        if !p.buried || p.beater.pressure <= 0. {
            for h in &mut self.points[..self.used] {
                h.foot = None;
                h.deflection = 0.;
            }
        }
        self.prune();
        let mut impulses = [0.; LIMIT];
        if self.used == 1 {
            impulses[0] = single(&mut self.points[0], bank, count, p, load, &mut self.pivot.y);
        } else {
            let hands = &mut self.points[..self.used];
            let mut surface = Mobility::new(bank, count, hands, self.pivot.y);
            impulses = surface.collide(hands);
            let support = surface.support(hands, p.beater, load);
            for (i, hand) in hands.iter().enumerate() {
                let impulse = impulses[i] + support[i];
                if impulse != 0. {
                    hand.push(bank, count, &mut self.pivot.y, impulse);
                }
            }
        }
        impulses
    }
}

fn single(
    h: &mut Hand,
    bank: &mut Motion,
    count: usize,
    p: Piece,
    load: f32,
    pivot: &mut Pair,
) -> f32 {
    if !h.loaded() {
        return 0.;
    }
    let [speed, mass] = h.contact(bank, count, *pivot);
    h.elapsed = h.elapsed.saturating_add(1);
    if h.stick.active() {
        let j = h.stick.advance(speed, mass, DT);
        h.push(bank, count, pivot, j);
        j
    } else {
        let [k, r] = p.beater.support(load, DT);
        let j = -(r * speed + k * h.deflection) * DT / (1. + mass * r * DT);
        h.deflection += DT * (speed + mass * j);
        h.push(bank, count, pivot, j);
        0.
    }
}

#[derive(Default)]
struct Mobility {
    speed: Row,
    cross: [Row; LIMIT],
    resting: [Option<usize>; 2],
}

impl Mobility {
    fn new(bank: &Motion, count: usize, hands: &[Hand], pivot: Pair) -> Self {
        let mut surface = Self::default();
        for (i, h) in hands.iter().enumerate() {
            [surface.speed[i], surface.cross[i][i]] = h.contact(bank, count, pivot);
            for (j, other) in hands[..i].iter().enumerate() {
                let cross = dot(h.arm, other.arm)
                    + (0..count)
                        .map(|k| dot(h.tip.pair(k), other.tip.pair(k)) * bank.inverse_mass[k])
                        .sum::<f32>();
                surface.cross[i][j] = cross;
                surface.cross[j][i] = cross;
            }
            if !h.stick.active() && h.foot.is_some() {
                let slot = usize::from(surface.resting[0].is_some());
                surface.resting[slot] = Some(i);
            }
        }
        surface
    }

    fn collide(&mut self, hands: &mut [Hand]) -> Row {
        let mut moving = [false; LIMIT];
        for (i, h) in hands.iter_mut().enumerate() {
            h.elapsed = h.elapsed.saturating_add(1);
            moving[i] = h.stick.active();
            if moving[i] {
                h.stick.begin_step(DT);
            }
        }
        let mut total = [0.; LIMIT];
        for _ in 0..4 {
            // Do not let the order in the input buffer decide which
            // stick sees the head recoil first.
            let mut impulse = [0.; LIMIT];
            for (i, h) in hands.iter_mut().enumerate() {
                if moving[i] {
                    let j = h.stick.collide(self.speed[i], DT * 0.25);
                    moving[i] = j.is_some();
                    impulse[i] = j.unwrap_or(0.);
                    total[i] += impulse[i];
                }
            }
            for (speed, row) in self.speed.iter_mut().zip(&self.cross).take(hands.len()) {
                *speed += row
                    .iter()
                    .zip(&impulse)
                    .take(hands.len())
                    .map(|(m, j)| m * j)
                    .sum::<f32>();
            }
        }
        total
    }

    // Implicit end-of-step spring/dashpot load on one or both feet.
    // I + dt R G is positive definite, including at coincident patches.
    fn support(&self, hands: &mut [Hand], beater: Beater, load: f32) -> Row {
        let mut j = [0.; LIMIT];
        let Some(a) = self.resting[0] else {
            return j;
        };
        let [k, r] = beater.support(load, DT);
        let rhs = |i: usize| -(r * self.speed[i] + k * hands[i].deflection) * DT;
        let diagonal = |i: usize| 1. + self.cross[i][i] * r * DT;
        if let Some(b) = self.resting[1] {
            let ab = self.cross[a][b] * r * DT;
            let det = diagonal(a) * diagonal(b) - ab * ab;
            j[a] = (diagonal(b) * rhs(a) - ab * rhs(b)) / det;
            j[b] = (diagonal(a) * rhs(b) - ab * rhs(a)) / det;
        } else {
            j[a] = rhs(a) / diagonal(a);
        }
        for i in self.resting.into_iter().flatten() {
            let change: f32 = self
                .resting
                .into_iter()
                .flatten()
                .map(|c| self.cross[i][c] * j[c])
                .sum();
            hands[i].deflection += DT * (self.speed[i] + change);
        }
        j
    }
}

#[cfg(test)]
mod tests;
