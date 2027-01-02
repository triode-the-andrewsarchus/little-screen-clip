use std::{borrow::Cow, sync::atomic::AtomicBool};

use crate::{Audio, Clip, Curve, Id, Kind, MAX_TIME, PanLaw, Point, Session, Shape, Track};

use super::{Result, check_cancel};

pub(super) enum TrackPlan<'a> {
    Audio(AudioPlan<'a>),
    Notes {
        track: &'a Track,
        offset: f64,
        data: String,
    },
}

pub(super) struct AudioPlan<'a> {
    pub track: &'a Track,
    pub clips: Vec<Cow<'a, Clip>>,
    pub rate: u32,
    pub channels: usize,
    pub gain: f64,
    pub pan: f64,
}

pub(super) fn prepare<'a>(
    session: &'a Session,
    format: u8,
    cancel: &AtomicBool,
) -> Result<Vec<TrackPlan<'a>>> {
    check_cancel(cancel)?;
    if !matches!(format, 3 | 4) {
        return Err("Unsupported Audacity copy format".into());
    }
    session.validate()?;
    check_project(session, format)?;
    let mut remaining_bytes = crate::audacity::DOCUMENT_LIMIT;
    if let Some(warp) = &session.project.time_warp {
        remaining_bytes -= 16 * warp.points().len();
    }
    let mut remaining_notes = crate::audacity::allegro::MAX_NOTES;
    let mut plans = Vec::with_capacity(session.project.tracks.len());
    for track in &session.project.tracks {
        let plan = prepare_track(session, track, format, cancel)?;
        if let TrackPlan::Audio(audio) = &plan {
            // At least two serialized doubles per point. Bound the retained
            // plans before proceeding to the next track.
            let points = audio
                .clips
                .iter()
                .flat_map(|c| c.family())
                .map(|c| c.envelope.points.len())
                .sum::<usize>();
            remaining_bytes = remaining_bytes
                .checked_sub(16 * points * audio.channels)
                .ok_or("Audacity envelopes exceed the document limit")?;
        }
        if let TrackPlan::Notes { data, .. } = &plan {
            remaining_bytes = remaining_bytes
                .checked_sub(data.len())
                .ok_or("Audacity copy note tracks exceed the document limit")?;
            remaining_notes = remaining_notes
                .checked_sub(track.sequence.notes.len())
                .ok_or("Audacity copy exceeds the note limit")?;
        }
        plans.push(plan);
    }
    Ok(plans)
}

fn prepare_track<'a>(
    session: &Session,
    track: &'a Track,
    format: u8,
    cancel: &AtomicBool,
) -> Result<TrackPlan<'a>> {
    check_cancel(cancel)?;
    if !track.spectral.edits.is_empty() || track.spectral.noise.is_some() {
        return Err("Render spectral edits or keep a native timeline copy".into());
    }
    let effects = track.effects.audacity(session.project.rate)?;
    if track.kind == Kind::Instrument {
        if !effects.entries.is_empty() {
            return Err("Audacity note track effects need rendering".into());
        }
        if session.project.master != 1. {
            return Err("Audacity copies cannot apply the master gain to note tracks".into());
        }
        let (offset, data) =
            crate::audacity::allegro::export(track, &session.project.clock, cancel).map_err(
                |error| format!("Cannot export track {:?} to Audacity: {error}", track.name),
            )?;
        return Ok(TrackPlan::Notes {
            track,
            offset,
            data,
        });
    }
    prepare_audio(session, track, format, cancel).map(TrackPlan::Audio)
}

// A wave track has a single sample rate and channel layout. Empty tracks
// are mono at the project rate until they receive audio.
fn track_format(session: &Session, track: &Track) -> Result<(u32, usize)> {
    let Some(clip) = track.clips.first() else {
        return Ok((session.project.rate, 1));
    };
    let audio = source(session, clip.source)?;
    let format = (audio.rate, audio.channels());
    if !matches!(format, (1000..=768_000, 1 | 2)) {
        return Err(format!(
            "Cannot export track {:?} to Audacity: it needs a supported mono or stereo source",
            track.name
        ));
    }
    Ok(format)
}

