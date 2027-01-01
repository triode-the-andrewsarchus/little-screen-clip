use glam::Vec3;

pub(super) struct Plan {
    pub raw: [usize; 3],
    pub size: [usize; 3],
    pub original_frames: usize,
    pub frames: usize,
}

/// Use voxel centers for subsampling. The full resolution case maps exactly.
pub(super) fn sample(i: usize, n: usize, raw: usize) -> usize {
    (2 * i + 1) * raw / (2 * n)
}

impl Plan {
    pub fn new(raw: [usize; 3], frames: usize, strip: bool, budget: usize) -> Result<Self, String> {
        if !raw.into_iter().all(|n| (1..=65536).contains(&n)) || !(1..=65536).contains(&frames) {
            return Err("Invalid or oversized volume axes".into());
        }
        let count = if strip { 1 } else { frames.min(128) };
        let mut size = raw.map(|n| n.min(if strip { 192 } else { 1024 }));
        // Preserve thin slabs. Reduce the longest dimension first.
        while size.iter().product::<usize>() * count > budget {
            let n = size.iter_mut().max().ok_or("Empty volume")?;
            if *n <= 1 {
                return Err("Volume preview budget exhausted".into());
            }
            *n = n.div_ceil(2);
        }
        Ok(Self {
            raw,
            size,
            frames: count,
            original_frames: frames,
        })
    }

    pub fn len(&self) -> usize {
        self.size.iter().product::<usize>() * self.frames
    }

    pub fn source(&self, axis: usize, index: usize) -> usize {
        sample(index, self.size[axis], self.raw[axis])
    }
    pub fn frame(&self, index: usize) -> usize {
        if self.frames == 1 {
            0
        } else {
            sample(index, self.frames, self.original_frames)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Space {
    pub axes: [Vec3; 3],
    pub origin: Vec3,
    pub mm: bool,
    pub anatomical: bool,
}

pub struct Grid {
    pub size: [usize; 3],
    pub original: [usize; 3],
    pub spacing: [f32; 3],
    pub mm: bool,
    pub anatomical: bool,
    pub oblique: bool,
    offset: isize,
    stride: [isize; 3],
    origin: Vec3,
    delta: [Vec3; 3],
    reverse: [bool; 3],
}

impl Space {
    pub fn simple(spacing: [f32; 3], mm: bool) -> Self {
        let [x, y, z] = spacing;
        Self {
            axes: [Vec3::X * x, Vec3::Y * y, Vec3::Z * z],
            origin: Vec3::ZERO,
            mm,
            anatomical: false,
        }
    }

    pub fn valid(&self) -> bool {
        self.origin.is_finite()
            && self
                .axes
                .iter()
                .all(|axis| (1.0e-7..=1.0e7).contains(&axis.length()))
    }

    // Match the closest one-to-one axis assignment, also for oblique data
    // whose two strongest directions both project onto the same world axis.
    pub(super) fn order(&self) -> [usize; 3] {
        if !self.anatomical {
            return [0, 1, 2];
        }
        let basis = self.axes.map(Vec3::normalize);
        let permutations = [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ];
        let score = |p: [usize; 3]| basis[p[0]].x.abs() + basis[p[1]].y.abs() + basis[p[2]].z.abs();
        permutations
            .into_iter()
            .max_by(|a, b| score(*a).total_cmp(&score(*b)))
            .unwrap_or([0, 1, 2])
    }

    pub fn orient(self, plan: &Plan) -> Grid {
        let order = self.order();
        let original = order.map(|i| plan.raw[i]);
        let size = order.map(|i| plan.size[i]);
        let mut delta = order.map(|i| self.axes[i]);
        let spacing = delta.map(Vec3::length);
        let [w, h, _] = plan.size;
        let mut stride = order.map(|i| [1, w, w * h][i] as isize);
        let mut offset = 0;
        let mut origin = self.origin;
        let mut reverse = [false; 3];
        let mut oblique = false;
        for i in 0..3 {
            if delta[i][i] < 0. {
                offset += stride[i] * (size[i] - 1) as isize;
                stride[i] *= -1;
                origin += delta[i] * (original[i] - 1) as f32;
                delta[i] *= -1.;
                reverse[i] = true;
            }
            // Surface even small off-axis components, allowing for rounding in header cosines.
            oblique |= delta[i].cross(Vec3::AXES[i]).length() > 0.001 * spacing[i];
        }
        Grid {
            size,
            original,
            spacing,
            mm: self.mm,
            anatomical: self.anatomical,
            oblique,
            offset,
            stride,
            origin,
            delta,
            reverse,
        }
    }
}

impl Grid {
    /// Equal dimensions alone are insufficient. Test world orientation,
    /// location and the actual source voxels selected during subsampling.
    pub(super) fn aligned(&self, other: &Self) -> bool {
        self.anatomical
            && other.anatomical
            && self.mm == other.mm
            && self.original == other.original
            && self.size == other.size
            && self.origin.abs_diff_eq(other.origin, 0.0001)
            && (0..3).all(|i| {
                let epsilon = 0.0001 * self.spacing[i] / self.original[i] as f32;
                self.delta[i].abs_diff_eq(other.delta[i], epsilon)
                    && (self.reverse[i] == other.reverse[i] || self.size[i] == self.original[i])
            })
    }

    pub fn extent(&self) -> [f32; 3] {
        std::array::from_fn(|i| self.original[i] as f32 * self.spacing[i])
    }
    pub fn original_point(&self, point: [usize; 3]) -> [usize; 3] {
        std::array::from_fn(|i| {
            let n = self.size[i];
            let full = self.original[i];
            let at = point[i].min(n - 1);
            if self.reverse[i] {
                full - 1 - sample(n - 1 - at, n, full)
            } else {
                sample(at, n, full)
            }
        })
    }
    pub fn position(&self, point: [usize; 3]) -> [f32; 3] {
        let [i, j, k] = self.original_point(point).map(|n| n as f32);
        (self.origin + self.delta[0] * i + self.delta[1] * j + self.delta[2] * k).to_array()
    }

    pub(super) fn index(&self, p: [usize; 3], frame: usize) -> Option<usize> {
        let mut index = self.offset;
        for (i, n) in p.into_iter().enumerate() {
            if n >= self.size[i] {
                return None;
            }
            index += self.stride[i] * n as isize;
        }
        frame
            .checked_mul(self.size.iter().product())?
            .checked_add_signed(index)
    }
}
