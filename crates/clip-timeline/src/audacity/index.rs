//! Convert Audacity's per-channel XML tracks into timeline tracks. An index
//! describes the media, and never dereferences paths or reads sample payloads.
use super::{AtomicBool, Element, Result, allegro, check};
use crate::{
    Anchor, Clip, ClipTempo, Curve, Id, Kind, Label, MAX_TIME, MAX_TRACKS, PanLaw, Point, Project,
    Shape, Track,
    timewarp::{Display, Interpolation, RatePoint, TimeWarp},
};
use std::collections::HashMap;

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub enum Block {
    Database(i64),
    Silence,
    /// A single filename, never an alias to a user-selected external file.
    Legacy(String),
    Missing,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub struct Part {
    pub frames: u64,
    pub block: Block,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub struct Source {
    pub frames: u64,
    pub rate: u32,
    pub channels: Vec<Vec<Part>>,
}

pub struct Index {
    pub project: Project,
    pub sources: HashMap<Source, Id>,
}

impl Element {
    fn number(&self, key: &str, fallback: f64) -> Result<f64> {
        self.attr(key).map_or(Ok(fallback), |s| {
            s.parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or_else(|| format!("Invalid {} {key}", self.tag))
        })
    }
    fn integer(&self, key: &str) -> Result<i64> {
        self.attr(key)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| format!("Invalid {} {key}", self.tag))
    }
    fn flag(&self, key: &str) -> bool {
        matches!(self.attr(key), Some("1" | "true" | "yes"))
    }
    fn color(&self) -> Option<[u8; 3]> {
        let s = self.attr("color")?.strip_prefix('#')?;
        if s.len() != 6 {
            return None;
        }
        let rgb = u32::from_str_radix(s, 16).ok()?.to_be_bytes();
        Some([rgb[1], rgb[2], rgb[3]])
    }
    fn rate(&self, default: u32) -> Result<u32> {
        let rate = self.number("rate", default.into())?.round();
        if !(1000.0..=768_000.).contains(&rate) {
            return Err("Invalid Audacity sample rate".into());
        }
        Ok(rate as u32)
    }
    fn children_of(&self, name: &str) -> Vec<&Self> {
        self.children()
            .iter()
            .filter(|c| c.tag.as_ref() == name)
            .collect()
    }
    fn regions(&self) -> Vec<&Self> {
        if self.named("sequence").next().is_some() {
            vec![self]
        } else {
            self.children_of("waveclip")
        }
    }
}

fn block_ref(b: &Element, frames: u64) -> Result<Block> {
    if b.attr("blockid").is_some() {
        return match b.integer("blockid")? {
            n if n > 0 => Ok(Block::Database(n)),
            n if n < 0 && n.unsigned_abs() == frames => Ok(Block::Silence),
            _ => Err("Broken Audacity silent block or block reference".into()),
        };
    }
    let Some(data) = b.children().first() else {
        return Ok(Block::Missing);
    };
    if data.tag.as_ref() == "silentblockfile" {
        return Ok(Block::Silence);
    }
    // Do not follow external PCM aliases, compressed imports or paths that
    // merely look like a block name. The legacy loader owns directory access.
    let name = data.attr("filename").unwrap_or("");
    if data.tag.as_ref() == "simpleblockfile"
        && name.len() <= 64
        && name.strip_suffix(".au").is_some_and(|s| {
            !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        Ok(Block::Legacy(name.to_owned()))
    } else {
        Ok(Block::Missing)
    }
}

fn sequence(node: &Element, rate: u32) -> Result<(u64, Vec<Part>)> {
    let seq = node
        .named("sequence")
        .next()
        .ok_or("Missing Audacity sequence")?;
    let frames = seq.integer("numsamples")?;
    if frames < 0 || frames as f64 > MAX_TIME * rate as f64 {
        return Err("Invalid Audacity sequence length".into());
    }
    let mut end = frames;
    let mut parts = Vec::new();
    for b in seq.children_of("waveblock").into_iter().rev() {
        let start = b.integer("start")?;
        if start < 0 || start >= end {
            return Err("Audacity block starts are out of sequence".into());
        }
        let count = (end - start) as u64;
        parts.push(Part {
            frames: count,
            block: block_ref(b, count)?,
        });
        end = start;
    }
    if end != 0 {
        return Err("Incomplete Audacity sample sequence".into());
    }
    parts.reverse();
    Ok((frames as u64, parts))
}

fn follows_tempo(node: &Element) -> bool {
    node.attr("clipStretchToMatchTempo").is_none() || node.flag("clipStretchToMatchTempo")
}

fn stretch(node: &Element, bpm: f64, v4: bool) -> Result<(ClipTempo, f64)> {
    // Audacity 3 always follows project tempo. A missing raw tempo (also
    // serialized as zero by 3.x) means no additional ratio on initial load.
    let raw = node.number("rawAudioTempo", 0.)?;
    let timing = ClipTempo {
        anchor: if !v4 || follows_tempo(node) {
            Anchor::Stretch
        } else {
            Anchor::Beat
        },
        source: (raw != 0.).then_some(raw),
        playback: node
            .attr("clipTempo")
            .map(|_| node.number("clipTempo", bpm))
            .transpose()?,
    };
    let ratio = node.number("clipStretchRatio", 1.)? * timing.factor(bpm);
    if !timing.valid() || !(0.125..=8.).contains(&ratio) {
        return Err("Unsupported Audacity stretch ratio or clip tempo".into());
    }
    Ok((timing, ratio))
}

fn envelope(node: &Element, ratio: f64) -> Result<Curve> {
    let mut points = Vec::new();
    for key in node.named("envelope").flat_map(|e| e.named("controlpoint")) {
        points.push(Point::new(
            key.number("t", 0.)? / ratio,
            key.number("val", 1.)? as f32,
        ));
    }
    Ok(Curve {
        shape: Shape::Log,
        points,
    })
}

fn time_track(node: &Element, cancel: &AtomicBool) -> Result<TimeWarp> {
    let mut display = Display::default();
    display.range_lower = node.number("rangelower", display.range_lower)?;
    display.range_upper = node.number("rangeupper", display.range_upper)?;
    display.log = node.flag("displaylog");
    if let Some(name) = node.attr("name") {
        display.name = name.into();
    }
    let interpolation = if node.attr("interpolatelog").is_none() || node.flag("interpolatelog") {
        Interpolation::Log
    } else {
        Interpolation::Linear
    };
    // Old projects stored normalized values and omitted both range attributes.
    let normalized = node.attr("rangelower").is_none() && node.attr("rangeupper").is_none();
    let mut points = Vec::new();
    for point in node.named("envelope").flat_map(|e| e.named("controlpoint")) {
        check(cancel)?;
        let value = point.number("val", 1.)?;
        let rate = if normalized {
            display.range_lower + value * (display.range_upper - display.range_lower)
        } else {
            value
        };
        points.push(RatePoint {
            time: point.number("t", 0.)?,
            rate,
        });
    }
    if normalized && points.is_empty() {
        points.push(RatePoint {
            time: 0.,
            rate: display.range_upper,
        });
    }
    TimeWarp::new(interpolation, &points)?.with_display(display)
}

fn track_config(id: Id, node: &Element) -> Result<Track> {
    let mut track = Track::new(id, Kind::Audio, node.attr("name").unwrap_or("Audio"));
    track.gain = node.number("gain", 1.)? as f32;
    track.pan = node.number("pan", 0.)? as f32;
    track.mute = node.flag("mute");
    track.solo = node.flag("solo");
    track.color = node.color();
    track.pan_law = PanLaw::Balance;
    Ok(track)
}

impl Source {
    fn audio(node: &Element, right: Option<&Element>, rate: u32) -> Result<Self> {
        let (frames, parts) = sequence(node, rate)?;
        let mut channels = vec![parts];
        if let Some(r) = right {
            check_pair(node, r, rate)?;
            let (n, parts) = sequence(r, rate)?;
            if n != frames {
                return Err("Audacity stereo channels have unequal lengths".into());
            }
            channels.push(parts);
        }
        Ok(Self {
            rate,
            frames,
            channels,
        })
    }

    fn timing(&self, node: &Element, ratio: f64) -> Result<(f64, f64, f64)> {
        let (frames, rate) = (self.frames, self.rate);
        let left = node.number("trimLeft", 0.)?;
        let right = node.number("trimRight", 0.)?;
        let duration = frames as f64 / rate as f64 * ratio - left - right;
        if left < 0. || right < 0. || duration < -1. / rate as f64 {
            return Err("Inconsistent Audacity trims".into());
        }
        let start = ((node.number("offset", 0.)? + left) * rate as f64).round() / rate as f64;
        Ok((start, duration, left / ratio))
    }
}

struct Reader<'a> {
    index: Index,
    v4: bool,
    cancel: &'a AtomicBool,
    groups: HashMap<i64, Id>,
}

impl Reader<'_> {
    fn labels(&mut self, node: &Element) -> Result<()> {
        let project = &mut self.index.project;
        if project.label_tracks.len() >= MAX_TRACKS {
            return Err("Too many Audacity label tracks".into());
        }
        let lane = project.add_label_track(node.attr("name").unwrap_or("Labels"));
        for l in node.named("label") {
            check(self.cancel)?;
            let start = l.number("t", 0.)?;
            let low = l.number("selLow", -1.)?;
            let high = l.number("selHigh", -1.)?;
            project.labels.push(Label {
                start,
                end: l.number("t1", start)?,
                title: l.attr("title").unwrap_or("").into(),
                lane: lane.clone(),
                band: [(low >= 0.).then_some(low), (high >= 0.).then_some(high)],
            });
        }
        Ok(())
    }

    fn clip(
        &mut self,
        node: &Element,
        right: Option<&Element>,
        rate: u32,
        name: &str,
        depth: usize,
    ) -> Result<Option<Clip>> {
        check(self.cancel)?;
        let audio = Source::audio(node, right, rate)?;
        let project = &mut self.index.project;
        let (tempo, ratio) = stretch(node, project.clock.bpm, self.v4)?;
        let (start, duration, offset) = audio.timing(node, ratio)?;
        let source_end = (audio.frames + 1) as f64 / rate as f64;
        if duration <= 0. {
            return Ok(None);
        }
        let source = *self
            .index
            .sources
            .entry(audio)
            .or_insert_with(|| project.allocate());
        let mut clip = Clip::new(
            project.allocate(),
            source,
            node.attr("name").unwrap_or(name),
            start,
            duration,
        );
        clip.offset = offset;
        clip.stretch = ratio;
        clip.tempo = tempo;
        clip.cents = node.number("centShift", 0.)?;
        clip.pitch_mode = if node.attr("pitchAndSpeedPreset") == Some("1") {
            crate::PitchMode::Voice
        } else {
            crate::PitchMode::Music
        };
        clip.color = node.color();
        clip.envelope = envelope(node, ratio)?;
        if node.attr("groupId").is_some() {
            let group = node.integer("groupId")?;
            if group >= 0 {
                clip.group = Some(
                    *self
                        .groups
                        .entry(group)
                        .or_insert_with(|| project.allocate()),
                );
            }
        }
        clip.cuts = self
            .read_cuts(node, right, rate, &clip, depth, source_end)?
            .into();
        Ok(Some(clip))
    }

    fn read_cuts(
        &mut self,
        node: &Element,
        right: Option<&Element>,
        rate: u32,
        parent: &Clip,
        depth: usize,
        source_end: f64,
    ) -> Result<Vec<crate::CutLine>> {
        let left = node.children_of("waveclip");
        let other = right.map(|r| r.children_of("waveclip")).unwrap_or_default();
        if right.is_some() && left.len() != other.len() {
            return Err("Audacity stereo channels have different hidden edits".into());
        }
        if depth >= crate::cuts::MAX_DEPTH && !left.is_empty() {
            return Err("Too many nested Audacity cuts".into());
        }
        let mut cuts = Vec::with_capacity(left.len());
        for (i, child) in left.into_iter().enumerate() {
            let at = child.number("offset", 0.)? / parent.stretch;
            if !(0.0..=source_end).contains(&at) {
                return Err("Cut outside the parent recording".into());
            }
            let region = self.clip(child, other.get(i).copied(), rate, &parent.name, depth + 1)?;
            if let Some(region) = region {
                cuts.push(crate::CutLine::new(at, parent.stretch, region));
            }
        }
        Ok(cuts)
    }

    fn audio(&mut self, node: &Element, partner: Option<&Element>) -> Result<()> {
        let p = &mut self.index.project;
        if p.tracks.len() >= MAX_TRACKS {
            return Err("Audacity project has too many tracks".into());
        }
        let rate = node.rate(p.rate)?;
        let mut track = track_config(p.allocate(), node)?;
        track.effects = crate::effects::Rack::import(
            super::EffectChain::read(node, if self.v4 { 4 } else { 3 }, &mut p.offline_effects)?,
            p.rate,
        );
        let regions = node.regions();
        let right = partner.map(Element::regions).unwrap_or_default();
        if let Some(r) = partner
            && (r.rate(rate)? != rate || regions.len() != right.len())
        {
            return Err(
                "Audacity stereo tracks are not aligned. Split to mono in Audacity first.".into(),
            );
        }
        for (i, left) in regions.into_iter().enumerate() {
            let r = right.get(i).copied();
            if let Some(clip) = self.clip(left, r, rate, &track.name, 0)? {
                track.clips.push(clip);
            }
        }
        if partner.is_some() && track.clips.iter().any(|c| !c.cuts.is_empty()) {
            // WaveClip::MakeStereo clears cut lines while combining the channels,
            // even on a project that Audacity itself saved.
            self.index.project.warn("Audacity may discard stereo cut lines on open. Keep a .lscdaw copy or extract the cuts to muted tracks before exporting.");
        }
        self.index.project.tracks.push(track);
        Ok(())
    }

    fn read(&mut self, root: &Element) -> Result<()> {
        let mut items = root.children().iter();
        while let Some(node) = items.next() {
            check(self.cancel)?;
            match node.tag.as_ref(){
                "wavetrack"=>{
                    let linked=matches!(node.attr("linked"),Some("1"|"2"|"3"));
                    let partner=if linked {Some(items.next().filter(|n|n.tag.as_ref()=="wavetrack")
                        .ok_or("Missing right channel of Audacity stereo pair")?)}else{None};
                    self.audio(node,partner)?;
                }
                "labeltrack"=>self.labels(node)?,
                "timetrack"=>self.read_time_track(node)?,
                "notetrack" => {
                    if let Err(error) = allegro::import(node, &mut self.index.project, self.cancel) {
                        check(self.cancel)?;
                        self.index.project.warn(format!("Audacity note track was skipped: {error}"));
                    }
                }
                "import"=>self.index.project.warn("This legacy project references external media. Save a self-contained copy in Audacity."),
                _=>(),
            }
        }
        Ok(())
    }

    fn read_time_track(&mut self, node: &Element) -> Result<()> {
        let project = &mut self.index.project;
        if project.time_warp.is_some() {
            project
                .warn("Audacity uses the first time track. Additional time tracks were skipped.");
            return Ok(());
        }
        project.time_warp = Some(time_track(node, self.cancel)?);
        if self.v4 {
            project.warn(
                "Time track recovered from this project. Audacity 4 removes time tracks on open.",
            );
        }
        Ok(())
    }
}

