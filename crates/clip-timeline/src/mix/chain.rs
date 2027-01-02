//! Instruments receive the same clock and sum into the track. Inserts run
//! in series, each with a latency-matched dry path for parallel processing.
use super::{BLOCK, Frame, Id, Processor, routing::Delay};
use std::{collections::HashMap, sync::atomic::AtomicBool};

struct Stage<T> {
    id: Id,
    processor: T,
    wet: f32,
    delay: Delay,
}

pub struct Chain<T> {
    instruments: Vec<Stage<T>>,
    inserts: Vec<Stage<T>>,
    input_delay: Delay,
    parallel: usize,
    latency: usize,
}

impl<T: Processor> Chain<T> {
    pub fn new(slots: Vec<(Id, f32, T)>, remaining: &mut usize) -> Result<Self, String> {
        let parallel = slots
            .iter()
            .filter(|(_, _, p)| p.instrument())
            .map(|(_, _, p)| p.latency())
            .max()
            .unwrap_or(0);
        let input_delay = Delay::allocate(parallel, remaining)?;
        let mut latency = parallel;
        let mut instruments = vec![];
        let mut inserts = vec![];
        for (id, wet, processor) in slots {
            if !(0f32..=1.).contains(&wet) {
                return Err("Invalid plug-in mix".into());
            }
            let delay = processor.latency();
            let (bank, frames) = if processor.instrument() {
                if !inserts.is_empty() {
                    return Err("Instruments must precede inserts".into());
                }
                (&mut instruments, parallel - delay)
            } else {
                latency = latency
                    .checked_add(delay)
                    .filter(|&n| n <= 4_000_000)
                    .ok_or("Excessive chain delay")?;
                (&mut inserts, if wet < 1. { delay } else { 0 })
            };
            bank.push(Stage {
                id,
                processor,
                wet,
                delay: Delay::allocate(frames, remaining)?,
            });
        }
        Ok(Self {
            instruments,
            inserts,
            input_delay,
            parallel,
            latency,
        })
    }
    /// Keep the worker for a given slot alive when rebuilding a render graph.
    pub fn recover(old: Option<Box<dyn Processor>>) -> HashMap<Id, T> {
        let Some(old) = old else {
            return HashMap::new();
        };
        let Ok(rack) = (old as Box<dyn std::any::Any + Send>).downcast::<Self>() else {
            return HashMap::new();
        };
        rack.instruments
            .into_iter()
            .chain(rack.inserts)
            .map(|s| (s.id, s.processor))
            .collect()
    }
}
impl<T: Processor> Processor for Chain<T> {
    fn latency(&self) -> usize {
        self.latency
    }
    fn instrument(&self) -> bool {
        !self.instruments.is_empty()
    }
    fn input(&mut self, message: &[u8]) -> Result<(), String> {
        for stage in self.instruments.iter_mut().chain(&mut self.inserts) {
            stage.processor.input(message)?;
        }
        Ok(())
    }
    fn finish(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        for s in self.instruments.iter_mut().chain(&mut self.inserts) {
            s.processor.finish(cancel)?;
        }
        Ok(())
    }
    fn process(
        &mut self,
        start: i64,
        frames: &mut [Frame],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let mut scratch = [[0.; 2]; BLOCK];
        let scratch = scratch
            .get_mut(..frames.len())
            .ok_or("Chain block too large")?;
        if self.parallel > 0 {
            for dst in frames.iter_mut() {
                *dst = self.input_delay.next(*dst);
            }
        }
        for stage in &mut self.instruments {
            scratch.fill([0.; 2]);
            stage.processor.process(start, scratch, cancel)?;
            for (src, dst) in scratch.iter().zip(&mut *frames) {
                let sample = stage.delay.next(*src);
                for ch in 0..2 {
                    dst[ch] += stage.wet * sample[ch];
                }
            }
        }
        let mut pos = start - self.parallel as i64;
        for stage in &mut self.inserts {
            if stage.wet < 1. {
                scratch.copy_from_slice(frames);
            }
            stage.processor.process(pos, frames, cancel)?;
            if stage.wet < 1. {
                for (src, dst) in scratch.iter().zip(&mut *frames) {
                    let dry = stage.delay.next(*src);
                    for ch in 0..2 {
                        dst[ch] = dry[ch] + (dst[ch] - dry[ch]) * stage.wet;
                    }
                }
            }
            pos -= stage.processor.latency() as i64;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Unit {
        synth: bool,
        delay: Option<Frame>,
        start: i64,
    }
    impl Processor for Unit {
        fn instrument(&self) -> bool {
            self.synth
        }
        fn latency(&self) -> usize {
            self.delay.is_some().into()
        }
        fn process(
            &mut self,
            start: i64,
            frames: &mut [Frame],
            _: &AtomicBool,
        ) -> Result<(), String> {
            self.start = start;
            for (i, x) in frames.iter_mut().enumerate() {
                if self.synth {
                    *x = [f32::from(start + i as i64 == 20); 2];
                } else {
                    *x = x.map(|f| 2. * f);
                }
                if let Some(q) = &mut self.delay {
                    std::mem::swap(x, q);
                }
            }
            Ok(())
        }
    }
    #[test]
    fn blend_aligned_instruments_with_delayed_insert_across_blocks() {
        let unit = |synth, delayed: bool| Unit {
            synth,
            delay: delayed.then_some([0.; 2]),
            start: 0,
        };
        let slots = vec![
            (1, 1., unit(true, false)),
            (2, 0.5, unit(true, true)),
            (3, 0.25, unit(false, true)),
        ];
        let mut chain = Chain::new(slots, &mut 3).unwrap();
        assert_eq!(chain.latency(), 2);
        let mut buf = [[0.; 2]; 5];
        buf[0] = [0.5; 2];
        for (i, part) in buf.chunks_mut(2).enumerate() {
            chain
                .process(20 + 2 * i as i64, part, &AtomicBool::new(false))
                .unwrap();
        }
        assert_eq!(buf, [[0.; 2], [0.; 2], [2.5; 2], [0.; 2], [0.; 2]]);
        let running = Chain::<Unit>::recover(Some(Box::new(chain)));
        assert_eq!(running[&1].start, 24);
        assert_eq!(running[&3].start, 23);
    }
}
