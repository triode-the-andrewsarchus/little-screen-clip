//! The same handles edit a gain curve and any native parameter lane.
//! Only gain is displayed on a perceptual scale.
use super::Studio;
use clip_timeline::{Curve, Id, Track};
use egui::Rect;

#[derive(Clone, Copy)]
pub(in crate::arrangement) enum Mapping {
    Volume,
    Control { slot: Id, id: u32, lo: f32, hi: f32 },
}
pub(super) struct Lane<'a> {
    pub label: &'a str,
    pub curve: &'a Curve,
    pub mapping: Mapping,
    pub base: f32,
}

impl Mapping {
    pub fn y(self, rect: Rect, value: f32) -> f32 {
        let amount = match self {
            Self::Volume => (value.max(0.) / 2.).sqrt().min(1.),
            Self::Control { lo, hi, .. } => ((value - lo) / (hi - lo)).clamp(0., 1.),
        };
        rect.bottom() - 5. - (rect.height() - 10.) * amount
    }
    pub fn value(self, rect: Rect, y: f32) -> f32 {
        let a = ((rect.bottom() - 5. - y) / (rect.height() - 10.)).clamp(0., 1.);
        match self {
            Self::Volume => {
                let g = 2. * a * a;
                if (g - 1.).abs() < 0.035 { 1. } else { g }
            }
            Self::Control { lo, hi, .. } => (lo + a * (hi - lo)).clamp(lo, hi),
        }
    }
    pub fn edit(self, t: &mut Track) -> Option<&mut Curve> {
        match self {
            Self::Volume => Some(&mut t.volume),
            Self::Control { slot, id, .. } => {
                let device = t.rack.iter_mut().find(|s| s.id == slot)?;
                device.device.parameter(id)?;
                Some(device.automation.entry(id).or_default())
            }
        }
    }
}

impl Studio {
    pub(super) fn envelope<'a>(&self, t: &'a Track) -> Lane<'a> {
        static EMPTY: std::sync::LazyLock<Curve> = std::sync::LazyLock::new(Curve::default);
        if self.automation
            && let Some((track, slot, id)) = self.rack.lane
            && track == t.id
            && let Some(s) = t.rack.iter().find(|d| d.id == slot)
            && let Some(p) = s.device.parameter(id)
        {
            return Lane {
                label: &p.name,
                curve: s.automation.get(&id).unwrap_or(&EMPTY),
                mapping: Mapping::Control {
                    slot,
                    id,
                    lo: p.min as f32,
                    hi: p.max as f32,
                },
                base: s.value(p) as f32,
            };
        }
        Lane {
            label: "0 dB",
            curve: &t.volume,
            mapping: Mapping::Volume,
            base: 1.,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_fader_point_keeps_an_explicit_shape() {
        let mut track = Track::new(1, clip_timeline::Kind::Audio, "Test");
        assert_eq!(track.volume.shape, clip_timeline::Shape::Log);
        track.volume.shape = clip_timeline::Shape::Hold;
        Mapping::Volume
            .edit(&mut track)
            .unwrap()
            .set(clip_timeline::Point::new(0., 1.));
        assert_eq!(track.volume.shape, clip_timeline::Shape::Hold);
    }
    #[test]
    fn bipolar_parameter_and_gain_have_different_centers() {
        let r = Rect::from_min_max(egui::pos2(0., 5.), egui::pos2(100., 115.));
        let m = Mapping::Control {
            slot: 4,
            id: 0,
            lo: -64.,
            hi: 64.,
        };
        assert_eq!(m.y(r, 0.), 60.);
        for v in [-64., -32., 0., 16., 64.] {
            assert_eq!(m.value(r, m.y(r, v)), v);
        }
        assert_eq!(Mapping::Volume.value(r, 60.), 0.5);
    }
}
