//! Consume a finite range in project frames on the uniform output clock.
//! Time-track resampling runs after summing the project. The authoritative
//! playhead follows consumed output, independent of the filter's read-ahead.
use super::{Frame, Renderer};
use crate::timewarp::{Resampler, TimeWarp};
use std::sync::atomic::AtomicBool;

pub struct Transport {
    rate: f64,
    origin: i64,
    sent: u64,
    length: u64,
    warp: Option<Resampler>,
}

impl Renderer {
    pub fn time_warp(&self) -> Option<&TimeWarp> {
        self.session.project.playback_warp()
    }

    pub fn transport(&self, end: i64) -> Result<Transport, String> {
        let first = self.frame();
        if end < first {
            return Err("Range ends before playback starts".into());
        }
        let rate = f64::from(self.rate());
        let origin = if let Some(w) = self.time_warp() {
            (w.wall_at(first as f64 / rate) * rate).round() as i64
        } else {
            first
        };
        let warp = self
            .time_warp()
            .map(|w| Resampler::new(w.clone().into(), self.rate(), self.rate(), first..end))
            .transpose()?;
        let length = warp
            .as_ref()
            .map_or_else(|| first.abs_diff(end), Resampler::output_len);
        Ok(Transport {
            rate,
            origin,
            sent: 0,
            length,
            warp,
        })
    }
}

impl Transport {
    /// The audible frame to use for the next packet of external events.
    pub fn wall_frame(&self) -> i64 {
        self.origin + self.sent as i64
    }
    /// The arrangement frame to use for the next update of the playhead.
    pub fn frame(&self) -> i64 {
        self.warp.as_ref().map_or_else(
            || self.wall_frame(),
            |w| (w.source_time() * self.rate).round() as i64,
        )
    }
    pub fn remaining(&self) -> u64 {
        self.length - self.sent
    }
    pub fn read(
        &mut self,
        mix: &mut Renderer,
        out: &mut [Frame],
        cancel: &AtomicBool,
    ) -> Result<usize, String> {
        let n = self.remaining().min(out.len() as u64) as usize;
        if n == 0 {
            return Ok(0);
        }
        if let Some(w) = &mut self.warp {
            let count = w.read(&mut out[..n], |at, buf| mix.read_at(at, buf, cancel))?;
            if n != count {
                return Err("Unexpected end of time track".into());
            }
        } else {
            mix.read_at(self.wall_frame(), &mut out[..n], cancel)?;
        }
        self.sent += n as u64;
        Ok(n)
    }
}

impl Renderer {
    pub(crate) fn read_at(
        &mut self,
        at: i64,
        buf: &mut [Frame],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if at != self.frame() {
            return Err("The project and output clocks lost synchronization".into());
        }
        self.read(buf, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Audio, Session,
        timewarp::{Interpolation, RatePoint},
    };
    #[test]
    fn consumer_follows_warp_across_zero_without_publishing_the_read_ahead() {
        let mut s = Session::new("Rate test", 8000);
        s.append(
            Audio::planar(8000, vec![vec![0.4; 16000]]).unwrap(),
            "Level",
            -1.,
            None,
        );
        s.project.time_warp = Some(
            TimeWarp::new(Interpolation::Linear, &[RatePoint { time: 0., rate: 2. }]).unwrap(),
        );
        let mut r = Renderer::new(s, 8000, -0.5).unwrap();
        let mut stream = r.transport(4000).unwrap();
        let mut out = [[0.; 2]; 127];
        assert_eq!(stream.remaining(), 4000);
        let cancel = false.into();
        assert_eq!(stream.read(&mut r, &mut out, &cancel).unwrap(), 127);
        assert_eq!((stream.frame(), stream.wall_frame()), (-3746, -1873));
        assert!(r.frame() > stream.frame());
        while stream.read(&mut r, &mut out, &cancel).unwrap() > 0 {}
        assert_eq!((stream.frame(), stream.wall_frame()), (4000, 2000));
        assert_eq!(r.frame(), 4000);
    }
}
