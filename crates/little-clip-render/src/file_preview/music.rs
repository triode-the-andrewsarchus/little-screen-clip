//! Bounded clipboard cards for sample mappings, modular patches and timed text.
use super::{Preview, Summary};
use clip_file_formats::vcv;
use little_clip_core::{
    engineering::{analysis::session_timeline, waveforms::display_value},
    file_format::lowercase_extension,
    file_source::read_file_snapshot,
    midi::midi_note_name,
    multisample,
    path_address::display_path,
    subtitles,
};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(test)]
mod tests;

enum Card {
    Mapping,
    Rack,
    Subtitle(subtitles::Format),
    Session,
}

impl Card {
    fn for_path(path: &Path) -> Option<Self> {
        Some(match lowercase_extension(path)?.as_ref() {
            "sfz" | "sf2" | "dspreset" | "dslibrary" | "multisample" | "xrni" | "nki" | "exs" => {
                Self::Mapping
            }
            "vcv" | "vcvss" => Self::Rack,
            "clip-analysis" => Self::Session,
            extension => Self::Subtitle(subtitles::Format::from_extension(extension)?),
        })
    }
}

pub(super) fn candidate(path: &Path) -> bool {
    Card::for_path(path).is_some()
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let title = path.file_name().map(Path::new).map(display_path)?;
    let summary = match Card::for_path(path)? {
        Card::Mapping => mapping(path, &title, cancel)?,
        Card::Rack => rack(path, &title)?,
        Card::Subtitle(format) => subtitle(path, &title, format, cancel)?,
        Card::Session => session(path, &title, cancel)?,
    };
    (!cancel.load(Ordering::Relaxed)).then_some(Preview::Summary(summary))
}

fn mapping(path: &Path, title: &str, cancel: &AtomicBool) -> Option<Summary> {
    let mapping = multisample::read(path, cancel).ok()?;
    let document = mapping.document;
    let instruments = document.instruments.len();
    let total: usize = document.instruments.iter().map(|i| i.regions.len()).sum();
    if total == 0 {
        return None;
    }
    let mut summary = Summary::new(
        title,
        format!("Multisample · Instruments {instruments} · Regions {total}"),
    );
    let base = path.parent()?;
    summary.companions = mapping
        .includes
        .into_iter()
        .map(|(relative, source)| (base.join(relative), Some(source)))
        .collect();
    for (instrument, region) in document
        .instruments
        .iter()
        .flat_map(|instrument| {
            instrument
                .regions
                .iter()
                .map(move |region| (instrument, region))
        })
        .take(5)
    {
        let name = if region.name.is_empty() {
            &instrument.name
        } else {
            &region.name
        };
        summary.row(
            name,
            format!(
                "{}–{} · vel {}–{}",
                midi_note_name(region.key[0]),
                midi_note_name(region.key[1]),
                region.velocity[0],
                region.velocity[1],
            ),
        );
    }
    Some(summary)
}

fn rack(path: &Path, title: &str) -> Option<Summary> {
    let patch = vcv::read_patch_path(path).ok()?;
    let kind = if patch.is_strip {
        "VCV Rack selection"
    } else {
        "VCV Rack patch"
    };
    let mut summary = Summary::new(
        title,
        format!(
            "{kind} · Modules {} · Cables {}",
            patch.modules.len(),
            patch.cables.len()
        ),
    );
    for (plugin, model) in patch.panel_keys().into_iter().take(5) {
        let label = vcv::VcvCatalog::embedded()
            .module_info(&plugin, &model)
            .and_then(|module| module.name.as_deref())
            .unwrap_or(&model);
        summary.row(plugin, label);
    }
    Some(summary)
}

fn subtitle(
    path: &Path,
    title: &str,
    format: subtitles::Format,
    cancel: &AtomicBool,
) -> Option<Summary> {
    let bytes = read_file_snapshot(path, subtitles::MAX_BYTES).ok()?;
    let source = std::str::from_utf8(&bytes).ok()?;
    let document = subtitles::Document::parse(source, format, cancel).ok()?;
    let mut summary = Summary::new(
        title,
        format!(
            "Cues {} · {}",
            document.cues.len(),
            subtitles::format_time(document.timeline.duration_ms),
        ),
    );
    for cue in document.cues.iter().take(5) {
        let snippet = cue
            .text
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("");
        summary.row(subtitles::format_time(cue.start_ms), snippet);
    }
    Some(summary)
}

fn session(path: &Path, title: &str, cancel: &AtomicBool) -> Option<Summary> {
    let timeline = session_timeline::Timeline::read(path, cancel).ok()?;
    let mut summary = Summary::new(
        title,
        format!(
            "Analysis session · Recordings {} · Equations {}",
            timeline.recordings.len(),
            timeline.equations
        ),
    );
    let interval = |range: std::ops::Range<f64>| {
        format!(
            "{} … {}",
            display_value(range.start, "s"),
            display_value(range.end, "s")
        )
    };
    summary.row("Saved window", interval(timeline.span));
    for (label, range) in timeline.recordings.into_iter().take(5) {
        summary.row(label, interval(range));
    }
    Some(summary)
}
