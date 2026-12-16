//! MIDI 1.0 state scoped to a single input port. Only join CC pairs and
//! parameter messages within the same source and channel.
use super::mode::Mode;
use std::collections::VecDeque;

pub const TYPES: [&str; 8] = [
    "Notes",
    "Controls",
    "Expression",
    "Program",
    "Transport",
    "Clock",
    "SysEx",
    "System",
];
pub const NOTES: usize = 0;
const CONTROL: usize = 1;
const EXPRESSION: usize = 2;
const PROGRAM: usize = 3;
const TRANSPORT: usize = 4;
pub const CLOCK: usize = 5;
pub const SYSEX: usize = 6;
const SYSTEM: usize = 7;
pub(super) use crate::tools::keyboard::note;
fn pair(msb: u8, lsb: u8) -> u16 {
    (u16::from(msb) << 7) | u16::from(lsb)
}
pub fn controller(i: u8) -> &'static str {
    match i {
        0 => "Bank",
        1 => "Modulation",
        2 => "Breath",
        4 => "Foot",
        5 => "Portamento time",
        6 => "Data entry",
        7 => "Volume",
        8 => "Balance",
        10 => "Pan",
        11 => "Expression",
        12 | 13 => "Effect",
        16..=19 | 80..=83 => "General purpose",
        32..=63 => "LSB",
        64 => "Sustain",
        65 => "Portamento",
        66 => "Sostenuto",
        67 => "Soft pedal",
        68 => "Legato",
        69 => "Hold 2",
        70 => "Variation",
        71 => "Resonance",
        72 => "Release",
        73 => "Attack",
        74 => "Brightness / slide",
        75 => "Decay",
        76 => "Vibrato rate",
        77 => "Vibrato depth",
        78 => "Vibrato delay",
        84 => "Portamento source",
        88 => "Velocity LSB",
        91 => "Reverb",
        92 => "Tremolo",
        93 => "Chorus",
        94 => "Celeste",
        95 => "Phaser",
        96 => "Increment",
        97 => "Decrement",
        98 => "NRPN LSB",
        99 => "NRPN MSB",
        100 => "RPN LSB",
        101 => "RPN MSB",
        120 => "All sound off",
        121 => "Reset controllers",
        122 => "Local control",
        123 => "All notes off",
        124 => "Omni off",
        125 => "Omni on",
        126 => "Mono",
        127 => "Poly",
        _ => "Controller",
    }
}
#[derive(Default, Clone, Copy)]
struct Parameter {
    nrpn: bool,
    selector: [Option<u8>; 2],
    data: [Option<u8>; 2],
}
impl Parameter {
    fn id(&self) -> Option<u16> {
        let n = pair(self.selector[0]?, self.selector[1]?);
        (n != 16383).then_some(n)
    }
    fn select(&mut self, i: u8, v: u8) {
        let nrpn = i <= 99;
        if nrpn != self.nrpn {
            *self = Self {
                nrpn,
                ..Self::default()
            };
        }
        self.selector[usize::from(i.is_multiple_of(2))] = Some(v);
        self.data = [None; 2];
    }
    fn step(&mut self, number: u16, delta: i32) -> String {
        if let Some(msb) = self.data[0] {
            // Respect the observed precision. Bend range uses cents, not binary fractions.
            let radix = if self.data[1].is_none() {
                1
            } else if !self.nrpn && number == 0 {
                100
            } else {
                128
            };
            let raw = i32::from(msb) * radix + i32::from(self.data[1].unwrap_or_default());
            let next = (raw + delta).clamp(0, 128 * radix - 1);
            self.data = [
                Some((next / radix) as u8),
                (radix > 1).then_some((next % radix) as u8),
            ];
            format!(
                "{delta:+} → {}",
                pair((next / radix) as u8, (next % radix) as u8)
            )
        } else {
            format!("{delta:+}")
        }
    }
    fn change(&mut self, i: u8, v: u8) -> Option<String> {
        let number = self.id()?;
        let name = if self.nrpn { "NRPN" } else { "RPN" };
        let desc = if self.nrpn {
            ""
        } else {
            match number {
                0 => "Pitch bend range",
                1 => "Fine tune",
                2 => "Coarse tune",
                3 => "Tuning program",
                4 => "Tuning bank",
                5 => "Modulation depth",
                6 => "MPE zone",
                _ => "",
            }
        };
        let value = match i {
            6 | 38 => {
                if i == 6 {
                    self.data = [Some(v), None];
                } else {
                    self.data[1] = Some(v);
                }
                match self.data {
                    [Some(msb), Some(lsb)] => format!("{}  ({msb}, {lsb})", pair(msb, lsb)),
                    [Some(msb), None] => format!("MSB {msb}"),
                    _ => format!("LSB {v}"),
                }
            }
            96 | 97 => self.step(number, if i == 96 { 1 } else { -1 }),
            _ => return None,
        };
        Some(format!("{name} {number} {desc}  ·  {value}"))
    }
}
pub struct Channel {
    pub keys: [u8; 128],
    pub held: [bool; 128],
    pub poly: [Option<u8>; 128],
    pub controllers: [Option<u8>; 128],
    pub pressure: Option<u8>,
    pub bend: i16,
    pub bend_range: Option<f32>,
    pub program: Option<u8>,
    zone_sustain: bool,
    param: Parameter,
}
impl Default for Channel {
    fn default() -> Self {
        Self {
            keys: [0; 128],
            held: [false; 128],
            poly: [None; 128],
            controllers: [None; 128],
            pressure: None,
            bend: 0,
            bend_range: None,
            program: None,
            zone_sustain: false,
            param: Default::default(),
        }
    }
}
impl Channel {
    fn sustaining(&self) -> bool {
        self.zone_sustain || self.controllers[64].unwrap_or_default() >= 64
    }
    fn semitones(&self, default_range: f32) -> f32 {
        self.bend as f32 * self.bend_range.unwrap_or(default_range) / 8192.
    }
    fn release(&mut self, key: usize) {
        self.held[key] = false;
        if !self.sustaining() {
            self.keys[key] = 0;
            self.poly[key] = None;
        }
    }
    fn release_pedal(&mut self) {
        for k in 0..128 {
            if !self.held[k] {
                self.keys[k] = 0;
                self.poly[k] = None;
            }
        }
    }
    pub fn combined(&self, msb: usize) -> Option<u16> {
        Some(pair(self.controllers[msb]?, self.controllers[msb + 32]?))
    }
    /// Data entry without its LSB is coarse (seven bit) resolution.
    pub fn parameter(&self) -> Option<(bool, u16, u16)> {
        let p = self.param;
        Some((
            p.nrpn,
            p.id()?,
            pair(p.data[0]?, p.data[1].unwrap_or_default()),
        ))
    }
    fn control(&mut self, i: u8, v: u8) -> String {
        self.controllers[i as usize] = Some(v);
        if i == 6 {
            self.controllers[38] = None;
        }
        match i {
            64 if !self.sustaining() => self.release_pedal(),
            120 => {
                self.held.fill(false);
                self.release_pedal();
            }
            121 => {
                self.controllers.fill(None);
                self.bend = 0;
                self.pressure = None;
                self.poly.fill(None);
                self.param = Parameter::default();
                if !self.sustaining() {
                    self.release_pedal();
                }
            }
            123..=127 => {
                for k in 0..128 {
                    self.release(k);
                }
            }
            98..=101 => self.param.select(i, v),
            _ => {}
        }
        if let Some(text) = self.param.change(i, v) {
            if !self.param.nrpn
                && self.param.id() == Some(0)
                && let Some(msb) = self.param.data[0]
            {
                self.bend_range =
                    Some(msb as f32 + self.param.data[1].unwrap_or_default() as f32 / 100.);
            }
            return text;
        }
        let mut text = format!("CC {i}  {}  ·  {v}", controller(i));
        if i < 64
            && let Some(value) = self.combined((i % 32) as usize)
        {
            text.push_str(&format!(
                "    CC {}+{} = {value} (14-bit)",
                i % 32,
                i % 32 + 32
            ));
        }
        if let Some(id) = self.param.id()
            && matches!(i, 98..=101)
        {
            text.push_str(&format!("    selected {id}"));
        }
        text
    }
    fn voice(&mut self, status: u8, a: u8, b: u8) -> (usize, String) {
        let k = a as usize;
        match status {
            0x90 if b > 0 => {
                self.keys[k] = b;
                self.held[k] = true;
                self.poly[k] = None;
                (NOTES, format!("On   {} ({a})   velocity {b}", note(a)))
            }
            0x80 | 0x90 => {
                self.release(k);
                (NOTES, format!("Off  {} ({a})   release {b}", note(a)))
            }
            0xa0 => {
                self.poly[k] = Some(b);
                (EXPRESSION, format!("Poly pressure   {}   {b}", note(a)))
            }
            0xb0 => (CONTROL, self.control(a, b)),
            0xc0 => {
                self.program = Some(a);
                let bank = self
                    .combined(0)
                    .map(|v| format!("   bank {v}"))
                    .unwrap_or_default();
                (PROGRAM, format!("Program {a}{bank}"))
            }
            0xd0 => {
                self.pressure = Some(a);
                (EXPRESSION, format!("Channel pressure   {a}"))
            }
            _ => {
                self.bend = pair(b, a) as i16 - 8192;
                (EXPRESSION, format!("Pitch bend   {:+}", self.bend))
            }
        }
    }
}
#[derive(Default)]
pub struct Port {
    pub channels: [Channel; 16],
    pub bpm: Option<f64>,
    pub playing: bool,
    pub ticks: u64,
    pub zones: [u8; 2],
    pub timecode: String,
    times: VecDeque<u64>,
    quarters: [u8; 8],
    mask: u8,
}
pub struct Decoded {
    pub kind: usize,
    pub channel: Option<usize>,
    pub text: String,
}
impl Port {
    pub fn parse(&mut self, bytes: &[u8], micros: u64) -> Decoded {
        let status = bytes.first().copied().unwrap_or(0);
        let needed = match status {
            0x80..=0xbf | 0xe0..=0xef | 0xf2 => 3,
            0xc0..=0xdf | 0xf1 | 0xf3 => 2,
            _ => 1,
        };
        if bytes.len() < needed || status < 128 || bytes[1..needed].iter().any(|b| *b >= 128) {
            return Decoded {
                kind: SYSTEM,
                channel: None,
                text: "Malformed message".into(),
            };
        }
        let a = bytes.get(1).copied().unwrap_or(0);
        let b = bytes.get(2).copied().unwrap_or(0);
        let channel = (status < 0xf0).then_some((status & 15) as usize);
        let (kind, text) = if let Some(ch) = channel {
            let voice = &mut self.channels[ch];
            let result = voice.voice(status & 0xf0, a, b);
            if status & 0xf0 == 0xb0 && matches!(ch, 0 | 15) {
                self.zone_control(ch, a);
            }
            result
        } else {
            self.system(status, a, b, bytes, micros)
        };
        Decoded {
            kind,
            channel,
            text,
        }
    }
    fn manager(&self, ch: usize) -> Option<usize> {
        if ch > 0 && ch <= self.zones[0] as usize {
            Some(0)
        } else if ch < 15 && 15 - ch <= self.zones[1] as usize {
            Some(15)
        } else {
            None
        }
    }
    pub fn bend(&self, ch: usize, mode: Mode) -> f32 {
        if mode == Mode::Channels {
            return self.channels[ch].semitones(2.);
        }
        let manager = self.manager(ch);
        let range = if manager.is_some() || (mode == Mode::Mpe && self.zones == [0, 0]) {
            48.
        } else {
            2.
        };
        self.channels[ch].semitones(range) + manager.map_or(0., |m| self.channels[m].semitones(2.))
    }
    fn zone_control(&mut self, ch: usize, cc: u8) {
        let param = self.channels[ch].param;
        if matches!(cc, 6 | 96 | 97)
            && !param.nrpn
            && param.id() == Some(6)
            && let Some(value @ 0..=15) = param.data[0]
        {
            let zone = usize::from(ch == 15);
            self.zones[zone] = value;
            if value > 0 {
                self.zones[1 - zone] = self.zones[1 - zone].min(14u8.saturating_sub(value));
            }
        } else if !matches!(cc, 64 | 120 | 121 | 123) {
            return;
        }
        for i in 0..16 {
            let manager = self.manager(i);
            let down =
                manager.is_some_and(|m| self.channels[m].controllers[64].unwrap_or_default() >= 64);
            let member = &mut self.channels[i];
            let was_down = member.zone_sustain;
            member.zone_sustain = down;
            if manager == Some(ch) && matches!(cc, 120 | 123) {
                member.held.fill(false);
                if cc == 120 || !member.sustaining() {
                    member.release_pedal();
                }
            } else if was_down && !member.sustaining() {
                member.release_pedal();
            }
        }
    }
    fn tick(&mut self, t: u64) {
        if self.playing {
            self.ticks += 1;
        }
        if self
            .times
            .back()
            .is_some_and(|prev| t.saturating_sub(*prev) > 500000)
        {
            self.times.clear();
            self.bpm = None;
        }
        self.times.push_back(t);
        if self.times.len() > 25 {
            self.times.pop_front();
        }
        if self.times.len() >= 7
            && let Some(start) = self.times.front()
            && t > *start
        {
            self.bpm =
                Some(60_000_000. * (self.times.len() - 1) as f64 / (24. * (t - start) as f64));
        }
    }
    fn quarter(&mut self, v: u8) {
        let part = v >> 4;
        self.quarters[part as usize] = v & 15;
        self.mask |= 1 << part;
        if self.mask == 255 {
            let q = self.quarters;
            self.timecode = format!(
                "{:02}:{:02}:{:02}:{:02}  {} fps",
                q[6] + ((q[7] & 1) << 4),
                q[4] + (q[5] << 4),
                q[2] + (q[3] << 4),
                q[0] + (q[1] << 4),
                ["24", "25", "29.97 DF", "30"][((q[7] >> 1) & 3) as usize]
            );
            self.mask = 0;
        }
    }
    fn system(&mut self, s: u8, a: u8, b: u8, bytes: &[u8], micros: u64) -> (usize, String) {
        match s {
            0xf0 => (SYSEX, sysex(bytes)),
            0xf1 => {
                self.quarter(a);
                (
                    TRANSPORT,
                    format!("MTC quarter {}   {}", a >> 4, self.timecode),
                )
            }
            0xf2 => {
                self.ticks = pair(b, a) as u64 * 6;
                (
                    TRANSPORT,
                    format!("Song position {} sixteenths", self.ticks / 6),
                )
            }
            0xf3 => (TRANSPORT, format!("Song select {a}")),
            0xf6 => (SYSTEM, "Tune request".into()),
            0xf7 => (SYSEX, "End of exclusive".into()),
            0xf8 => {
                self.tick(micros);
                (CLOCK, "Timing clock".into())
            }
            0xfa => {
                self.ticks = 0;
                self.playing = true;
                (TRANSPORT, "Start".into())
            }
            0xfb => {
                self.playing = true;
                (TRANSPORT, "Continue".into())
            }
            0xfc => {
                self.playing = false;
                (TRANSPORT, "Stop".into())
            }
            0xfe => (CLOCK, "Active sensing".into()),
            0xff => {
                *self = Self::default();
                (SYSTEM, "System reset".into())
            }
            _ => (SYSTEM, format!("Undefined status {s:02X}")),
        }
    }
}

