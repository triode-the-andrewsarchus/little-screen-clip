use super::signals::Values;
use crate::{
    compression::Settings,
    effects::{Utility, modulation::Target::*},
    mix::Frame,
};

pub(super) fn values(u: &Utility) -> [f32; 4] {
    [u.gain_db, u.amplitude, u.pan, u.width]
}

pub(super) fn utility(
    settings: &Utility,
    ramp: &mut super::Ramp<4>,
    v: Values<'_>,
    data: &mut [Frame],
) {
    for (i, frame) in data.iter_mut().enumerate() {
        let [db, amplitude, pan, width] = ramp.next();
        let gain = (db + v.at(Gain, i)).clamp(-120., 36.);
        let level = 10_f32.powf(gain / 20.) * (amplitude + v.at(Amplitude, i)).clamp(0., 2.);
        let pan = (pan + v.at(Pan, i)).clamp(-1., 1.);
        let width = (width + v.at(Width, i)).clamp(0., 3.);
        if settings.swap {
            frame.swap(0, 1);
        }
        for (sample, invert) in frame.iter_mut().zip(settings.invert) {
            if invert {
                *sample = -*sample;
            }
        }
        let diff = (frame[0] - frame[1]) * (0.5 * (width - 1.));
        frame[0] = (frame[0] + diff) * level * (1. - pan.max(0.));
        frame[1] = (frame[1] - diff) * level * (1. + pan.min(0.));
    }
}

pub(super) fn compression(s: Settings, v: Values<'_>, i: usize) -> Settings {
    Settings {
        makeup_db: (s.makeup_db + v.at(Gain, i)).clamp(-24., 24.),
        threshold_db: (s.threshold_db + v.at(Threshold, i)).clamp(-80., 0.),
        ratio: (s.ratio + v.at(Ratio, i)).clamp(1., 20.),
        mix: (s.mix + v.at(Mix, i)).clamp(0., 1.),
        drive_db: (s.drive_db + v.at(Drive, i)).clamp(0., 24.),
        attack_ms: (s.attack_ms * v.at(Attack, i).exp2()).clamp(0.05, 250.),
        release_ms: (s.release_ms * v.at(Release, i).exp2()).clamp(5., 3000.),
        ..s
    }
}
