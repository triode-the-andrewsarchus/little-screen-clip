//! Extract measurements from the same bounded, passive inputs as the signal viewers.
mod bus;
mod network;
mod sdr;
use super::*;
use little_clip_core::engineering::{
    analysis::session_timeline, flowgraph, jls, logic, logic_preview, pulses, radio, scope, tags,
    touchstone, waveforms,
};
use std::io::BufReader;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let path = &input.entry.path;

    match input.family {
        Category::CanCapture => return bus::read(input, out),
        Category::PacketCapture => return network::read(input, out),
        Category::IqCapture => return sdr::read(input, out),
        Category::Flowgraph => graph(
            out,
            flowgraph::read(
                input.file.try_clone().map_err(|e| e.to_string())?,
                input.cancel,
            )?,
        ),
        Category::RfSweep => sweep(
            out,
            touchstone::summary(input.file, path, 1024, input.cancel).map_err(|e| e.to_string())?,
        ),
        Category::PulseSignals => signal_bank(
            out,
            pulses::Capture::preview_file(input.file, input.cancel)?,
        ),
        Category::RadioProgramming => plan(out, radio::read_file(path, input.file, input.cancel)?),
        Category::TagCapture | Category::OneWire => tag(
            out,
            tags::preview(path, BufReader::new(input.file), input.cancel)
                .map_err(|e| e.to_string())?,
        ),
        _ => return instruments(input, out),
    }
    Ok(())
}

fn instruments(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let path = &input.entry.path;
    let file = || input.file.try_clone().map_err(|e| e.to_string());
    match input.family {
        Category::AnalysisSession => {
            let bytes = snapshot(input.file, session_timeline::MAX_BYTES)?;
            let t = session_timeline::Timeline::parse(&bytes, input.cancel)?;
            duration(out, t.span.end - t.span.start);
            out.number(Field::Sources, t.recordings.len());
            out.number(Field::Equations, t.equations);
        }
        Category::Oscilloscope => {
            let c = scope::Capture::open(file()?)?;
            analog(out, c.model(), c.channels(), c.triggered_segments());
        }
        Category::PowerRecording => {
            let c = jls::Capture::open(file()?)?;
            analog(out, c.model(), c.channels(), false);
        }
        Category::LogicCapture => {
            let c = logic::Capture::open(file()?, path)?;
            out.text(Field::MediaFormat, logic_preview::label(path));
            out.number(Field::Channels, c.lanes().len());
            out.text(
                Field::ChannelNames,
                list(c.lanes().iter().map(|l| l.name.as_str())),
            );
            rates(out, c.lanes().iter().filter_map(|l| l.sample_rate));
            if c.refine(input.cancel)? {
                let mut start = f64::INFINITY;
                let mut end = f64::NEG_INFINITY;
                for range in (0..c.lanes().len()).filter_map(|i| c.time_bounds(i)) {
                    start = start.min(range.start);
                    end = end.max(range.end);
                }
                duration(out, end - start);
            }
        }
        _ => {}
    }
    Ok(())
}

fn duration(out: &mut Summary, seconds: f64) {
    if seconds >= 0.0 {
        out.measurement(
            Field::Duration,
            seconds,
            waveforms::display_value(seconds, "s"),
        );
    }
}

fn frequency(out: &mut Summary, key: Field, hz: f64) {
    out.measurement(key, hz, waveforms::display_value(hz, "Hz"));
}

fn rates(out: &mut Summary, rates: impl Iterator<Item = f64>) {
    if let Some(rate) = rates.filter(|v| v.is_finite() && *v > 0.0).reduce(f64::max) {
        out.measurement(Field::Rate, rate, waveforms::display_value(rate, "S/s"));
    }
}

fn analog(out: &mut Summary, device: &str, channels: &[scope::Channel], segments: bool) {
    out.text(Field::Hardware, device);
    if segments {
        out.number(Field::Segments, channels.len());
    } else {
        out.number(Field::Channels, channels.len());
    }
    out.text(
        Field::ChannelNames,
        list(channels.iter().map(|l| l.name.as_str())),
    );
    out.text(Field::Units, list(channels.iter().map(|c| c.unit.as_str())));
    if let Some(n) = channels
        .iter()
        .try_fold(0u64, |n, c| n.checked_add(c.sample_count))
    {
        out.number(Field::Samples, n);
    }
    let time = waveforms::time_span(channels);
    duration(out, time.end - time.start);
    rates(out, channels.iter().map(|c| 1. / c.interval_seconds));
}

