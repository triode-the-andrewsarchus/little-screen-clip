//! Randomized Walsh illumination. Within one group orthogonal codes
//! cancel cross terms between neighboring emitters exactly. Reusing a
//! code on a distant site still gives zero cross terms in expectation.
use super::{C, Sampling, Stokes};
use crate::sampling::mix;

#[derive(Clone, Copy)]
pub(super) struct Pattern {
    side: usize,
    nx: usize,
    ny: usize,
    row: usize,
    seed: u64,
}

impl Pattern {
    pub fn new(settings: Sampling, n: usize, vector: bool, group: usize, row: usize) -> Self {
        let bits = settings.cycle.ilog2() - u32::from(vector);
        let nx = 1 << bits.div_ceil(2);
        let ny = 1 << (bits / 2);
        let key = (u64::from(settings.seed) << 32) | group as u64;
        Self {
            side: n,
            nx,
            ny,
            row,
            seed: mix(key.wrapping_add(0x9e3779b97f4a7c15)),
        }
    }

    /// Use centered coordinates, so adding guard bands preserves the
    /// individual probes on the common part of both grids.
    fn site(self, index: usize) -> (u64, usize) {
        let x = (index % self.side).wrapping_sub(self.side / 2);
        let y = (index / self.side).wrapping_sub(self.side / 2);
        let id = ((x as u32 as u64) << 32) | (y as u32 as u64);
        let code = (y % self.ny) * self.nx + x % self.nx;
        (mix(id ^ self.seed), code)
    }

    fn phase(self, random: u64, column: usize) -> C {
        let parity = (column & self.row).count_ones() & 1;
        let sign = if (random as u32 ^ parity) & 1 == 0 {
            1.
        } else {
            -1.
        };
        if random & 2 == 0 {
            C::from(sign)
        } else {
            C::new(0., sign)
        }
    }

    pub fn fill(
        self,
        index: usize,
        state: Stokes,
        s: &mut C,
        p: Option<&mut C>,
    ) -> Result<(), String> {
        super::validate(state)?;
        if let Some(p) = p {
            [*s, *p] = self.pair(index, state);
        } else if state[1..].iter().any(|&v| v != 0.) {
            return Err("Polarized emitters need a Jones pupil.".into());
        } else {
            *s = self.scalar(index, state[0]);
        }
        Ok(())
    }

    fn scalar(self, index: usize, i: f64) -> C {
        let (hash, code) = self.site(index);
        self.phase(hash, code) * i.sqrt()
    }

    pub fn pair(self, index: usize, state: Stokes) -> [C; 2] {
        let (hash, k) = self.site(index);
        crate::field::jones::Matrix::modes(state)
            .apply([self.phase(hash, k * 2), self.phase(hash >> 2, k * 2 + 1)])
    }
}
