//! Bracketed exposures can retain enough independent analyzer readings to
//! fit a clipped channel at its normal rank. Cache each distinct subset
//! lazily across tiles. Registration and interpolation can mark a reading
//! clipped even when its mean falls below the sensor threshold.
use super::{Analyzer, MAX_EXPOSURES, Options};
use crate::polarimetry::{Estimate, Fit};
use std::sync::OnceLock;

type Subset = OnceLock<Option<Box<Fit>>>;

pub struct Calibration {
    instrument: Vec<Analyzer>,
    nominal: [Fit; 3],
    subsets: Vec<[Subset; 3]>,
}

#[derive(Clone, Copy, Debug)]
pub struct ChannelFit<'a> {
    pub estimate: Estimate,
    /// The actual fit, including the noise gain and remaining redundancy.
    pub fit: &'a Fit,
    /// Exposure bitset removed from the fit. If rank is insufficient,
    /// no rows are removed and the estimate retains zero confidence.
    pub omitted: u16,
}

impl Calibration {
    pub fn new(options: &Options) -> Result<Self, String> {
        if !options.valid() {
            return Err("Invalid exposure or analyzer calibration.".into());
        }
        let instrument = options.instrument();
        let [r, g, b] = [0, 1, 2].map(|c| Fit::prepare(&instrument, c, options.full_stokes));
        let nominal = [r?, g?, b?];
        let subsets = if options.recover_clipped && nominal[0].redundancy() > 0 {
            (0..1usize << instrument.len())
                .map(|_| Default::default())
                .collect()
        } else {
            vec![]
        };
        Ok(Self {
            instrument,
            nominal,
            subsets,
        })
    }

    pub fn instrument(&self) -> &[Analyzer] {
        &self.instrument
    }

    pub fn nominal(&self) -> &[Fit; 3] {
        &self.nominal
    }

    pub fn recovery_enabled(&self) -> bool {
        !self.subsets.is_empty()
    }

    fn subset(&self, channel: usize, mask: u16) -> Option<&Fit> {
        if mask.count_ones() as usize > self.nominal[channel].redundancy() {
            return None;
        }
        self.subsets.get(usize::from(mask))?[channel]
            .get_or_init(|| {
                let rows: Vec<_> = self
                    .instrument
                    .iter()
                    .enumerate()
                    .filter_map(|(j, a)| (mask & (1 << j) == 0).then_some(*a))
                    .collect();
                Fit::prepare(&rows, channel, self.nominal[channel].full)
                    .ok()
                    .map(Box::new)
            })
            .as_deref()
    }

    /// Input is black-inclusive, registered linear intensity. Test
    /// saturation on the original contributing samples before gain matching.
    pub fn solve(
        &self,
        channel: usize,
        values: &[f64],
        clipped: u16,
        noise: f64,
    ) -> Result<ChannelFit<'_>, String> {
        if channel >= 3 || values.len() != self.instrument.len() || clipped >> values.len() != 0 {
            return Err("Exposure count, channel or clipping mask is invalid.".into());
        }
        if clipped != 0
            && let Some(fit) = self.subset(channel, clipped)
        {
            let mut retained = [0.; MAX_EXPOSURES];
            let mut count = 0;
            for (j, &value) in values.iter().enumerate() {
                if clipped & (1 << j) == 0 {
                    retained[count] = value;
                    count += 1;
                }
            }
            return Ok(ChannelFit {
                estimate: fit.solve(&retained[..count], f64::MAX, noise)?,
                fit,
                omitted: clipped,
            });
        }
        let fit = &self.nominal[channel];
        let mut estimate = fit.solve(values, f64::MAX, noise)?;
        if clipped != 0 {
            estimate.clipped = true;
            estimate.confidence = 0.;
        }
        Ok(ChannelFit {
            estimate,
            fit,
            omitted: 0,
        })
    }
}
