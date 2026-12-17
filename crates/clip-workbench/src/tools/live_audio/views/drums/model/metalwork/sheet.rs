use super::{Bore, Cut, Cutter, Face, Impression, Lathe, Outline, PI, Pt, unit};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    Array(usize, u16),
    Hand(usize),
}

pub struct Punch {
    pub origin: Origin,
    pub cut: Cut,
    pub bore: Bore,
}

const SIDE: usize = 32;
const MAX_CUTS: usize = 4608;

struct Tiles(Vec<Vec<u16>>);

impl Tiles {
    fn new() -> Self {
        Self(vec![Vec::new(); SIDE * SIDE])
    }
    fn coord(x: f32) -> usize {
        (((x + 1.) * 0.5 * SIDE as f32) as usize).min(SIDE - 1)
    }
    fn region(c: Pt, r: f32) -> impl Iterator<Item = usize> {
        let xs = Self::coord(c.x - r)..=Self::coord(c.x + r);
        (Self::coord(c.y - r)..=Self::coord(c.y + r))
            .flat_map(move |y| xs.clone().map(move |x| y * SIDE + x))
    }
    fn insert(&mut self, c: Pt, r: f32, k: usize) {
        for i in Self::region(c, r) {
            self.0[i].push(k as u16);
        }
    }
    fn get(&self, p: Pt) -> &[u16] {
        &self.0[Self::coord(p.y) * SIDE + Self::coord(p.x)]
    }
}

/// A single piece of metal. The hub is a real opening. Total cut area is
/// bounded, including on a many-sided blank. Painted hits on a void are
/// inactive and return if the aperture is subsequently moved.
pub struct Sheet {
    pub outline: Outline,
    pub lathe: Lathe,
    pub radius_mm: f32,
    pub hub: f32,
    pub cuts: Vec<Punch>,
    pub rejected: usize,
    pub marks: Vec<Impression>,
    pub removed: f32,
    /// Zero denotes continuous symmetry. One denotes a general surface.
    pub symmetry: usize,
    holes: Tiles,
    dents: Tiles,
}

pub(super) fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Sheet {
    pub(super) fn new(face: &Face, radius_mm: f32) -> Self {
        let outline = face.outline;
        let mut sheet = Self {
            outline,
            lathe: face.lathe,
            radius_mm,
            hub: 6. / radius_mm,
            cuts: Vec::new(),
            marks: Vec::new(),
            rejected: 0,
            removed: 0.,
            symmetry: usize::from(outline.sides),
            holes: Tiles::new(),
            dents: Tiles::new(),
        };
        if outline.lift_mm > 0. {
            sheet.symmetry = gcd(sheet.symmetry, usize::from(outline.waves));
        }
        for (i, &cut) in face.hand.iter().enumerate() {
            sheet.insert(cut, Origin::Hand(i));
        }
        for (i, pattern) in face.patterns.iter().enumerate() {
            sheet.symmetry = gcd(sheet.symmetry, pattern.symmetry());
            for (j, cut) in pattern.instances() {
                sheet.insert(cut, Origin::Array(i, j));
            }
        }
        for mark in face
            .hammer
            .marks(radius_mm)
            .chain(face.painted.iter().copied())
        {
            let p = Pt::from(mark.center);
            if sheet.metal(p) {
                sheet
                    .dents
                    .insert(p, mark.diameter_mm / radius_mm, sheet.marks.len());
                sheet.marks.push(mark);
            }
        }
        if !face.hand.is_empty() || sheet.rejected > 0 || !sheet.marks.is_empty() {
            sheet.symmetry = 1;
        }
        sheet
    }

    fn insert(&mut self, cut: Cut, origin: Origin) {
        let bore = cut.bore();
        if self.clearance(&bore, None).is_err() {
            self.rejected += 1;
            return;
        }
        self.removed += bore.area();
        self.holes
            .insert(bore.center, bore.extent(), self.cuts.len());
        self.cuts.push(Punch { origin, cut, bore });
    }

    pub fn clearance(&self, bore: &Bore, skip: Option<usize>) -> Result<(), &'static str> {
        let web = 0.65 / self.radius_mm;
        if !self.outline.fits(bore, web * 2.) {
            return Err("Leave 1.3 mm at the outer edge");
        }
        let hub = Cut {
            center: [0.; 2],
            tool: Cutter::round(self.hub),
        }
        .bore();
        if !bore.clear(&hub, web * 2.) {
            return Err("Leave 1.3 mm around the mounting hole");
        }
        let saved = skip.map_or(0., |i| self.cuts[i].bore.area());
        if self.removed + bore.area() - saved > 0.52 * self.outline.area()
            || (self.cuts.len() >= MAX_CUTS && skip.is_none())
        {
            return Err("Reduce the cut area or hole count");
        }
        for tile in Tiles::region(bore.center, bore.extent() + web) {
            for &k in &self.holes.0[tile] {
                let i = usize::from(k);
                if Some(i) != skip && !bore.clear(&self.cuts[i].bore, web) {
                    return Err("Leave 0.65 mm between openings");
                }
            }
        }
        Ok(())
    }

    pub fn open(&self) -> f32 {
        self.removed / (self.outline.area() - PI * self.hub * self.hub)
    }

    pub fn cut_at(&self, p: Pt) -> Option<usize> {
        self.holes
            .get(p)
            .iter()
            .map(|&k| usize::from(k))
            .find(|&i| self.cuts[i].bore.contains(p))
    }

    /// Append intersections in segment coordinates. Test only the
    /// nearby tiles even on a practice plate with thousands of bores.
    /// The caller merges overlapping intervals, including tile repeats.
    pub fn clip(&self, p: Pt, d: Pt, gaps: &mut Vec<(f32, f32)>) {
        self.outline.clip(p, d, gaps);
        for tile in Tiles::region(p + 0.5 * d, 0.5 * d.norm()) {
            gaps.extend(
                self.holes.0[tile]
                    .iter()
                    .filter_map(|&i| self.cuts[usize::from(i)].bore.interval(p, d)),
            );
        }
    }

    pub fn metal(&self, p: Pt) -> bool {
        let r2 = p.norm_squared();
        r2 + 3. * f32::EPSILON * r2 >= self.hub * self.hub
            && r2 <= self.outline.radius(p.y.atan2(p.x)).powi(2) + 3. * f32::EPSILON
            && self.cut_at(p).is_none()
    }

    pub fn nearest(&self, r: f32, angle: f32) -> (f32, f32) {
        let r = r.clamp(self.hub, self.outline.radius(angle));
        let pt = r * unit(angle);
        if let Some(i) = self.cut_at(pt) {
            let q = self.cuts[i].bore.lip(pt);
            (q.norm(), q.y.atan2(q.x))
        } else {
            (r, angle)
        }
    }

    pub fn impressions(&self, p: Pt) -> impl Iterator<Item = &Impression> {
        self.dents
            .get(p)
            .iter()
            .map(|&k| &self.marks[usize::from(k)])
    }

    pub fn relief_mm(&self, p: Pt) -> f32 {
        let mut z = self.outline.lift(p.norm(), p.y.atan2(p.x));
        for m in self.impressions(p) {
            let d = (p - Pt::from(m.center)) * (2. * self.radius_mm / m.diameter_mm);
            z -= m.depth_mm * (1. - d.norm_squared()).max(0.).powi(3);
        }
        z
    }
}