fn sysex(bytes: &[u8]) -> String {
    let maker = match bytes {
        [_, 0, a, b, ..] => format!("ID 00 {a:02X} {b:02X}"),
        [_, 0x7e, _, 6, 1, ..] => "Identity request".into(),
        [_, 0x7e, _, 6, 2, ..] => "Identity reply".into(),
        [_, 0x7e, ..] => "Universal non-real-time".into(),
        [_, 0x7f, _, 6, cmd, ..] => format!("Machine control {cmd:02X}"),
        [_, 0x7f, _, 4, 1, l, h, ..] => format!("Master volume {}", pair(*h, *l)),
        [_, 0x7f, ..] => "Universal real-time".into(),
        [_, 0x7d, ..] => "Educational".into(),
        [_, 0x41, ..] => "Roland".into(),
        [_, 0x42, ..] => "Korg".into(),
        [_, 0x43, ..] => "Yamaha".into(),
        [_, id, ..] => format!("ID {id:02X}"),
        _ => "Incomplete".into(),
    };
    let end = if bytes.last() == Some(&0xf7) {
        ""
    } else {
        " · missing EOX"
    };
    format!("{maker} · {} bytes{end}", bytes.len())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combines_high_resolution_controls_and_isolates_channels() {
        let mut p = Port::default();
        p.parse(&[0xb1, 1, 25], 0);
        p.parse(&[0xb0, 33, 3], 0);
        assert_eq!(p.channels[1].combined(1), None);
        assert!(p.parse(&[0xb1, 33, 3], 1).text.contains("3203"));
        for msg in [[0xb0, 99, 5], [0xb0, 98, 11], [0xb0, 6, 53]] {
            p.parse(&msg, 0);
        }
        let d = p.parse(&[0xb0, 38, 127], 0);
        assert!(d.text.contains("NRPN 651") && d.text.contains("6911"));
        for msg in [[0xb0, 101, 127], [0xb0, 100, 127]] {
            p.parse(&msg, 0);
        }
        assert!(!p.parse(&[0xb0, 6, 2], 0).text.contains("RPN"));
    }
    #[test]
    fn an_instrument_override_changes_default_bend_but_respects_rpn_zero() {
        let mut p = Port::default();
        p.parse(&[0xe2, 0, 96], 0);
        assert_eq!(p.bend(2, Mode::Auto), 1.);
        assert_eq!(p.bend(2, Mode::Mpe), 24.);
        for msg in [[0xb0, 101, 0], [0xb0, 100, 6], [0xb0, 6, 3], [0xe0, 0, 96]] {
            p.parse(&msg, 0);
        }
        assert_eq!(p.bend(2, Mode::Auto), 25.);
        assert_eq!(p.bend(2, Mode::Channels), 1.);
        for msg in [[0xb2, 101, 0], [0xb2, 100, 0], [0xb2, 6, 12]] {
            p.parse(&msg, 0);
        }
        assert_eq!(p.bend(2, Mode::Mpe), 7.);
        assert_eq!(p.bend(2, Mode::Channels), 6.);
    }

    #[test]
    fn data_entry_precision_and_increment_follow_the_active_parameter() {
        let mut c = Channel::default();
        for (cc, v) in [(101, 0), (100, 0), (6, 2), (38, 99), (96, 0)] {
            c.control(cc, v);
        }
        assert_eq!(c.bend_range, Some(3.));
        c.control(97, 0);
        assert_eq!(c.bend_range, Some(2.99));
        c.control(6, 12);
        assert_eq!(c.bend_range, Some(12.));
        assert!(c.combined(6).is_none());
        for (cc, v) in [(99, 1), (98, 2), (6, 10), (38, 5), (97, 0)] {
            c.control(cc, v);
        }
        assert_eq!(c.parameter(), Some((true, 130, 1284)));
    }
    #[test]
    fn mpe_and_sustained_voice_follow_per_channel_expression() {
        let mut p = Port::default();
        for msg in [
            [0xb0, 101, 0],
            [0xb0, 100, 6],
            [0xb0, 6, 12],
            [0xb2, 101, 0],
            [0xb2, 100, 0],
            [0xb2, 6, 24],
            [0xe2, 0, 96],
            [0x92, 60, 90],
            [0xb2, 74, 115],
            [0xb2, 64, 127],
            [0x92, 60, 0],
        ] {
            p.parse(&msg, 0);
        }
        assert_eq!(p.manager(2), Some(0));
        assert_eq!(p.manager(13), None);
        let c = &p.channels[2];
        assert_eq!(c.bend_range, Some(24.));
        assert_eq!(c.bend, 4096);
        assert_eq!(c.keys[60], 90);
        assert!(!c.held[60]);
        assert_eq!(c.controllers[74], Some(115));
        p.parse(&[0xb2, 64, 0], 0);
        assert_eq!(p.channels[2].keys[60], 0);
    }
    #[test]
    fn upper_zone_pedal_and_pitch_apply_only_to_member_channels() {
        let mut p = Port::default();
        for msg in [
            [0xbf, 101, 0],
            [0xbf, 100, 6],
            [0xbf, 6, 3],
            [0xef, 0, 96],
            [0xee, 0, 96],
            [0x9e, 62, 120],
            [0x92, 65, 127],
            [0xbf, 64, 127],
            [0x8e, 62, 0],
            [0x82, 65, 0],
        ] {
            p.parse(&msg, 0);
        }
        assert_eq!(p.bend(14, Mode::Auto), 25.);
        assert_eq!(p.bend(2, Mode::Auto), 0.);
        assert_eq!(p.channels[14].keys[62], 120);
        assert_eq!(p.channels[2].keys[65], 0);
        p.parse(&[0xbf, 64, 0], 0);
        assert_eq!(p.channels[14].keys[62], 0);
    }
    #[test]
    fn timer_and_sysex_are_decoded_without_channel_context() {
        let mut p = Port::default();
        p.parse(&[0xfa], 0);
        for i in 0..25 {
            p.parse(&[0xf8], i * 500000 / 24);
        }
        assert_eq!(p.bpm, Some(120.));
        assert_eq!(p.ticks, 25);
        assert!(
            p.parse(&[0xf0, 0x7e, 127, 6, 1, 0xf7], 0)
                .text
                .contains("Identity request")
        );
        for (i, v) in [3, 0, 2, 0, 1, 0, 0, 6].iter().enumerate() {
            p.parse(&[0xf1, ((i as u8) << 4) | v], 0);
        }
        assert_eq!(p.timecode, "00:01:02:03  30 fps");
        for status in 0..=255 {
            p.parse(&[status], 0);
            p.parse(&[status, 255, 255], 0);
        }
        p.parse(&[], 0);
    }
}
