//! An offline performance that follows the same receive path as hardware.
use super::{Packet, State};

impl State {
    pub(super) fn example(&mut self) {
        self.reset();
        self.example = true;
        self.known.clear();
        let names = ["Expressive keys", "Percussion", "Arpeggiator"];
        for (index, name) in names.into_iter().enumerate() {
            let id = format!("example {index}");
            self.known.insert(id.clone(), name.into());
        }
        for tick in 0..=384 {
            for index in 0..names.len() {
                self.play(tick, index);
            }
        }
        self.scope.stop();
    }
    fn play(&mut self, tick: usize, index: usize) {
        let t = tick as f64 / 48.;
        let id = format!("example {index}");
        let mut send = |bytes: &[u8]| {
            self.ingest(Packet {
                device: id.as_str().into(),
                timestamp: (t * 1e6) as u64,
                elapsed: t,
                size: bytes.len(),
                bytes: bytes.into(),
            })
        };
        let notes = match index {
            0 => [60, 64, 67, 72, 71, 69, 67, 62],
            1 => [36, 42, 40, 42, 36, 36, 40, 46],
            _ => [48, 55, 64, 67, 55, 52, 50, 55],
        };
        let period = [24, 12, 6][index];
        let note = notes[tick / period % notes.len()];
        let wave = |freq: f64| (64. + 57. * (t * freq).sin()) as u8;
        if tick % period == period - 2 {
            send(&[0x80, note, 50]);
        }
        if tick.is_multiple_of(period) {
            send(&[0x90, note, 60 + wave(4.3) / 2]);
        }
        match index {
            0 => {
                send(&[
                    0xe0,
                    0,
                    (64. + (t * 6.).sin() * (t * 2.4).cos() * 55.) as u8,
                ]);
                send(&[0xd0, wave(3.)]);
                send(&[0xb0, 74, wave(1.9)]);
            }
            1 => {
                send(&[0xb0, 10, wave(2.5)]);
                send(&[0xb0, 1, wave(8.)]);
            }
            _ => {
                if tick == 0 {
                    send(&[0xfa]);
                }
                send(&[0xf8]);
                send(&[0xb0, 11, wave(2.)]);
            }
        }
    }
}