fn prepare_audio<'a>(
    session: &Session,
    track: &'a Track,
    format: u8,
    cancel: &AtomicBool,
) -> Result<AudioPlan<'a>> {
    let unsupported =
        |detail| format!("Cannot export track {:?} to Audacity: {detail}", track.name);
    if track.kind != Kind::Audio || track.destinations().next().is_some() {
        return Err(unsupported("the track or its routing needs rendering"));
    }
    let mut clips: Vec<_> = track.clips.iter().map(Cow::Borrowed).collect();
    clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    let (rate, channels) = track_format(session, track)?;
    if clips
        .windows(2)
        .any(|pair| pair[1].start + 1e-9 < pair[0].end())
    {
        return Err(unsupported("clips overlap"));
    }
    let volume = track_envelope(track).map_err(unsupported)?;
    for clip in &mut clips {
        check_cancel(cancel)?;
        let audio = source(session, clip.source)?;
        if (audio.rate, audio.channels()) != (rate, channels) {
            return Err(unsupported(
                "clips on one track have different sample rates or channel counts",
            ));
        }
        check_clip_tree(clip, session, format, cancel)?;
        if let Some(volume) = volume {
            fold_volume(clip.to_mut(), volume, audio.duration(), format)?;
        }
    }
    let (gain, pan) = mixer(track, channels, session.project.master)
        .ok_or_else(|| unsupported("its EQ, level automation or gain requires rendering"))?;
    Ok(AudioPlan {
        track,
        clips,
        rate,
        channels,
        gain,
        pan,
    })
}

// Audacity uses a balance mixer for both mono and stereo. The equivalent
// stereo coefficients for a mono equal-power pan are expressible with a
// single balance control and fader.
fn mixer(track: &Track, channels: usize, master: f32) -> Option<(f64, f64)> {
    if !track.rack.is_empty() || track.eq != [0.; 3] {
        return None;
    }
    let volume = if varies(&track.volume) {
        1.
    } else {
        track.volume.at(0., 1.)
    };
    let mut gain = f64::from(track.gain) * f64::from(master) * f64::from(volume);
    let mut pan = f64::from(track.pan);
    if track.pan_law == PanLaw::EqualPower && channels == 1 {
        let [left, right] = crate::mix::pan(track, true).map(f64::from);
        gain *= left.max(right);
        pan = if left >= right {
            right / left - 1.
        } else {
            1. - left / right
        };
    }
    (gain <= 64.).then_some((gain, pan))
}

pub(super) fn source(session: &Session, id: Id) -> Result<&Audio> {
    session
        .media
        .get(&id)
        .map(AsRef::as_ref)
        .ok_or_else(|| format!("Missing media {id} in Audacity copy"))
}

fn track_envelope(track: &Track) -> std::result::Result<Option<&Curve>, &'static str> {
    let volume = &track.volume;
    if !varies(volume) {
        return Ok(None);
    }
    if track.effects.enabled().next().is_some() {
        return Err("volume automation after effects needs rendering");
    }
    if volume.points.iter().any(|p| p.value == 0.) {
        return Err("a fade to digital silence needs rendering");
    }
    if track.clips.is_empty() || volume.shape == Shape::Linear {
        return Err("its level automation needs a clip and dB or stepped interpolation");
    }
    Ok(Some(volume))
}

fn check_clip_tree(clip: &Clip, session: &Session, format: u8, cancel: &AtomicBool) -> Result<()> {
    check_cancel(cancel)?;
    check_clip(clip, source(session, clip.source)?, format)?;
    for cut in &*clip.cuts {
        check_clip_tree(&cut.nested(clip)?, session, format, cancel)?;
    }
    Ok(())
}

