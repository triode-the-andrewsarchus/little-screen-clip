//! Source NAV sidecars, per CNavMesh and CNavArea serialization in
//! https://github.com/ValveSoftware/source-sdk-2013/blob/master/src/game/server/nav_file.cpp
//! No graph allocation, map references, or game-specific extension data.
use super::{AtomicBool, Ordering};
use glam::DVec3;

/// Count and approximate area of walkable regions in squared Hammer units.
/// Only accept the base format for a matching compiled map. Every patch
/// contributes its two triangles, including overlapping floors.
pub fn navigation(bytes: &[u8], bsp_size: u64, token: &AtomicBool) -> Option<(usize, f64)> {
    let mut data = Nav(bytes);
    let version = data.header(bsp_size)?;
    let count = data.u32()? as usize;
    if count > 65536 {
        return None;
    }
    let mut total = 0.0;
    for _ in 0..count {
        if token.load(Ordering::Relaxed) {
            return None;
        }
        total += data.patch()?;
        data.links(version)?;
    }
    data.array(60)?; // ladders
    (data.0.is_empty() && total.is_finite()).then_some((count, total))
}

struct Nav<'a>(&'a [u8]);
impl Nav<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (block, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*block)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take()?))
    }
    fn skip(&mut self, len: usize) -> Option<()> {
        self.0 = self.0.get(len..)?;
        Some(())
    }
    fn array(&mut self, stride: usize) -> Option<()> {
        let len = (self.u32()? as usize).checked_mul(stride)?;
        self.skip(len)
    }

    fn header(&mut self, size: u64) -> Option<u32> {
        if self.u32()? != 0xfeed_face {
            return None;
        }
        let version = self.u32()?;
        if !matches!(version, 15 | 16) || self.u32()? != 0 || u64::from(self.u32()?) != size {
            return None;
        }
        self.skip(1)?; // analyzed
        let places = u16::from_le_bytes(self.take()?);
        for _ in 0..places {
            let len = u16::from_le_bytes(self.take()?);
            self.skip(len.into())?;
        }
        self.skip(1)?; // places without names
        Some(version)
    }

    fn patch(&mut self) -> Option<f64> {
        self.skip(8)?; // id and attributes
        let mut xyz = [0.0; 8];
        for v in &mut xyz {
            *v = f64::from(f32::from_le_bytes(self.take()?));
            if !v.is_finite() {
                return None;
            }
        }
        let [x0, y0, z0, x1, y1, z1, ne, sw] = xyz;
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let a = DVec3::new(x0, y0, z0);
        let diagonal = DVec3::new(x1, y1, z1) - a;
        let b = DVec3::new(x1, y0, ne) - a;
        let d = DVec3::new(x0, y1, sw) - a;
        Some((b.cross(diagonal).length() + diagonal.cross(d).length()) * 0.5)
    }

    fn encounters(&mut self) -> Option<()> {
        let [spots] = self.take()?;
        self.skip(17 * usize::from(spots))?;
        for _ in 0..self.u32()? {
            self.skip(10)?; // two areas and two directions
            let [n] = self.take()?;
            self.skip(5 * usize::from(n))?;
        }
        Some(())
    }

    fn links(&mut self, version: u32) -> Option<()> {
        for _ in 0..4 {
            self.array(4)?;
        } // directional adjacency
        self.encounters()?;
        self.skip(2)?; // place
        for _ in 0..2 {
            self.array(4)?;
        } // ladder links
        self.skip(24)?; // two occupancy times and four lighting values
        if version == 16 {
            self.array(5)?; // potentially visible regions
            self.skip(4)?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignores_unrelated_or_truncated_meshes_and_accounts_for_slopes() {
        let mut data = Vec::new();
        for n in [0xfeed_faceu32, 16, 0, 400] {
            data.extend(n.to_le_bytes());
        }
        data.extend([0; 4]);
        data.extend(1u32.to_le_bytes());
        data.extend([0; 8]);
        for n in [0.0f32, 0., 0., 3., 8., 4., 4., 0.] {
            data.extend(n.to_le_bytes());
        }
        data.extend([0; 16 + 1 + 4 + 2 + 8 + 24 + 8 + 4]);
        let cancel = false.into();
        assert_eq!(navigation(&data, 400, &cancel), Some((1, 40.0)));
        assert!(navigation(&data, 399, &cancel).is_none());
        assert!(navigation(&data, 400, &true.into()).is_none());
        for end in 0..data.len() {
            assert!(navigation(&data[..end], 400, &cancel).is_none());
        }
        data[64..68].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(navigation(&data, 400, &cancel).is_none());
    }
}
