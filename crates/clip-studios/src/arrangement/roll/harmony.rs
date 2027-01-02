//! Tuning and bend-aware physical pitch are independent of the key a
//! gesture edits. Sample hue along the sound, never across MIDI key numbers.
use crate::arrangement::Ink;
use clip_timeline::{
    Id, Note, Project, Sequence, Tuning,
    pitch::{Guide, Interval},
};
use egui::Color32;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const KEYS: [&str; 12] = [
    "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
];
pub(super) const MODES: &[(&str, &[u16])] = &[
    ("All degrees", &[]),
    ("Major", &[0, 2, 4, 5, 7, 9, 11]),
    ("Natural minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("Harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("Lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("Locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("Major pentatonic", &[0, 2, 4, 7, 9]),
    ("Minor pentatonic", &[0, 3, 5, 7, 10]),
    ("Whole tone", &[0, 2, 4, 6, 8, 10]),
];
pub(in crate::arrangement) fn name(t: &Tuning, key: u8) -> String {
    if t.cents.len() == 13 {
        return format!("{}{}", KEYS[key as usize % 12], i32::from(key) / 12 - 1);
    }
    let degree = (key as i32 - t.root as i32).rem_euclid(t.cents.len() as i32 - 1);
    format!("{key} · {degree}")
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Reference {
    Off,
    #[default]
    Entered,
    Earlier,
    Track(Id),
}
impl Reference {
    pub fn title(self, p: &Project) -> &str {
        match self {
            Self::Off => "No reference",
            Self::Entered => "Last placed",
            Self::Earlier => "Previous in time",
            Self::Track(id) => p.track(id).map_or("Missing track", |t| &t.name),
        }
    }
}

#[derive(Default)]
pub(super) struct Harmony {
    pub reference: Reference,
    pub ghosts: BTreeSet<Id>,
    pub hide_scale: bool,
    pub uniform_notes: bool,
    revision: u64,
    indexes: BTreeMap<Id, Guide>,
}
impl Harmony {
    pub fn refresh(&mut self, p: &Project, active: Id, revision: u64) {
        if self.revision != revision {
            self.revision = revision;
            self.indexes.clear();
        }
        self.ghosts.retain(|&id| p.track(id).is_some());
        if let Reference::Track(id) = self.reference
            && (active == id || p.track(id).is_none())
        {
            self.reference = Reference::Entered;
        }
        for id in std::iter::once(active).chain(self.ghosts.iter().copied()) {
            if let Some(track) = p.track(id) {
                self.indexes
                    .entry(id)
                    .or_insert_with(|| Guide::new(&track.sequence));
            }
        }
    }
    pub fn bends(&self, id: Id) -> Option<&clip_timeline::pitch::Bends> {
        self.indexes.get(&id).map(|g| &g.bends)
    }
    pub fn layer<'a>(&'a self, p: &'a Project, id: Id) -> Option<Layer<'a>> {
        Some(Layer {
            seq: &p.track(id)?.sequence,
            guide: self.indexes.get(&id)?,
        })
    }
    pub fn guide<'a>(
        &'a self,
        p: &'a Project,
        active: Id,
        take: Option<&'a (Sequence, Guide)>,
    ) -> Option<Context<'a>> {
        let own = self.layer(p, active)?;
        let other = if let Reference::Track(id) = self.reference {
            self.layer(p, id)
        } else {
            None
        };
        Some(Context {
            own,
            other,
            recording: take.map(|(seq, guide)| Layer { seq, guide }),
            reference: self.reference,
            show_scale: !self.hide_scale,
            shape_tension: !self.uniform_notes,
            projection: Projection::new(&own.seq.tuning),
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Layer<'a> {
    pub seq: &'a Sequence,
    pub guide: &'a Guide,
}
impl Layer<'_> {
    pub fn sounding_name(self, key: u8, pitch: f64) -> String {
        let key_name = name(&self.seq.tuning, key);
        let cents = (pitch - self.seq.tuning.pitch(key)) * 100.;
        if cents.abs() < 0.05 {
            key_name
        } else {
            format!("{key_name} ({cents:+.1}¢)")
        }
    }
    pub fn entry(self, key: u8, beat: f64) -> f64 {
        self.guide.bends.entry_pitch(self.seq, key, beat)
    }
    pub fn pitch(self, n: &Note, beat: f64) -> f64 {
        self.guide.bends.pitch(self.seq, n, beat)
    }
}

/// Convert an absolute pitch to a fractional key under the current tuning.
/// The fallback for unordered scales is local to the played key, so two
/// deliberately duplicated or inverted degrees remain individually editable.
pub(super) struct Projection {
    keys: [f64; 128],
    ascending: bool,
    step: f64,
}
impl Projection {
    fn new(t: &Tuning) -> Self {
        let keys = std::array::from_fn(|k| t.pitch(k as u8));
        let ascending = keys.windows(2).all(|s| s[0] + 1e-6 < s[1]);
        let step = (t.cents[t.cents.len() - 1] / 100. / (t.cents.len() - 1) as f64).max(1e-4);
        Self {
            keys,
            ascending,
            step,
        }
    }
    pub fn row(&self, pitch: f64, key: u8) -> f64 {
        let i = key as usize;
        if !self.ascending {
            return i as f64 + (pitch - self.keys[i]) / self.step;
        }
        let right = self.keys.partition_point(|&v| v < pitch).clamp(1, 127);
        let lo = self.keys[right - 1];
        (right - 1) as f64 + (pitch - lo) / (self.keys[right] - lo)
    }
}

pub(super) struct Context<'a> {
    pub own: Layer<'a>,
    pub other: Option<Layer<'a>>,
    pub recording: Option<Layer<'a>>,
    pub reference: Reference,
    pub show_scale: bool,
    pub shape_tension: bool,
    pub projection: Projection,
}
impl<'a> Context<'a> {
    pub fn anchor(&self, current: Option<&Note>, beat: f64) -> Option<(Layer<'a>, &'a Note)> {
        let own = self.own;
        let (layer, index) = match self.reference {
            Reference::Off => return None,
            Reference::Entered => {
                let id = current.map(|n| n.id);
                if let Some(take) = self.recording
                    && let Some(i) = take.guide.previous_entry(id)
                {
                    (take, i)
                } else {
                    (own, own.guide.previous_entry(id)?)
                }
            }
            Reference::Earlier => {
                let at = current.map_or(beat, |n| n.beat);
                [Some(own), self.recording]
                    .into_iter()
                    .flatten()
                    .filter_map(|layer| Some((layer, layer.guide.before(at)?)))
                    .max_by(|(a, i), (b, j)| {
                        a.seq.notes[*i].beat.total_cmp(&b.seq.notes[*j].beat)
                    })?
            }
            Reference::Track(_) => {
                let other = self.other?;
                (other, other.guide.sounding(beat)?)
            }
        };
        Some((layer, &layer.seq.notes[index]))
    }
    pub fn interval(&self, current: Option<&Note>, beat: f64, pitch: f64) -> Option<Interval> {
        let (layer, n) = self.anchor(current, beat)?;
        Some(Interval::new(layer.pitch(n, beat), pitch))
    }
    /// A fractional note crosses the boundary gradually. Distance is
    /// measured in local scale steps, including for uneven Scala tunings.
    pub fn scale_weight(&self, row: f64) -> f32 {
        let s = self.own.seq;
        if !self.show_scale || s.scale.degrees.is_empty() {
            return 1.;
        }
        let key = row.round();
        if !s.scale.contains(key as i32, s.tuning.cents.len() - 1) {
            return 0.;
        }
        let u = ((0.5 - (row - key).abs()) / 0.32).clamp(0., 1.) as f32;
        u * u * (3. - 2. * u)
    }
    pub fn color(&self, ink: Ink, interval: Option<Interval>, row: f64) -> Color32 {
        let weight = self.scale_weight(row);
        interval.map_or_else(
            || ink.focus.lerp_to_gamma(ink.panel, (1. - weight) * 0.35),
            |i| interval_color(i, ink.dark, weight),
        )
    }
    /// Inset both edges by the same amount, keeping the sounding pitch
    /// and the edit target fixed. Leave room inside for the note name.
    pub fn inset(&self, interval: Option<Interval>, half: f32) -> f32 {
        if !self.shape_tension {
            return 0.;
        }
        (half - 5.5).clamp(0., 2.) * interval.map_or(0., |i| i.tension)
    }
}

pub(super) fn interval_color(interval: Interval, dark: bool, scale_weight: f32) -> Color32 {
    // Unison and fourth/fifth in cool colors, thirds/sixths green, seconds
    // and sevenths warm, tritone violet. Interpolate around the shorter arc.
    const HUES: [f32; 13] = [
        209., 356., 35., 150., 106., 184., 284., 225., 167., 79., 46., 13., 209.,
    ];
    let x = interval.semitones.abs() % 12.;
    let i = x.floor() as usize;
    let u = x.fract() as f32;
    let delta = (HUES[i + 1] - HUES[i] + 180.).rem_euclid(360.) - 180.;
    let h = (HUES[i] + delta * u * u * (3. - 2. * u)).rem_euclid(360.) / 360.;
    let s = 0.43 + 0.49 * interval.tension;
    let l = if dark {
        0.53 + 0.185 * scale_weight
    } else {
        0.505 - 0.15 * scale_weight
    };
    let v = l + s * l.min(1. - l);
    // These are display HSL choices. Applying the gamma curve again to the
    // individual channels washes out the shifts between nearby intervals.
    let [r, g, b] =
        egui::ecolor::rgb_from_hsv((h, 2. * (1. - l / v), v)).map(|f| (f * 255.).round() as u8);
    Color32::from_rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_timeline::{Kind, Point};
    #[test]
    fn display_lightness_separates_scale_degrees_in_both_themes() {
        let lightness = |c: Color32| {
            let rgb = [c.r(), c.g(), c.b()];
            (f32::from(*rgb.iter().min().unwrap()) + f32::from(*rgb.iter().max().unwrap())) / 510.
        };
        for step in 0..=120 {
            let i = Interval::new(61., 61. + step as f64 / 10.);
            let light = |dark: bool, in_scale: bool| {
                lightness(interval_color(i, dark, f32::from(in_scale)))
            };
            assert!(light(true, true) - light(true, false) > 0.17);
            assert!(light(false, false) - light(false, true) > 0.14);
        }
    }

    #[test]
    fn a_stationary_note_changes_color_with_the_bend_behind_it() {
        let mut p = Project::new("test", 48000);
        let a = p.add_track(Kind::Instrument, "one");
        let b = p.add_track(Kind::Instrument, "two");
        let mut other = Note::new(p.allocate(), 0., 1., 60, 1.);
        other.pitch.set(Point::new(0., 0.));
        other.pitch.set(Point::new(1., 100.));
        p.track_mut(b).unwrap().sequence.notes.push(other);
        let mut h = Harmony {
            reference: Reference::Track(b),
            ..Default::default()
        };
        h.ghosts.insert(b);
        h.refresh(&p, a, 1);
        let g = h.guide(&p, a, None).unwrap();
        let ink = Ink::new(&Default::default());
        let start = g.interval(None, 0., 67.);
        let bent = g.interval(None, 0.9, 67.);
        assert_ne!(g.color(ink, start, 67.), g.color(ink, bent, 67.));
        assert!(g.inset(start, 7.) < g.inset(bent, 7.));
        assert_eq!(g.inset(bent, 3.), 0.);
        assert_eq!(g.inset(None, 7.), 0.);
        assert_eq!(g.interval(None, 0., 67.).unwrap().label(), "↑ P5");
        assert_eq!(g.interval(None, 0.5, 67.).unwrap().label(), "↑ P5 -50.0¢");
    }
    #[test]
    fn scale_weight_crosses_unequal_degrees_smoothly_and_shape_can_be_disabled() {
        let mut p = Project::new("test", 48000);
        let id = p.add_track(Kind::Instrument, "one");
        let s = &mut p.track_mut(id).unwrap().sequence;
        s.tuning = Tuning::equal(19);
        s.tuning.cents[1] = 47.;
        s.scale.root = s.tuning.root;
        s.scale.degrees = vec![0, 2];
        let key = s.tuning.root;
        let pitch = s.tuning.pitch(key);
        let mut h = Harmony {
            uniform_notes: true,
            ..Default::default()
        };
        h.refresh(&p, id, 1);
        let g = h.guide(&p, id, None).unwrap();
        let weight = |bend| g.scale_weight(g.projection.row(pitch + bend, key));
        assert_eq!(weight(0.), 1.);
        assert!((weight(0.34 * 0.47) - 0.5).abs() < 1e-4);
        assert_eq!(weight(0.47), 0.);
        assert_eq!(g.inset(Some(Interval::new(60., 61.)), 9.), 0.);
    }
    #[test]
    fn microtonal_bends_map_to_fractional_rows() {
        let t = Tuning::equal(31);
        let p = Projection::new(&t);
        let bent = t.pitch(60) + 6. / 31.;
        assert!((p.row(bent, 60) - 60.5).abs() < 1e-6);
    }
}
