//! Sampler metadata without audition or reference resolution. Regions can
//! share one recording. Synthetic SFZ oscillators are not recordings.
use super::{Category, Field, Summary};
use little_clip_core::multisample::{self, Document, xml::Controls};
use std::{collections::BTreeSet, fs::File, path::Path, sync::atomic::AtomicBool};

pub(super) fn xml(file: &mut File) -> Result<Summary, String> {
    let (bytes, _) =
        crate::file_source::read_held_snapshot(file, 4 << 20).map_err(|e| e.to_string())?;
    let (document, settings) = multisample::xml::inventory(&bytes, "")?;
    let mut out = Summary::group(Category::Multisample);
    mapping(&document, false, &mut out);
    if let Some(settings) = settings {
        controls(settings, &mut out)
    }
    Ok(out)
}

pub(super) fn read(
    path: &Path,
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    if ext == "dspreset" {
        *out = xml(file)?;
        return Ok(());
    }
    let doc = if ext == "sfzi" {
        let (bytes, _) =
            crate::file_source::read_held_snapshot(file, 4 << 20).map_err(|e| e.to_string())?;
        multisample::sfz::parse(&bytes)?
    } else {
        multisample::read(path, cancel)?.document
    };
    mapping(&doc, matches!(ext, "sfz" | "sfzi"), out);
    Ok(())
}

fn mapping(doc: &Document, sfz: bool, out: &mut Summary) {
    let mut samples = BTreeSet::new();
    let mut waves = BTreeSet::new();
    let mut count = 0;
    let mut loops = false;
    let mut bounds = (127u8, 0u8);
    for region in doc.instruments.iter().flat_map(|i| &i.regions) {
        if sfz && let Some(wave) = region.sample.strip_prefix('*') {
            waves.insert(wave);
        } else if !region.sample.is_empty() {
            samples.insert(region.sample.as_str());
        }
        if sfz && count == 0 {
            sfz_fields(region, out)
        }
        count += 1;
        loops |= !region.loops.is_empty();
        bounds.0 = bounds.0.min(region.key[0]);
        bounds.1 = bounds.1.max(region.key[1]);
    }
    if !sfz && let Some(first) = doc.instruments.first() {
        out.text(Field::Instrument, &first.name)
    }
    if count > 0 {
        out.pitch_range(bounds);
        out.flag(Field::HasLoop, loops);
    }
    out.number(Field::Instruments, doc.instruments.len());
    out.number(Field::Regions, count);
    out.number(Field::Samples, samples.len());
    out.text(
        Field::Waveform,
        waves.into_iter().take(8).collect::<Vec<_>>().join(", "),
    );
}

fn sfz_fields(region: &multisample::Region, out: &mut Summary) {
    for (name, s) in &region.properties {
        let val = s.parse::<f64>().ok();
        match name.as_str() {
            "fil_type" => out.text(Field::Filter, s),
            "cutoff" => frequency(val, out),
            "resonance" => {
                if let Some(db) = val {
                    out.measurement(Field::ResonanceDb, db, format!("{db} dB"))
                }
            }
            "polyphony" => {
                if let Ok(v) = s.parse::<u32>() {
                    out.number(Field::Polyphony, v)
                }
            }
            _ => {}
        }
    }
}

fn frequency(value: Option<f64>, out: &mut Summary) {
    if let Some(value) = value.filter(|&v| v > 0.) {
        out.measurement(Field::Cutoff, value, format!("{value} Hz"))
    }
}

fn controls(c: Controls, out: &mut Summary) {
    if let Some(max) = c.polyphony {
        out.number(Field::Polyphony, max)
    }
    if let Some(name) = c.sound_type {
        out.text(Field::SoundType, name)
    }
    out.text(
        Field::Waveform,
        c.waveforms
            .into_iter()
            .take(8)
            .collect::<Vec<_>>()
            .join(", "),
    );
    if let Some(filter) = c.filter {
        out.text(Field::Filter, filter);
        frequency(c.cutoff, out);
        if let Some(q) = c.resonance {
            out.measurement(Field::Resonance, q, q.to_string())
        }
    }
    out.number(Field::Lfos, c.lfos);
    out.number(Field::Envelopes, c.envelopes);
    out.number(Field::ModRoutes, c.routes);
    out.number(Field::Effects, c.effects);
    out.flag(Field::Arpeggiator, c.arpeggiator);
    out.flag(Field::Sequencer, c.sequencer);
}
