//! Passive transport, patch and preset metadata, independent of playback.
use super::*;
mod analysis;
mod tags;
mod wave;
use clip_file_formats::inspection::{graph, projects, visual};

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    if input.family == Category::Audio {
        tags::read(&input, out);
        analysis::estimates(&input, out);
        return Ok(());
    }
    let Input {
        family,
        entry,
        file,
        ext,
        cancel,
        ..
    } = input;
    match family {
        Category::Notation => notation(file, ext, cancel, out),
        Category::VcvRack => vcv_patch(entry, file, cancel, out),
        Category::Preset | Category::Multisample if ext == "pgm" => program(file, cancel, out),
        Category::Multisample if ext == "sf2" => soundfont(file, cancel, out),
        Category::Multisample
            if entry.size_bytes <= 4 << 20
                || matches!(ext, "multisample" | "dslibrary" | "xrni") =>
        {
            super::super::instruments::read(&entry.path, file, ext, cancel, out)
        }
        Category::Daw => project(file, ext, cancel, out),
        Category::AudioPatch => {
            let [nodes, links, sheets] = graph::patch_counts(file, ext, cancel)?;
            out.number(Field::Nodes, nodes);
            out.number(Field::Links, links);
            out.number(Field::Sheets, sheets);
            Ok(())
        }
        Category::Preset => preset(file, ext, cancel, out),
        Category::Wavetable => {
            let h = visual::WaveHeader::parse(&prefix(file, 12)?, entry.size_bytes)?;
            out.number(Field::Cycles, h.count);
            out.number(Field::CycleLength, h.width);
            out.number(Field::SampleDepth, h.size * 8);
            Ok(())
        }
        _ => Ok(()),
    }
}

fn program(file: &mut File, cancel: &AtomicBool, out: &mut Summary) -> Result<(), String> {
    match visual::program_info(&snapshot(file, 4 << 20)?, cancel)? {
        visual::ProgramInfo::Bank { pads, regions } => {
            out.number(Field::Instruments, 1);
            out.number(Field::Regions, regions);
            out.number(Field::Pads, pads);
        }
        visual::ProgramInfo::Midi { messages, channels } => {
            out.number(Field::Messages, messages);
            out.number(Field::Channels, channels);
        }
    }
    Ok(())
}

fn project(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    let tags = projects::inventory(file, ext, cancel)?;
    if let Some(bpm) = tags.bpm.filter(|bpm| *bpm > 0.) {
        out.measurement(Field::Tempo, bpm, bpm.to_string())
    }
    for (field, n) in [
        (Field::Tracks, tags.tracks),
        (Field::Clips, tags.clips),
        (Field::MissingMembers, tags.absent_members),
    ] {
        if let Some(n) = n {
            out.number(field, n)
        }
    }
    if let Some(v) = tags.signature {
        out.text(Field::Meter, v)
    }
    if let Some(rate) = tags.rate {
        out.number(Field::Rate, rate)
    }
    if let Some(bits) = tags.record_bits {
        out.number(Field::RecordingBits, bits)
    }
    if let Some(counts) = tags.arrangement {
        out.number(Field::Markers, counts.markers);
        out.number(Field::MediaRefs, counts.references);
        out.number(Field::PluginCount, counts.plugins);
        out.number(Field::Automation, counts.automation);
    }
    out.text(Field::SavedWith, tags.application);
    out.text(Field::Title, tags.title);
    out.text(Field::Creator, tags.creator);
    Ok(())
}

fn preset(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    let preset = visual::preset_info(&snapshot(file, 4 << 20)?, ext, cancel)?;
    out.text(Field::Instrument, preset.instrument);
    out.text(Field::SoundType, preset.category);
    out.text(Field::Genre, preset.style);
    out.text(Field::Vendor, preset.vendor);
    out.text(Field::PluginId, preset.class_id);
    out.text(Field::Author, preset.author);
    out.text(Field::Title, preset.title);
    if let Some(n) = preset.parameters {
        out.number(Field::Parameters, n)
    }
    if let Some(n) = preset.messages {
        out.number(Field::Messages, n)
    }
    Ok(())
}

fn notation(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    let score = clip_file_formats::inspection::notation::inventory(file, ext, cancel)?;
    out.text(Field::Title, score.title);
    out.text(Field::Composer, score.composer);
    out.text(Field::KeySignature, score.key);
    out.text(Field::Meter, score.meter);
    for (field, n) in [
        (Field::Parts, score.parts),
        (Field::NoteCount, score.notes),
        (Field::Measures, score.measures),
        (Field::Tracks, score.tracks),
    ] {
        if let Some(n) = n {
            out.number(field, n)
        }
    }
    if let Some(bounds) = score.range {
        out.pitch_range(bounds)
    }
    if let Some(bpm) = score.tempo {
        out.measurement(Field::Tempo, bpm, format!("{bpm:.1}"));
    }
    if let Some((degrees, cents)) = score.scale {
        out.number(Field::Degrees, degrees);
        out.measurement(Field::ScaleSpan, cents, format!("{cents:.2} cents"));
    }
    Ok(())
}

fn soundfont(file: &File, cancel: &AtomicBool, out: &mut Summary) -> Result<(), String> {
    let bank = little_clip_core::multisample::sf2::inventory(file, cancel)?;
    out.number(Field::Samples, bank.samples);
    out.number(Field::Instruments, bank.instruments);
    out.number(Field::Patches, bank.presets);
    if let Some(n) = bank.regions {
        out.number(Field::Regions, n)
    }
    if let Some((title, bank, program)) = bank.first {
        out.text(Field::Instrument, title);
        out.number(Field::BankNumber, bank);
        out.number(Field::MidiProgram, program);
    }
    Ok(())
}
