//! LAS/LAZ aggregates from the same validated windows as the viewer.
//! No point positions, render meshes or local coordinates are retained.
use super::{Header, Limited, Result, field, visit};
use std::{
    fs::File,
    io::{Seek, SeekFrom},
    sync::atomic::AtomicBool,
};

pub(in super::super) fn describe(
    reader: &mut File,
    cancel: &AtomicBool,
    out: &mut super::super::Inventory,
) -> Result<()> {
    let (mut h, length, n, _) = Header::fixed(reader)?;
    out.points = Some(h.count);
    if h.bounds
        .iter()
        .all(|[lo, hi]| lo.is_finite() && hi.is_finite() && lo <= hi)
    {
        out.dimensions = Some(h.bounds.map(|[lo, hi]| hi - lo))
    }
    if h.returns
        .iter()
        .try_fold(0u64, |acc, n| acc.checked_add(*n))
        == Some(h.count)
    {
        out.first_returns = h.returns.first().copied();
    }
    // Reuse VLR projection handling, without decoding LAZ tables or seeking
    // beyond the data offset. The fixed header remains useful on failure.
    let mut vlrs = Limited {
        source: reader,
        remaining: 2 << 20,
        token: cancel,
    };
    vlrs.seek(SeekFrom::Start(length)).map_err(super::err)?;
    for _ in 0..n {
        if h.record(&mut vlrs, false).is_err() {
            return Ok(());
        }
    }
    out.crs = h.crs;
    Ok(())
}

#[derive(Default)]
pub struct SurveyStats {
    pub count: u64,
    pub timed: Option<[f64; 2]>,
    pub first: u64,
    pub last: u64,
    pub valid_returns: u64,
    pub ground: u64,
    pub high_vegetation: u64,
    pub buildings: u64,
    pub intensity: [u16; 2],
    pub mean_intensity: f64,
}

impl Header {
    pub(super) fn time(&self, bytes: &[u8]) -> Option<f64> {
        let i = match self.format {
            1 | 3..=5 => 20,
            6..=10 => 22,
            _ => return None,
        };
        let t = f64::from_le_bytes(field(bytes, i));
        t.is_finite().then_some(t)
    }
    pub(super) fn class(&self, bytes: &[u8]) -> u8 {
        if self.format < 6 {
            bytes[15] & 31
        } else {
            bytes[16]
        }
    }
}

impl SurveyStats {
    fn add(&mut self, h: &Header, b: &[u8]) {
        self.count += 1;
        let intensity = u16::from_le_bytes(field(b, 12));
        self.intensity[0] = self.intensity[0].min(intensity);
        self.intensity[1] = self.intensity[1].max(intensity);
        self.mean_intensity += f64::from(intensity);
        if let Some(t) = h.time(b) {
            let [lo, hi] = self.timed.unwrap_or([t, t]);
            self.timed = Some([lo.min(t), hi.max(t)]);
        }
        let bits = if h.format < 6 { 3 } else { 4 };
        let mask = (1 << bits) - 1;
        let (nth, total) = (b[14] & mask, (b[14] >> bits) & mask);
        if nth > 0 && nth <= total {
            self.valid_returns += 1;
            self.first += u64::from(nth == 1);
            self.last += u64::from(nth == total);
        }
        match h.class(b) {
            2 => self.ground += 1,
            5 => self.high_vegetation += 1,
            6 => self.buildings += 1,
            _ => {}
        }
    }
}

/// Inspect a bounded sample, including intensity and raw GPS time ranges.
///
/// # Errors
/// Rejects malformed, truncated or cancelled survey reads.
pub fn survey_stats(file: &mut File, cancel: &AtomicBool) -> Result<SurveyStats> {
    let mut s = SurveyStats {
        intensity: [u16::MAX, 0],
        ..Default::default()
    };
    visit(file, true, cancel, |h, b| {
        s.add(h, b);
        Ok(())
    })?;
    s.mean_intensity /= s.count as f64;
    Ok(s)
}
