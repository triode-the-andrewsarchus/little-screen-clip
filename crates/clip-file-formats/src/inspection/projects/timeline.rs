//! Timelines rendered by the shared arranger. Both strip and sort inspection
//! stop at the metadata index. No samples, sidecars or devices are opened.
use super::{Counts, Inventory, Report, arrangement_report, check, timed};
use crate::inspection::sandbox::Worker;
use clip_timeline::{Project, native};
use std::{fs::File, os::unix::fs::FileExt, sync::atomic::AtomicBool};

fn name(ext: &str) -> &'static str {
    match ext {
        "aup3" => "Audacity 3",
        "aup4" => "Audacity 4",
        "aup" => "Audacity XML",
        _ => "Little Screen timeline",
    }
}

fn project(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Project, String> {
    if ext == native::EXT {
        let file = file.try_clone().map_err(|e| e.to_string())?;
        return native::inspect(move |at, out| {
            file.read_exact_at(out, at).map_err(|e| e.to_string())
        });
    }
    // On a different filesystem, avoid copying potentially gigabytes just
    // to query the two metadata blobs. SQLite only sees a private RO mount.
    if ext != "aup"
        && file.metadata().is_ok_and(|m| m.len() > 16 << 20)
        && let Some(bytes) = Worker::Design.read(file, &["--audacity".into()], cancel)?
    {
        let p: Project =
            serde_json::from_slice(&bytes).map_err(|e| format!("Invalid project summary: {e}"))?;
        p.validate()?;
        return Ok(p);
    }
    Ok(crate::audacity::inspect(file, "", cancel)?.project)
}

pub(super) fn inventory(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Inventory, String> {
    let p = project(file, ext, cancel)?;
    let [n, d] = p.clock.meter;
    let plugins = p.offline_effects.len() + p.tracks.iter().map(|t| t.rack.len()).sum::<usize>();
    let clips = p.tracks.iter().map(|t| t.clips.len()).sum();
    let mut automation = 0;
    for t in &p.tracks {
        automation += t.volume.points.len();
        automation += t
            .clips
            .iter()
            .map(|c| c.envelope.points.len())
            .sum::<usize>();
        automation += t
            .rack
            .iter()
            .flat_map(|d| d.automation.values())
            .map(|a| a.points.len())
            .sum::<usize>();
    }
    Ok(Inventory {
        bpm: Some(p.clock.bpm),
        signature: Some(format!("{n}/{d}")),
        rate: Some(p.rate),
        tracks: Some(p.tracks.len()),
        clips: Some(clips),
        application: name(ext).into(),
        creator: p.tags.get("ARTIST").cloned().unwrap_or_default(),
        arrangement: Some(Counts {
            references: p.media_ids().len(),
            plugins,
            markers: p.labels.len(),
            automation,
        }),
        title: p.title,
        ..Default::default()
    })
}

fn lane_report(doc: &mut Report, p: &Project, lane: usize, origin: f64) -> bool {
    let track = &p.tracks[lane];
    if let Some(color) = track.color {
        doc.lane_colors.insert(lane, color);
    }
    let status = if track.mute {
        "Muted"
    } else if track.solo {
        "Solo"
    } else {
        "Track"
    };
    if !doc.row(
        &track.name,
        status,
        format!(
            "{:?} · {:.2}× · pan {:+.2}",
            track.kind, track.gain, track.pan
        ),
    ) {
        return false;
    }
    for c in &track.clips {
        if !timed(
            doc,
            &c.name,
            "Audio",
            format!(
                "{} · {:.3} – {:.3} s · {:.3}× · {:+.1}¢ · {} gain points",
                track.name,
                c.start,
                c.end(),
                c.stretch,
                c.cents,
                c.envelope.points.len()
            ),
            lane,
            Some((c.start - origin, c.end() - origin)),
        ) {
            break;
        }
    }
    for n in &track.sequence.notes {
        let a = p.clock.seconds(n.beat) - origin;
        let b = p.clock.seconds(n.end()) - origin;
        if !timed(
            doc,
            &format!("Key {}", n.key),
            "Note",
            format!("Velocity {:.0} · {:+.1}¢", n.velocity * 127., n.cents),
            lane,
            Some((a, b)),
        ) {
            break;
        }
    }
    true
}

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Report, String> {
    let p = project(file, ext, cancel)?;
    let mut doc = arrangement_report(name(ext), "s");
    let clips: usize = p.tracks.iter().map(|t| t.clips.len()).sum();
    let notes: usize = p.tracks.iter().map(|t| t.sequence.notes.len()).sum();
    let origin = p.start();
    doc.summary = format!(
        "{} tracks · {clips} clips · {notes} notes · {:.2} s · {} Hz · {} BPM",
        p.tracks.len(),
        p.end() - origin,
        p.rate,
        p.clock.bpm
    );
    if !p.title.is_empty() {
        doc.row("Title", &p.title, name(ext));
    }
    for lane in 0..p.tracks.len() {
        check(cancel)?;
        if !lane_report(&mut doc, &p, lane, origin) {
            break;
        }
    }
    for label in &p.labels {
        check(cancel)?;
        let mut detail: String = p.lane_name(&label.lane).chars().take(240).collect();
        for (edge, hz) in ["low", "high"].into_iter().zip(label.band) {
            if let Some(hz) = hz {
                detail.push_str(&format!(" · {edge} {hz} Hz"));
            }
        }
        if !timed(
            &mut doc,
            &label.title,
            "Label",
            detail,
            p.tracks.len(),
            Some((label.start - origin, label.end - origin)),
        ) {
            break;
        }
    }
    for row in &p.offline_effects {
        doc.row("Effect", "Offline", row);
    }
    for message in &p.warnings {
        doc.row("Notice", "", message);
    }
    Ok(doc)
}