fn check_clip(clip: &Clip, audio: &Audio, format: u8) -> Result<()> {
    let unsupported = |detail| format!("Cannot export clip {:?} to Audacity: {detail}", clip.name);
    let source_duration = audio.duration();
    if source_duration > MAX_TIME
        || clip.source_end() > source_duration + 1e-9
        || clip.duration < 0.5 * clip.stretch / f64::from(audio.rate)
    {
        return Err(unsupported(
            "its visible range falls outside the source samples",
        ));
    }
    let fades = [clip.start, clip.end()]
        .into_iter()
        .any(|time| clip.fades(time) < 1.);
    if clip.reverse || clip.muted || fades {
        return Err(unsupported("reverse, clip mute or fades need rendering"));
    }
    if clip.cents.fract() != 0. || !(-1200. ..=1200.).contains(&clip.cents) {
        return Err(unsupported(
            "its pitch is outside Audacity's whole-cent octave range",
        ));
    }
    if clip.link.is_some() || (format == 3 && clip.group.is_some()) {
        return Err(unsupported(
            "its links or groups are unsupported in this format",
        ));
    }
    if clip.group.is_some_and(|id| i32::try_from(id).is_err()) {
        return Err(unsupported("its group number is outside Audacity's range"));
    }
    if !compatible_envelope(clip, source_duration, format) {
        return Err(unsupported("its envelope needs rendering"));
    }
    Ok(())
}

fn compatible_envelope(clip: &Clip, length: f64, format: u8) -> bool {
    let points = &clip.envelope.points;
    if points.is_empty() && clip.gain == 1. {
        return true;
    }
    let gain_range = 1e-7..=if format == 3 { 2. } else { 4. };
    let level_fits = |value: f32| gain_range.contains(&(f64::from(value) * f64::from(clip.gain)));
    if points.is_empty() {
        return level_fits(1.);
    }
    if clip.envelope.shape != Shape::Log && points.iter().any(|p| p.value != points[0].value) {
        return false;
    }
    points.windows(3).all(|w| w[0].time < w[2].time)
        && points
            .iter()
            .all(|p| (0. ..=length + 1e-9).contains(&p.time) && level_fits(p.value))
}

fn varies(curve: &Curve) -> bool {
    curve.points.windows(2).any(|p| p[0].value != p[1].value)
}

// A product of dB ramps is another dB ramp between successive knots.
// Evaluate both sides of each knot so simultaneous jumps stay one jump.
// Track times run in project seconds, clip envelopes run in source seconds.
fn fold_volume(clip: &mut Clip, volume: &Curve, length: f64, format: u8) -> Result<()> {
    let mut segment = volume.segment(clip.start, clip.end());
    for point in &mut segment.points {
        point.time = clip.offset + (point.time - clip.start) / clip.stretch;
    }
    let mut knots: Vec<_> = clip
        .envelope
        .points
        .iter()
        .chain(&segment.points)
        .map(|p| p.time)
        .collect();
    knots.sort_unstable_by(f64::total_cmp);
    knots.dedup();
    let mut points = Vec::with_capacity(knots.len());
    for time in knots {
        let before = segment.before(time, 1.) * clip.envelope.before(time, 1.);
        let after = segment.at(time, 1.) * clip.envelope.at(time, 1.);
        if before != after {
            points.push(Point::new(time, before));
        }
        points.push(Point::new(time, after));
    }
    clip.envelope = Curve {
        points,
        shape: Shape::Log,
    };
    if !clip.envelope.valid(0.0..=64.) || !compatible_envelope(clip, length, format) {
        return Err(format!(
            "Combined volume on {:?} exceeds Audacity’s envelope limits",
            clip.name
        ));
    }
    Ok(())
}

fn check_project(session: &Session, format: u8) -> Result<()> {
    if session
        .project
        .time_warp
        .as_ref()
        .is_some_and(|w| w.bypassed())
    {
        return Err(
            "Enable or remove the bypassed time track before making an Audacity copy.".into(),
        );
    }
    if format == 4 && session.project.time_warp.is_some() {
        return Err(
            "Audacity 4 removes time tracks on open. Save an Audacity 3 or native timeline copy."
                .into(),
        );
    }
    if !session.project.clock.changes.is_empty() || !session.project.clock.meters.is_empty() {
        return Err("Audacity copies support a single project tempo and meter".into());
    }
    session
        .project
        .master_effects
        .audacity(session.project.rate)?;
    if session.project.master != 1. && session.project.master_effects.enabled().next().is_some() {
        return Err("A post-effect master gain needs rendering before an Audacity copy".into());
    }
    Ok(())
}
