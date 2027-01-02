use std::sync::atomic::AtomicBool;

use crate::{Audio, Clip, Id, Kind, MAX_TIME, PanLaw, Session, Shape, Track};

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
    pub clips: Vec<&'a Clip>,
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
    session.project.validate()?;
    if !session.project.clock.changes.is_empty() || !session.project.clock.meters.is_empty() {
        return Err("Audacity copies support a single project tempo and meter".into());
    }
    let mut remaining_bytes = crate::audacity::DOCUMENT_LIMIT;
    let mut remaining_notes = crate::audacity::allegro::MAX_NOTES;
    let mut plans = Vec::with_capacity(session.project.tracks.len());
    for track in &session.project.tracks {
        let plan = prepare_track(session, track, format, cancel)?;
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
    if track.kind == Kind::Instrument {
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
    let mut clips: Vec<_> = track.clips.iter().collect();
    clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    let (rate, channels) = if let Some(clip) = clips.first() {
        let audio = source(session, clip.source)?;
        (audio.rate, audio.channels())
    } else {
        (session.project.rate, 1)
    };
    if !matches!((rate, channels), (1000..=768_000, 1 | 2)) {
        return Err(unsupported("it needs a supported mono or stereo source"));
    }
    if clips
        .windows(2)
        .any(|pair| pair[1].start + 1e-9 < pair[0].end())
    {
        return Err(unsupported("clips overlap"));
    }
    for clip in &clips {
        check_cancel(cancel)?;
        let audio = source(session, clip.source)?;
        if (audio.rate, audio.channels()) != (rate, channels) {
            return Err(unsupported(
                "clips on one track have different sample rates or channel counts",
            ));
        }
        check_clip(clip, audio, format)?;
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
    let points = &track.volume.points;
    let volume = points.first().map_or(1., |point| point.value);
    if !track.rack.is_empty()
        || track.eq != [0.; 3]
        || points.iter().any(|point| point.value != volume)
    {
        return None;
    }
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
    points.windows(2).all(|pair| pair[0].time < pair[1].time)
        && points
            .iter()
            .all(|p| (0. ..=length + 1e-9).contains(&p.time) && level_fits(p.value))
}