fn graph(out: &mut Summary, g: flowgraph::Graph) {
    out.text(Field::MediaFormat, g.format.label());
    out.text(Field::Title, &g.title);
    if let Some(version) = &g.version {
        out.text(Field::Version, version);
    }
    out.number(Field::Blocks, g.blocks.len() + g.skipped_blocks);
    out.number(Field::Links, g.connections.len() + g.skipped_connections);
    // The rate may be an arbitrary expression. Only accept numeric literals.
    rates(
        out,
        g.sample_rate()
            .and_then(|s| s.trim().parse().ok())
            .into_iter(),
    );
}

fn sweep(out: &mut Summary, s: touchstone::Summary) {
    out.text(Field::MediaFormat, s.metadata.parameter.label());
    out.text(Field::Version, s.metadata.version.label());
    out.number(Field::Ports, s.metadata.ports);
    if s.complete {
        out.number(Field::Points, s.points.len());
        if let (Some(a), Some(b)) = (s.points.first(), s.points.last()) {
            frequency(out, Field::LowHz, a.frequency_hz);
            frequency(out, Field::HighHz, b.frequency_hz);
            frequency(out, Field::Bandwidth, b.frequency_hz - a.frequency_hz);
        }
    } else if let Some(n) = s.metadata.declared_points {
        out.number(Field::Points, n);
    }
}

fn signal_bank(out: &mut Summary, c: pulses::Capture) {
    out.text(Field::MediaFormat, c.format.title());
    out.text(Field::Hardware, "Flipper Zero");
    if !c.complete {
        return;
    }
    out.number(Field::Signals, c.signals.len());
    out.text(
        Field::Protocol,
        list(c.signals.iter().filter_map(|s| s.protocol.as_deref())),
    );
    if let Some(hz) = c.signals.first().and_then(|s| s.carrier_hz)
        && c.signals.iter().all(|s| s.carrier_hz == Some(hz))
    {
        frequency(out, Field::Frequency, hz as f64);
    }
    if c.signals.iter().all(|s| !s.pulses.is_empty()) {
        out.number(
            Field::Pulses,
            c.signals.iter().map(|s| s.pulses.len()).sum::<usize>(),
        );
        duration(
            out,
            c.signals.iter().map(|s| s.duration_us()).sum::<u64>() as f64 / 1e6,
        );
    }
}

fn plan(out: &mut Summary, p: radio::Plan) {
    out.text(Field::MediaFormat, p.format.title());
    if let Some(model) = p.model {
        out.text(Field::Hardware, model);
    }
    if !p.records.is_empty() {
        out.number(Field::CloneRecords, p.records.len());
    }
    if !p.channels.is_empty() {
        out.number(Field::Channels, p.channels.len());
        out.text(
            Field::Protocol,
            list(p.channels.iter().map(|c| c.mode.as_str())),
        );
        let frequencies = p.channels.iter().map(|c| c.receive_hz);
        if let (Some(min), Some(max)) = (frequencies.clone().min(), frequencies.max()) {
            frequency(out, Field::LowHz, min as f64);
            frequency(out, Field::HighHz, max as f64);
        }
    }
}

fn tag(out: &mut Summary, doc: tags::Document) {
    out.text(Field::MediaFormat, doc.format().title());
    match doc {
        tags::Document::Memory(m) => {
            out.text(Field::Protocol, &m.protocol);
            if let Some(v) = m.version {
                out.text(Field::Version, v.to_string());
            }
            out.number(Field::Rows, m.rows.len());
            out.number(Field::KnownBytes, m.coverage()[0]);
        }
        tags::Document::Trace(t) if t.complete => out.number(Field::Frames, t.frames.len()),
        tags::Document::Signal(s) if s.complete => out.number(Field::Samples, s.samples.len()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keep_trigger_segments_separate_and_count_stored_samples() {
        let channels = [0., 0.5].map(|start_seconds| scope::Channel {
            name: "A".into(),
            unit: "V".into(),
            sample_count: 100,
            start_seconds,
            interval_seconds: 0.001,
        });
        let mut out = Summary::default();
        analog(&mut out, "Scope", &channels, true);
        assert_eq!(out.count(Field::Channels), None);
        assert_eq!(out.count(Field::Segments), Some(2));
        assert_eq!(out.count(Field::Samples), Some(200));
        assert_eq!(out.cell(Field::Units), "V");
        assert_eq!(
            out.cell(Field::Duration),
            waveforms::display_value(0.6, "s")
        );
    }
}
