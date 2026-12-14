//! An offline performance that follows the same receive path as hardware.
use super::{Packet, State};

impl State {
    pub(super) fn example(&mut self) {
        self.reset();
        self.example = true;
        self.modes.example();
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
        self.scope.pause();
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
        if index == 0 {
            expressive_chord(tick, t, &mut send);
            return;
        }
        let notes = match index {
            1 => [36, 42, 40, 42, 36, 36, 40, 46],
            _ => [48, 55, 64, 67, 55, 52, 50, 55],
        };
        let period = if index == 1 { 12 } else { 6 };
        let note = notes[tick / period % notes.len()];
        let wave = |freq: f64| (64. + 57. * (t * freq).sin()) as u8;
        if tick % period == period - 2 {
            send(&[0x80, note, 50]);
        }
        if tick.is_multiple_of(period) {
            send(&[0x90, note, 60 + wave(4.3) / 2]);
        }
        match index {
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

/// A lower MPE zone with three independently moving chord tones.
fn expressive_chord(tick: usize, t: f64, send: &mut impl FnMut(&[u8])) {
    if tick == 0 {
        for message in [[0xb0, 101, 0], [0xb0, 100, 6], [0xb0, 6, 3]] {
            send(&message);
        }
    }
    let progression = [
        [60, 64, 67],
        [62, 65, 69],
        [59, 62, 67],
        [57, 60, 64],
        [55, 59, 62],
        [60, 64, 67],
        [57, 62, 65],
        [59, 62, 67],
    ];
    for (i, &note) in progression[(tick / 48) % progression.len()]
        .iter()
        .enumerate()
    {
        let ch = 1 + i as u8;
        let phase = i as f64 * 2.1;
        if tick % 48 == 45 {
            send(&[0x80 | ch, note, 56]);
        }
        if tick.is_multiple_of(48) {
            send(&[0x90 | ch, note, (90. + 33. * (t * 1.7 + phase).sin()) as u8]);
        }
        let wave = |f: f64| (64. + 55. * (t * f + phase).sin()) as u8;
        send(&[
            0xe0 | ch,
            0,
            (64. + (t * 6. + phase).sin() * (t * 2.4 + phase).cos() * 55.) as u8,
        ]);
        send(&[0xd0 | ch, wave(3.)]);
        send(&[0xb0 | ch, 74, wave(1.9)]);
    }
}