fn check_pair(left: &Element, right: &Element, rate: u32) -> Result<()> {
    if follows_tempo(left) != follows_tempo(right) {
        return Err("Audacity stereo regions have different tempo anchors".into());
    }
    let tolerance = 0.51 / rate as f64;
    for attr in [
        "offset",
        "trimLeft",
        "trimRight",
        "clipStretchRatio",
        "rawAudioTempo",
        "clipTempo",
        "centShift",
        "pitchAndSpeedPreset",
    ] {
        if (left.number(attr, 0.)? - right.number(attr, 0.)?).abs() > tolerance {
            return Err(
                "Audacity stereo regions are misaligned. Split to mono in Audacity first.".into(),
            );
        }
    }
    Ok(())
}

fn metadata(root: &Element, project: &mut Project) {
    for tag in root.named("tags").flat_map(|tags| tags.named("tag")) {
        if let (Some(key), Some(value)) = (tag.attr("name"), tag.attr("value")) {
            project.tags.insert(key.to_owned(), value.to_owned());
        }
    }
    if let Some(name) = project.tags.get("TITLE").filter(|s| !s.is_empty()) {
        project.title.clone_from(name);
    }
}

/// Build a shared-media arrangement without fetching any actual audio.
pub fn index(root: &Element, title: &str, cancel: &AtomicBool) -> Result<Index> {
    let mut project = Project::new(title, root.rate(44100)?);
    project.clock.bpm = root.number("time_signature_tempo", 120.)?;
    project.clock.meter = [
        root.number("time_signature_upper", 4.)? as u8,
        root.number("time_signature_lower", 4.)? as u8,
    ];
    metadata(root, &mut project);
    let v4 = root.attr("version").is_some_and(|s| s.starts_with("2."))
        || root
            .attr("audacityversion")
            .is_some_and(|s| s.starts_with("4."));
    project.master_effects = crate::effects::Rack::import(
        super::EffectChain::read(root, if v4 { 4 } else { 3 }, &mut project.offline_effects)?,
        project.rate,
    );
    let mut reader = Reader {
        index: Index {
            project,
            sources: HashMap::new(),
        },
        v4,
        cancel,
        groups: HashMap::new(),
    };
    reader.read(root)?;
    if !reader.index.project.offline_effects.is_empty() {
        reader.index.project.warn(
            "Unrecognized Audacity effects are offline. The source project keeps their settings.",
        );
    }
    reader.index.project.validate()?;
    Ok(reader.index)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read(xml: &str) -> Result<Index> {
        index(
            &super::super::legacy(xml.as_bytes(), &false.into())?,
            "Test",
            &false.into(),
        )
    }

    #[test]
    fn malformed_allegro_does_not_discard_audio_tracks() {
        let xml = r#"<project rate="44100">
            <notetrack data="T0 -tempor:invalid"/>
            <wavetrack name="Audio">
                <sequence numsamples="16">
                    <waveblock start="0"><silentblockfile len="16"/></waveblock>
                </sequence>
            </wavetrack>
        </project>"#;
        let index = read(xml).unwrap();
        assert_eq!(index.project.tracks.len(), 1);
        assert_eq!(index.project.tracks[0].name, "Audio");
        assert_eq!(index.sources.len(), 1);
        assert!(
            index
                .project
                .warnings
                .iter()
                .any(|warning| warning.contains("note track was skipped"))
        );
    }

    #[test]
    fn stretched_trims_and_nested_cut_lines() {
        let xml = r#"<project rate="48000" version="2.0.0" time_signature_tempo="120">
        <wavetrack rate="44100" gain="0.8" pan="-0.3" mute="1">
        <waveclip offset="-0.5" trimLeft="0.25" trimRight="0.5" rawAudioTempo="100" clipTempo="50" centShift="-31">
        <sequence numsamples="44100"><waveblock start="0" blockid="17"/></sequence>
        <waveclip offset="1"><sequence numsamples="88200"><waveblock start="0" blockid="18"/></sequence></waveclip>
        <envelope><controlpoint t="0.6" val="0.25"/><controlpoint t="1.2" val="1"/></envelope>
        </waveclip></wavetrack>
        <labeltrack name="Verse"><label t="0.4" t1="0.7" title="Mark"/></labeltrack>
        </project>"#;
        let i = read(xml).unwrap();
        let p = i.project;
        assert_eq!(p.start(), -0.25);
        assert_eq!(p.end(), 1.);
        assert_eq!(p.tracks[0].clips.len(), 1);
        assert!(p.tracks[0].mute);
        assert_eq!(p.tracks[0].pan, -0.3);
        let c = &p.tracks[0].clips[0];
        assert_eq!(c.source_time(0.), 0.25);
        assert_eq!(c.cents, -31.);
        assert_eq!(c.envelope.at(0.45, 0.), 0.5);
        assert_eq!(p.lane_name(&p.labels[0].lane), "Verse");
        assert_eq!(p.labels[0].end, 0.7);
        assert_eq!(i.sources.keys().next().unwrap().rate, 44100);
        assert!(p.warnings.is_empty());
        assert_eq!(i.sources.len(), 2);
        assert_eq!(c.cuts.len(), 1);
        assert_eq!(c.cuts[0].at, 0.5);
        assert_eq!(c.timeline_time(c.cuts[0].at), 0.5);
        assert_eq!(c.cuts[0].duration(c), 2.);
    }

    #[test]
    fn silent_ranges_and_missing_stereo_partner() {
        let xml = r#"<project><wavetrack><waveclip><sequence numsamples="2"><waveblock start="0" blockid="-2"/></sequence></waveclip></wavetrack></project>"#;
        let i = read(xml).unwrap();
        assert_eq!(
            i.sources.keys().next().unwrap().channels[0][0].block,
            Block::Silence
        );
        assert!(read(&xml.replace("-2", "-1")).is_err());
        assert!(read(&xml.replace("<wavetrack>", r#"<wavetrack linked="3">"#)).is_err());
        assert!(read(&xml.replace("<waveclip>", r#"<waveclip offset="NaN">"#)).is_err());
    }

    #[test]
    fn imports_time_track_curve_display_and_legacy_normalization() {
        let xml = r#"<project audacityversion="4.0.2"><timetrack name="Tape speed"
            rangelower="0.5" rangeupper="3" displaylog="1" interpolatelog="0">
            <envelope><controlpoint t="-1" val="0.5"/><controlpoint t="1" val="1.5"/></envelope>
            </timetrack></project>"#;
        let index = read(xml).unwrap();
        let warp = index.project.time_warp.unwrap();
        assert_eq!(warp.interpolation(), Interpolation::Linear);
        assert_eq!(warp.display().name, "Tape speed");
        assert_eq!(warp.display().range_upper, 3.);
        assert!(warp.display().log);
        assert_eq!(warp.rate_at(0.), 1.);
        assert!(index.project.warnings[0].contains("Audacity 4"));

        let legacy = r#"<project><timetrack><envelope><controlpoint t="0" val="0"/>
            <controlpoint t="1" val="1"/></envelope></timetrack></project>"#;
        let warp = read(legacy).unwrap().project.time_warp.unwrap();
        assert_eq!(warp.interpolation(), Interpolation::Log);
        assert_eq!(warp.points()[0].rate, 0.2);
        assert_eq!(warp.points()[1].rate, 2.);
        let empty = read("<project><timetrack><envelope/></timetrack></project>").unwrap();
        assert_eq!(empty.project.time_warp.unwrap().rate_at(0.), 2.);
    }
}
