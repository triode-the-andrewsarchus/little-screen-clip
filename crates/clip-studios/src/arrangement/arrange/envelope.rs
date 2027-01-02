//! The same handles edit a gain curve and any native parameter lane.
//! Only gain is displayed on a perceptual scale.
use super::Axis;
use clip_timeline::{Clip, Curve, Id, Point, Project, Track};
use egui::{Pos2, Rect, pos2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::arrangement) enum Automation {
    Off,
    Volume,
    Region(Id),
    Parameter(Id, Id, u32),
    Modulator(Id, usize),
}

impl Automation {
    pub fn toggle(&mut self, target: Self) {
        *self = if *self == target { Self::Off } else { target };
    }
    pub fn toggle_draw(&mut self) {
        *self = if *self == Self::Off {
            Self::Volume
        } else {
            Self::Off
        };
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Off | Self::Volume => "Volume",
            Self::Region(_) => "Clip gain",
            Self::Parameter(..) => "Parameter",
            Self::Modulator(..) => "Modulation",
        }
    }
    pub fn available(self, project: &Project, selected: Option<Id>) -> bool {
        match self {
            Self::Region(id) => selected == Some(id),
            Self::Parameter(track, ..) | Self::Modulator(track, _) => {
                project.track(track).and_then(|t| self.lane(t)).is_some()
            }
            _ => true,
        }
    }
    pub(super) fn lane(self, t: &Track) -> Option<Lane<'_>> {
        static EMPTY: std::sync::LazyLock<Curve> = std::sync::LazyLock::new(Curve::default);
        Some(match self {
            Self::Region(id) => {
                let c = t.clips.iter().find(|c| c.id == id)?;
                Lane {
                    label: "Clip · 0 dB",
                    curve: &c.envelope,
                    region: Some(c),
                    mapping: Mapping::Region,
                    base: 1.,
                }
            }
            Self::Modulator(owner, index) => {
                if owner != t.id {
                    return None;
                }
                let clip_timeline::effects::modulation::Source::Envelope(curve) =
                    t.effects.sources.get(index)?
                else {
                    return None;
                };
                Lane {
                    label: "Mod · 0",
                    curve,
                    region: None,
                    mapping: Mapping::Control { lo: -1., hi: 1. },
                    base: 0.,
                }
            }
            Self::Parameter(track, slot, id) => {
                let s = t.rack.iter().find(|d| track == t.id && d.id == slot)?;
                let p = s.device.parameter(id)?;
                Lane {
                    label: &p.name,
                    curve: s.automation.get(&id).unwrap_or(&EMPTY),
                    region: None,
                    mapping: Mapping::Control {
                        lo: p.min as f32,
                        hi: p.max as f32,
                    },
                    base: s.value(p) as f32,
                }
            }
            Self::Off if t.volume.points.is_empty() => return None,
            Self::Off | Self::Volume => Lane {
                label: "0 dB",
                curve: &t.volume,
                region: None,
                mapping: Mapping::Volume,
                base: 1.,
            },
        })
    }
    pub(super) fn edit<R>(
        self,
        project: &mut Project,
        track: Id,
        change: impl FnOnce(&mut Curve) -> R,
    ) -> Option<R> {
        let t = project.track_mut(track)?;
        match self {
            Self::Volume => Some(change(&mut t.volume)),
            Self::Region(id) => {
                let c = t.clips.iter_mut().find(|c| c.id == id)?;
                let result = change(&mut c.envelope);
                project.propagate(id);
                Some(result)
            }
            Self::Modulator(owner, i) if owner == track => {
                let clip_timeline::effects::modulation::Source::Envelope(curve) =
                    t.effects.sources.get_mut(i)?
                else {
                    return None;
                };
                Some(change(curve))
            }
            Self::Parameter(target, slot, id) if target == track => {
                let device = t.rack.iter_mut().find(|s| s.id == slot)?;
                device.device.parameter(id)?;
                Some(change(device.automation.entry(id).or_default()))
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Mapping {
    Volume,
    Region,
    Control { lo: f32, hi: f32 },
}
pub(super) struct Lane<'a> {
    pub label: &'a str,
    pub curve: &'a Curve,
    region: Option<&'a Clip>,
    pub mapping: Mapping,
    pub base: f32,
}

impl Mapping {
    pub fn y(self, rect: Rect, value: f32) -> f32 {
        let amount = match self {
            Self::Volume => (value.max(0.) / 2.).sqrt().min(1.),
            Self::Region => (value.max(0.) / 4.).sqrt().min(1.),
            Self::Control { lo, hi, .. } => ((value - lo) / (hi - lo)).clamp(0., 1.),
        };
        rect.bottom() - 5. - (rect.height() - 10.) * amount
    }
    pub fn value(self, rect: Rect, y: f32) -> f32 {
        let a = ((rect.bottom() - 5. - y) / (rect.height() - 10.)).clamp(0., 1.);
        match self {
            Self::Volume | Self::Region => {
                let g = if matches!(self, Self::Region) {
                    (4. * a * a).max(1e-5)
                } else {
                    2. * a * a
                };
                if (g - 1.).abs() < 0.035 { 1. } else { g }
            }
            Self::Control { lo, hi, .. } => (lo + a * (hi - lo)).clamp(lo, hi),
        }
    }
    pub fn describe(self, value: f32) -> String {
        match self {
            Self::Control { .. } => format!("{value:.3}"),
            _ if value <= 0. => "−∞ dB".into(),
            _ => format!("{:+.1} dB", 20. * value.log10()),
        }
    }
}

impl Lane<'_> {
    pub fn bounds(&self, lane: Axis) -> Rect {
        self.region
            .map_or(lane.rect, |c| lane.range(c.start, c.end()))
    }
    pub fn local(&self, time: f64) -> f64 {
        self.region
            .map_or(time, |c| c.source_time(time.clamp(c.start, c.end())))
    }
    pub fn timeline(&self, local: f64) -> f64 {
        self.region.map_or(local, |c| c.timeline_time(local))
    }
    pub fn position(&self, lane: Axis, point: Point) -> Pos2 {
        pos2(
            lane.x(self.timeline(point.time)),
            self.mapping.y(lane.rect, point.value),
        )
    }
    pub fn visible(&self, lane: Axis) -> std::ops::Range<usize> {
        let a = self.local(lane.left);
        let b = self.local(lane.right());
        let points = &self.curve.points;
        points.partition_point(|p| p.time < a.min(b))
            ..points.partition_point(|p| p.time <= a.max(b))
    }
    pub fn nearest(&self, lane: Axis, pos: Pos2) -> Option<usize> {
        self.visible(lane)
            .filter_map(|i| {
                let d = self.position(lane, self.curve.points[i]).distance_sq(pos);
                (d < 64.).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

/// A single edit at a jump should change only one side. A newly placed
/// point updates the outgoing value and keeps the incoming handle intact.
pub(in crate::arrangement) fn place(curve: &mut Curve, point: Point) -> usize {
    let i = curve.points.partition_point(|p| p.time <= point.time);
    if i > 0 && curve.points[i - 1].time == point.time {
        curve.points[i - 1] = point;
        i - 1
    } else {
        curve.points.insert(i, point);
        i
    }
}

pub(in crate::arrangement) fn move_point(points: &mut [Point], index: usize, mut point: Point) {
    if index >= points.len() {
        return;
    }
    let a = index
        .checked_sub(1)
        .map_or(f64::NEG_INFINITY, |i| points[i].time);
    let b = points.get(index + 1).map_or(f64::INFINITY, |p| p.time);
    point.time = point.time.clamp(a, b);
    // Keep both sides of a discontinuity addressable. Do not pile a third
    // point on top when snapping a neighbour to the same beat.
    if (index >= 2 && points[index - 2].time == point.time)
        || points.get(index + 2).is_some_and(|p| p.time == point.time)
        || a == b
    {
        point.time = points[index].time;
    }
    points[index] = point;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modulator_edits_are_signed_and_specific_to_the_track_and_source() {
        use clip_timeline::{Kind, effects::modulation::Source};
        let mut p = Project::new("Envelope", 48000);
        let a = p.add_track(Kind::Audio, "a");
        let b = p.add_track(Kind::Audio, "b");
        for row in &mut p.tracks {
            row.effects.sources = vec![
                Source::Oscillator(Default::default()),
                Source::Envelope(Default::default()),
            ];
        }
        let target = Automation::Modulator(a, 1);
        assert!(target.available(&p, None));
        assert!(!Automation::Modulator(a, 0).available(&p, None));
        assert!(target.edit(&mut p, b, |_| panic!()).is_none());
        target
            .edit(&mut p, a, |c| c.set(Point::new(1., -0.65)))
            .unwrap();
        let t = p.track(a).unwrap();
        let lane = target.lane(t).unwrap();
        assert_eq!(lane.curve.at(1., 0.), -0.65);
        assert!(t.volume.points.is_empty());
        assert!(target.lane(p.track(b).unwrap()).is_none());
        let rect = Rect::from_min_max(pos2(0., 0.), pos2(100., 100.));
        assert_eq!(lane.mapping.y(rect, 0.), rect.center().y);
    }

    #[test]
    fn first_fader_point_keeps_an_explicit_shape() {
        let mut project = Project::new("Test", 48000);
        let id = project.add_track(clip_timeline::Kind::Audio, "Test");
        let track = project.track_mut(id).unwrap();
        assert_eq!(track.volume.shape, clip_timeline::Shape::Log);
        track.volume.shape = clip_timeline::Shape::Hold;
        Automation::Volume
            .edit(&mut project, id, |curve| curve.set(Point::new(0., 1.)))
            .unwrap();
        let track = project.track(id).unwrap();
        assert_eq!(track.volume.shape, clip_timeline::Shape::Hold);
    }
    #[test]
    fn reverse_trim_and_stretch_keep_jump_handles_in_source_time() {
        let mut t = Track::new(1, clip_timeline::Kind::Audio, "A");
        let mut c = Clip::new(2, 3, "A", 10., 6.);
        c.stretch = 2.;
        c.reverse = true;
        c.offset = 4.;
        c.envelope.points = vec![
            Point::new(3., 0.7),
            Point::new(5., 0.25),
            Point::new(5., 1.),
            Point::new(8., 0.8),
        ];
        t.clips.push(c);
        let axis = Axis {
            rect: Rect::from_min_max(pos2(0., 0.), pos2(800., 110.)),
            left: 9.,
            zoom: 100.,
        };
        let lane = Automation::Region(2).lane(&t).unwrap();
        assert_eq!(lane.visible(axis), 1..3);
        assert_eq!(
            lane.bounds(axis).x_range(),
            egui::emath::Rangef::new(100., 700.)
        );
        assert_eq!(lane.local(8.), 7.);
        assert_eq!(lane.local(17.), 4.);
        assert_eq!(lane.local(14.), 5.);
        assert_eq!(lane.nearest(axis, pos2(500., 80.)), Some(1));
        assert_eq!(lane.nearest(axis, pos2(500., 55.)), Some(2));
        assert_eq!(lane.nearest(axis, pos2(300., 55.)), None);
        let curve = &mut t.clips[0].envelope;
        assert_eq!(place(curve, Point::new(5., 0.75)), 2);
        assert_eq!(curve.points[1], Point::new(5., 0.25));
        move_point(&mut curve.points, 3, Point::new(4., 1.));
        assert_eq!(curve.points[3], Point::new(8., 1.));
    }

    #[test]
    fn editing_one_linked_region_leaves_other_tracks_and_faders_alone() {
        let mut p = Project::new("Links", 48000);
        let t = p.add_track(clip_timeline::Kind::Audio, "A");
        let other = p.add_track(clip_timeline::Kind::Audio, "B");
        let id = p.allocate();
        let source = p.allocate();
        p.track_mut(t)
            .unwrap()
            .clips
            .push(Clip::new(id, source, "A", 0., 3.));
        let copy = p.duplicate(id, 4., true).unwrap();
        let target = Automation::Region(id);
        assert!(target.lane(p.track(other).unwrap()).is_none());
        assert!(
            target
                .edit(&mut p, other, |_| panic!("wrong track"))
                .is_none()
        );
        target
            .edit(&mut p, t, |c| place(c, Point::new(1., 0.25)))
            .unwrap();
        let curve = &p.clip(copy).unwrap().envelope;
        assert_eq!(curve.points, [Point::new(1., 0.25)]);
        assert_eq!(curve.shape, clip_timeline::Shape::Log);
        assert!(p.track(t).unwrap().volume.points.is_empty());
        assert!(!target.available(&p, Some(copy)));
        target.edit(&mut p, t, |c| c.points.remove(0)).unwrap();
        assert!(p.clip(copy).unwrap().envelope.points.is_empty());
    }

    #[test]
    fn bipolar_parameter_and_gain_have_different_centers() {
        let r = Rect::from_min_max(egui::pos2(0., 5.), egui::pos2(100., 115.));
        let m = Mapping::Control { lo: -64., hi: 64. };
        assert_eq!(m.y(r, 0.), 60.);
        for v in [-64., -32., 0., 16., 64.] {
            assert_eq!(m.value(r, m.y(r, v)), v);
        }
        assert_eq!(Mapping::Volume.value(r, 60.), 0.5);
    }
}
