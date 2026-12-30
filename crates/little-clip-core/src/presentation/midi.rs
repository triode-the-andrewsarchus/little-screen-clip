//! MIDI file parsing, note event extraction, and software synthesis.
//!
//! Parses Standard MIDI Files (`.mid`), extracts polyphonic note sequences with timing,
//! pitch, velocity, and program instrumentation, and provides a built-in multi-timbral
//! software synthesizer generating 44.1kHz 16-bit PCM WAV audio.

use midly::{MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};
use std::collections::HashMap;
use std::path::Path;

fn clean_midi_text(bytes: &[u8], max_chars: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let cleaned: String = text
        .trim()
        .chars()
        .filter(|ch| !ch.is_control() || *ch == ' ')
        .take(max_chars)
        .collect();
    cleaned.trim().to_owned()
}

const MIDI_SYNTH_SAMPLE_RATE: u32 = 44_100;
const MAX_MIDI_SYNTH_SAMPLES: usize = 32 * 1024 * 1024;

/// An individual parsed MIDI note event.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MidiNote {
    /// Zero-based track index where the note was defined.
    pub track: usize,
    /// MIDI channel (0..15; channel 9 is GM percussion).
    pub channel: u8,
    /// General MIDI program / instrument patch (0..127).
    #[serde(default)]
    pub program: u8,
    /// MIDI note key number (0..127; 60 = Middle C / C4).
    pub key: u8,
    /// Note strike velocity (1..127).
    pub velocity: u8,
    /// Absolute start timestamp in seconds.
    pub start_sec: f32,
    /// Note duration in seconds.
    pub duration_sec: f32,
}

const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

fn pitch_class(key: u8) -> &'static str {
    NOTE_NAMES[usize::from(key % 12)]
}

fn scientific_octave(key: u8) -> i32 {
    i32::from(key / 12) - 1
}

/// Scientific pitch name for a MIDI key, including its octave.
pub fn midi_note_name(key: u8) -> String {
    format!("{}{}", pitch_class(key), scientific_octave(key))
}

impl MidiNote {
    /// Returns the pitch class name without octave (e.g. "C", "F#").
    pub fn note_name(&self) -> &'static str {
        pitch_class(self.key)
    }

    /// Returns the scientific octave number (e.g. 4 for Middle C).
    pub fn octave(&self) -> i32 {
        scientific_octave(self.key)
    }

    /// Returns the full scientific note name with octave (e.g. "C4", "A#3").
    pub fn full_name(&self) -> String {
        midi_note_name(self.key)
    }

    /// Computes the fundamental frequency in Hertz (based on A4 = 440 Hz equal temperament).
    pub fn frequency(&self) -> f32 {
        440.0 * 2.0_f32.powf((self.key as f32 - 69.0) / 12.0)
    }
}

/// Supplementary MIDI meta-event metadata extracted from Standard MIDI Files.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MidiMetadata {
    /// Copyright notice meta-event (0x02), if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copyright: Option<String>,
    /// Chronological tempo events as `(time_sec, bpm)` pairs (capped at 256).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tempo_changes: Vec<(f32, f32)>,
    /// Chronological time signature events as `(time_sec, numerator, denominator)` (capped at 64).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub time_signatures: Vec<(f32, u8, u8)>,
    /// Chronological lyric meta-events as `(time_sec, text)` pairs (capped at 512).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lyrics: Vec<(f32, String)>,
}

/// Parsed MIDI score containing metadata, track names, and note sequences.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MidiData {
    /// Score title or filename.
    pub title: String,
    /// Total number of tracks.
    pub track_count: usize,
    /// Names of individual tracks if declared in MIDI meta events.
    #[serde(default)]
    pub track_names: Vec<String>,
    /// Total number of note events across all tracks.
    pub total_notes: usize,
    /// Estimated total duration of the score in seconds.
    pub duration_sec: f32,
    /// Initial tempo in beats per minute (BPM).
    pub bpm: f32,
    /// Lowest MIDI note key present in the score.
    pub min_key: u8,
    /// Highest MIDI note key present in the score.
    pub max_key: u8,
    /// Chronologically ordered list of all parsed notes.
    pub notes: Vec<MidiNote>,
    /// Copyright, tempo changes, time signatures, and lyrics from meta-events.
    #[serde(default)]
    pub metadata: MidiMetadata,
}

/// Internal instrument class used for software sound synthesis.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum InstrumentType {
    Drums,
    Bass,
    Piano,
    StringsPad,
    Organ,
    GuitarPluck,
    LeadBrass,
}

impl MidiData {
    /// Reads and parses a MIDI file from disk.
    pub fn parse_file<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        let bytes = crate::kernel_interface::read_content_bounded(path.as_ref(), 32 * 1024 * 1024)
            .map_err(|e| format!("Failed to read MIDI file: {}", e))?;
        let title = path
            .as_ref()
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("MIDI")
            .to_string();
        Self::parse_bytes(&bytes, title)
    }

    /// Parses raw Standard MIDI File (`.mid`) byte payload.
    pub fn parse_bytes(bytes: &[u8], default_title: String) -> Result<Self, String> {
        let smf = Smf::parse(bytes).map_err(|e| format!("Failed to parse MIDI: {}", e))?;

        let mut tempo_events: Vec<(u64, f64)> = Vec::new();
        let mut raw_time_sigs: Vec<(u64, u8, u8)> = Vec::new();
        let mut raw_lyrics: Vec<(u64, String)> = Vec::new();
        let mut copyright: Option<String> = None;
        let mut title = default_title;

        let mut track_names: Vec<String> = Vec::with_capacity(smf.tracks.len());

        // First pass: look for tempo, track names, copyright, time signatures, and lyrics in meta events
        for (t_idx, track) in smf.tracks.iter().enumerate() {
            let mut t_name = String::new();
            let mut current_tick: u64 = 0;
            for event in track {
                current_tick += event.delta.as_int() as u64;
                if let TrackEventKind::Meta(meta) = event.kind {
                    match meta {
                        MetaMessage::Tempo(us) => {
                            let us_val = us.as_int();
                            if us_val > 0 {
                                tempo_events.push((current_tick, us_val as f64));
                            }
                        }
                        MetaMessage::Copyright(text_bytes) if copyright.is_none() => {
                            let cleaned = clean_midi_text(text_bytes, 256);
                            if !cleaned.is_empty() {
                                copyright = Some(cleaned);
                            }
                        }
                        MetaMessage::TimeSignature(num, den_pow, _, _)
                            if raw_time_sigs.len() < 64 =>
                        {
                            let den = 1u8.checked_shl(u32::from(den_pow)).unwrap_or(4);
                            raw_time_sigs.push((current_tick, num, den));
                        }
                        MetaMessage::Lyric(lyric_bytes) if raw_lyrics.len() < 512 => {
                            let cleaned = clean_midi_text(lyric_bytes, 128);
                            if !cleaned.is_empty() {
                                raw_lyrics.push((current_tick, cleaned));
                            }
                        }
                        MetaMessage::TrackName(name_bytes) => {
                            let cleaned = clean_midi_text(name_bytes, 128);
                            if !cleaned.is_empty() {
                                if t_name.is_empty() {
                                    t_name = cleaned.clone();
                                }
                                if title == "MIDI" {
                                    title = cleaned;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            if t_name.is_empty() {
                t_name = format!("Track {}", t_idx + 1);
            }
            track_names.push(t_name);
        }

        tempo_events.sort_by_key(|&(tick, _)| tick);
        let initial_tempo_us_per_beat =
            tempo_events.first().map(|&(_, us)| us).unwrap_or(500_000.0); // 120 BPM default
        let bpm = (60_000_000.0 / initial_tempo_us_per_beat) as f32;

        // Tempo events apply only to metrical divisions. SMPTE is a fixed
        // rate even when the file includes a tempo for notation.
        let seconds_per_tick = match smf.header.timing {
            Timing::Metrical(tpb) => 0.5 / f64::from(tpb.as_int()).max(1.0),
            Timing::Timecode(fps, sub) => {
                tempo_events.clear();
                1.0 / (f64::from(fps.as_f32()) * f64::from(sub)).max(1.0)
            }
        };
        let mut tempo_segments = vec![(0, 0.0, seconds_per_tick)];
        for &(tick, us_per_beat) in &tempo_events {
            let sec_per_tick = seconds_per_tick * us_per_beat / 500_000.0;
            let &(last_tick, last_sec, last_spt) =
                tempo_segments.last().expect("tempo map is non-empty");
            if tick == last_tick {
                tempo_segments.last_mut().expect("tempo map is non-empty").2 = sec_per_tick;
            } else {
                let next_sec = last_sec + (tick - last_tick) as f64 * last_spt;
                tempo_segments.push((tick, next_sec, sec_per_tick));
            }
        }
        let tick_to_sec = |tick: u64| -> f32 {
            let idx = tempo_segments
                .partition_point(|&(seg_tick, _, _)| seg_tick <= tick)
                .saturating_sub(1);
            let (seg_tick, seg_sec, seg_spt) = tempo_segments[idx];
            (seg_sec + (tick - seg_tick) as f64 * seg_spt) as f32
        };
        let tempo_changes: Vec<(f32, f32)> = tempo_events
            .iter()
            .take(256)
            .map(|&(tick, us)| (tick_to_sec(tick), (60_000_000.0 / us) as f32))
            .collect();
        raw_time_sigs.sort_by_key(|&(tick, _, _)| tick);
        let time_signatures: Vec<(f32, u8, u8)> = raw_time_sigs
            .into_iter()
            .map(|(tick, num, den)| (tick_to_sec(tick), num, den))
            .collect();
        raw_lyrics.sort_by_key(|&(tick, _)| tick);
        let lyrics: Vec<(f32, String)> = raw_lyrics
            .into_iter()
            .map(|(tick, text)| (tick_to_sec(tick), text))
            .collect();

        let mut all_notes: Vec<MidiNote> = Vec::new();
        let mut max_end_sec: f32 = 0.0;
        let mut min_k: u8 = 127;
        let mut max_k: u8 = 0;

        for (t_idx, track) in smf.tracks.iter().enumerate() {
            let mut current_tick: u64 = 0;
            // active note map: (channel, key) -> (start_sec, velocity, program)
            let mut active_notes: HashMap<(u8, u8), (f32, u8, u8)> = HashMap::new();
            let mut channel_programs: HashMap<u8, u8> = HashMap::new();

            for event in track {
                current_tick += event.delta.as_int() as u64;
                let current_sec = tick_to_sec(current_tick);

                if let TrackEventKind::Midi { channel, message } = event.kind {
                    let ch = channel.as_int();
                    match message {
                        MidiMessage::ProgramChange { program } => {
                            channel_programs.insert(ch, program.as_int());
                        }
                        MidiMessage::NoteOn { key, vel } => {
                            let k = key.as_int();
                            let v = vel.as_int();
                            let prog = *channel_programs.get(&ch).unwrap_or(&0);
                            if v > 0 {
                                // Note on
                                active_notes.insert((ch, k), (current_sec, v, prog));
                            } else if let Some((start_sec, old_vel, note_prog)) =
                                active_notes.remove(&(ch, k))
                            {
                                // Note on with 0 velocity is Note off
                                let dur = (current_sec - start_sec).max(0.05);
                                if k < min_k {
                                    min_k = k;
                                }
                                if k > max_k {
                                    max_k = k;
                                }
                                if start_sec + dur > max_end_sec {
                                    max_end_sec = start_sec + dur;
                                }
                                all_notes.push(MidiNote {
                                    track: t_idx,
                                    channel: ch,
                                    program: note_prog,
                                    key: k,
                                    velocity: old_vel,
                                    start_sec,
                                    duration_sec: dur,
                                });
                            }
                        }
                        MidiMessage::NoteOff { key, .. } => {
                            let k = key.as_int();
                            if let Some((start_sec, old_vel, note_prog)) =
                                active_notes.remove(&(ch, k))
                            {
                                let dur = (current_sec - start_sec).max(0.05);
                                if k < min_k {
                                    min_k = k;
                                }
                                if k > max_k {
                                    max_k = k;
                                }
                                if start_sec + dur > max_end_sec {
                                    max_end_sec = start_sec + dur;
                                }
                                all_notes.push(MidiNote {
                                    track: t_idx,
                                    channel: ch,
                                    program: note_prog,
                                    key: k,
                                    velocity: old_vel,
                                    start_sec,
                                    duration_sec: dur,
                                });
                            }
                        }
                        _ => {}
                    }
                }
            }

            // Flush remaining active notes
            let end_sec = tick_to_sec(current_tick);
            for ((ch, k), (start_sec, v, note_prog)) in active_notes {
                let dur = (end_sec - start_sec).max(0.1);
                if k < min_k {
                    min_k = k;
                }
                if k > max_k {
                    max_k = k;
                }
                if start_sec + dur > max_end_sec {
                    max_end_sec = start_sec + dur;
                }
                all_notes.push(MidiNote {
                    track: t_idx,
                    channel: ch,
                    program: note_prog,
                    key: k,
                    velocity: v,
                    start_sec,
                    duration_sec: dur,
                });
            }
        }

        all_notes.sort_by(|a, b| {
            a.start_sec
                .partial_cmp(&b.start_sec)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        if min_k > max_k {
            min_k = 48; // C3
            max_k = 72; // C5
        }

        // If Type 0 (single track in SMF) but notes span multiple distinct channels, split into virtual tracks per channel
        if smf.tracks.len() <= 1 {
            let mut unique_channels: Vec<u8> = all_notes.iter().map(|n| n.channel).collect();
            unique_channels.sort_unstable();
            unique_channels.dedup();
            if unique_channels.len() > 1 {
                let mut new_track_names = Vec::new();
                for &ch in &unique_channels {
                    let first_note = all_notes.iter().find(|n| n.channel == ch);
                    let prog = first_note.map(|n| n.program).unwrap_or(0);
                    let name = if ch == 9 {
                        "Drums (Ch 10)".to_string()
                    } else {
                        format!("Channel {} (Patch {})", ch + 1, prog)
                    };
                    new_track_names.push(name);
                }
                for note in &mut all_notes {
                    if let Some(pos) = unique_channels.iter().position(|&c| c == note.channel) {
                        note.track = pos;
                    }
                }
                track_names = new_track_names;
            }
        }

        let track_count = track_names.len().max(smf.tracks.len());

        Ok(Self {
            title,
            track_count,
            track_names,
            total_notes: all_notes.len(),
            duration_sec: max_end_sec.max(1.0),
            bpm: if bpm > 20.0 && bpm < 400.0 {
                bpm
            } else {
                120.0
            },
            min_key: min_k,
            max_key: max_k,
            notes: all_notes,
            metadata: MidiMetadata {
                copyright,
                tempo_changes,
                time_signatures,
                lyrics,
            },
        })
    }

    /// Heuristically classifies note instrument type based on track channel, program patch, and track name.
    fn resolve_instrument(&self, note: &MidiNote) -> InstrumentType {
        // Channel 9 is standard General MIDI Percussion (0-indexed)
        if note.channel == 9 {
            return InstrumentType::Drums;
        }

        let track_name = self
            .track_names
            .get(note.track)
            .map(|s| s.as_str())
            .unwrap_or("");
        let lower = track_name.to_lowercase();
        if lower.contains("drum")
            || lower.contains("perc")
            || lower.contains("kit")
            || lower.contains("beat")
        {
            return InstrumentType::Drums;
        }
        if note.program >= 112 && note.program <= 119 {
            return InstrumentType::Drums;
        }
        if (note.program >= 32 && note.program <= 39) || lower.contains("bass") {
            return InstrumentType::Bass;
        }
        if (note.program >= 16 && note.program <= 23) || lower.contains("organ") {
            return InstrumentType::Organ;
        }
        if (note.program >= 40 && note.program <= 55)
            || (note.program >= 88 && note.program <= 95)
            || lower.contains("string")
            || lower.contains("pad")
            || lower.contains("viol")
            || lower.contains("cello")
            || lower.contains("orchestra")
        {
            return InstrumentType::StringsPad;
        }
        if (note.program >= 56 && note.program <= 87)
            || lower.contains("lead")
            || lower.contains("brass")
            || lower.contains("horn")
            || lower.contains("synth")
            || lower.contains("solo")
        {
            return InstrumentType::LeadBrass;
        }
        if (note.program >= 24 && note.program <= 31)
            || lower.contains("guitar")
            || lower.contains("pluck")
        {
            return InstrumentType::GuitarPluck;
        }

        // Multi-track fallback when file doesn't set explicit programs
        if self.track_count > 1 && note.program == 0 {
            match note.track % 6 {
                0 => InstrumentType::Piano,
                1 => InstrumentType::Bass,
                2 => InstrumentType::StringsPad,
                3 => InstrumentType::LeadBrass,
                4 => InstrumentType::GuitarPluck,
                _ => InstrumentType::Organ,
            }
        } else {
            InstrumentType::Piano
        }
    }

    /// Extracts a time slice of MIDI notes between `start_sec` and `end_sec`.
    ///
    /// If `solo_track` is specified, only notes from that track are retained and
    /// remapped to a single track. Note timings are re-anchored to `start_sec` = 0.0
    /// and clamped to the slice boundary.
    pub fn slice(&self, start_sec: f32, end_sec: f32, solo_track: Option<usize>) -> Self {
        let s = start_sec.min(end_sec).max(0.0);
        let e = start_sec.max(end_sec);
        let duration = (e - s).max(0.05);

        let mut sliced_notes = Vec::new();
        let mut min_k: u8 = 127;
        let mut max_k: u8 = 0;

        for note in &self.notes {
            if solo_track.is_some_and(|st| note.track != st) {
                continue;
            }

            let note_end = note.start_sec + note.duration_sec;
            if note_end <= s || note.start_sec >= e {
                continue;
            }

            let new_start = (note.start_sec - s).max(0.0);
            let new_end = (note_end - s).min(duration);
            let new_dur = (new_end - new_start).max(0.02);

            let new_track = if solo_track.is_some() { 0 } else { note.track };

            if note.key < min_k {
                min_k = note.key;
            }
            if note.key > max_k {
                max_k = note.key;
            }

            sliced_notes.push(MidiNote {
                track: new_track,
                channel: note.channel,
                program: note.program,
                key: note.key,
                velocity: note.velocity,
                start_sec: new_start,
                duration_sec: new_dur,
            });
        }

        sliced_notes.sort_by(|a, b| {
            a.start_sec
                .partial_cmp(&b.start_sec)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        if min_k > max_k {
            min_k = self.min_key;
            max_k = self.max_key;
        }

        let (track_count, track_names, title) = if let Some(st) = solo_track {
            let tname = self
                .track_names
                .get(st)
                .cloned()
                .unwrap_or_else(|| format!("Track {}", st + 1));
            (
                1,
                vec![tname.clone()],
                format!("{}_{}_slice", self.title, tname),
            )
        } else {
            (
                self.track_count,
                self.track_names.clone(),
                format!("{}_slice", self.title),
            )
        };

        Self {
            title,
            track_count,
            track_names,
            total_notes: sliced_notes.len(),
            duration_sec: duration,
            bpm: self.bpm,
            min_key: min_k,
            max_key: max_k,
            notes: sliced_notes,
            metadata: MidiMetadata {
                copyright: self.metadata.copyright.clone(),
                ..Default::default()
            },
        }
    }

    /// Serializes the score into a Standard MIDI File (`.mid`) byte vector.
    pub fn to_midi_bytes(&self) -> Result<Vec<u8>, String> {
        use midly::num::{u4, u7, u15, u24, u28};
        use midly::{
            Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind,
        };

        let ticks_per_beat = 480u16;
        let header = if self.track_count <= 1 {
            Header::new(
                Format::SingleTrack,
                Timing::Metrical(u15::new(ticks_per_beat)),
            )
        } else {
            Header::new(Format::Parallel, Timing::Metrical(u15::new(ticks_per_beat)))
        };

        let tempo_bpm = if self.bpm > 20.0 && self.bpm < 400.0 {
            self.bpm
        } else {
            120.0
        };
        let tempo_us = (60_000_000.0 / tempo_bpm as f64).round() as u32;
        let ticks_per_sec = (ticks_per_beat as f64 * tempo_bpm as f64) / 60.0;

        let mut smf = Smf::new(header);

        #[derive(Clone, Copy)]
        enum NoteEventType {
            ProgramChange(u8),
            NoteOff { key: u8, vel: u8 },
            NoteOn { key: u8, vel: u8 },
        }

        struct ScheduledEvent {
            tick: u64,
            channel: u8,
            priority: u8, // 0: ProgramChange, 1: NoteOff, 2: NoteOn
            kind: NoteEventType,
        }

        let num_tracks = self.track_count.max(1);
        for t_idx in 0..num_tracks {
            let mut track_events: Vec<TrackEvent> = Vec::new();

            // Track name
            if let Some(name) = self.track_names.get(t_idx).filter(|n| !n.is_empty()) {
                track_events.push(TrackEvent {
                    delta: u28::new(0),
                    kind: TrackEventKind::Meta(MetaMessage::TrackName(name.as_bytes())),
                });
            }

            // Tempo on Track 0
            if t_idx == 0 {
                track_events.push(TrackEvent {
                    delta: u28::new(0),
                    kind: TrackEventKind::Meta(MetaMessage::Tempo(u24::new(
                        tempo_us.min(0x00FF_FFFF),
                    ))),
                });
            }

            // Gather notes for this track
            let mut sched: Vec<ScheduledEvent> = Vec::new();
            let mut programs_emitted: HashMap<u8, u8> = HashMap::new();

            for note in self.notes.iter().filter(|n| n.track == t_idx) {
                let start_tick = (note.start_sec as f64 * ticks_per_sec).round() as u64;
                let dur_ticks = ((note.duration_sec as f64 * ticks_per_sec).round() as u64).max(1);
                let end_tick = start_tick + dur_ticks;

                let ch = note.channel.min(15);
                if programs_emitted.get(&ch) != Some(&note.program) {
                    programs_emitted.insert(ch, note.program);
                    sched.push(ScheduledEvent {
                        tick: start_tick,
                        channel: ch,
                        priority: 0,
                        kind: NoteEventType::ProgramChange(note.program),
                    });
                }

                sched.push(ScheduledEvent {
                    tick: start_tick,
                    channel: ch,
                    priority: 2,
                    kind: NoteEventType::NoteOn {
                        key: note.key.min(127),
                        vel: note.velocity.clamp(1, 127),
                    },
                });

                sched.push(ScheduledEvent {
                    tick: end_tick,
                    channel: ch,
                    priority: 1,
                    kind: NoteEventType::NoteOff {
                        key: note.key.min(127),
                        vel: 0,
                    },
                });
            }

            sched.sort_by(|a, b| match a.tick.cmp(&b.tick) {
                std::cmp::Ordering::Equal => a.priority.cmp(&b.priority),
                other => other,
            });

            let mut last_tick = 0u64;
            for ev in sched {
                let delta = (ev.tick.saturating_sub(last_tick)).min(0x0FFF_FFFF) as u32;
                last_tick = ev.tick;

                let ch = u4::new(ev.channel);
                let mid_kind = match ev.kind {
                    NoteEventType::ProgramChange(prog) => TrackEventKind::Midi {
                        channel: ch,
                        message: MidiMessage::ProgramChange {
                            program: u7::new(prog.min(127)),
                        },
                    },
                    NoteEventType::NoteOn { key, vel } => TrackEventKind::Midi {
                        channel: ch,
                        message: MidiMessage::NoteOn {
                            key: u7::new(key),
                            vel: u7::new(vel),
                        },
                    },
                    NoteEventType::NoteOff { key, vel } => TrackEventKind::Midi {
                        channel: ch,
                        message: MidiMessage::NoteOff {
                            key: u7::new(key),
                            vel: u7::new(vel),
                        },
                    },
                };

                track_events.push(TrackEvent {
                    delta: u28::new(delta),
                    kind: mid_kind,
                });
            }

            // End of track marker
            track_events.push(TrackEvent {
                delta: u28::new(0),
                kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
            });

            smf.tracks.push(track_events);
        }

        let mut bytes = Vec::new();
        smf.write(&mut bytes)
            .map_err(|e| format!("Failed to serialize MIDI: {}", e))?;
        Ok(bytes)
    }

    /// Synthesizes the MIDI notes into an in-memory 44.1kHz 16-bit Mono WAV byte buffer,
    /// optionally filtering to a single soloed track.
    ///
    /// # Errors
    /// Returns an error when the score duration is invalid, the preview exceeds
    /// its sample budget, or its output buffers cannot be allocated.
    pub fn synthesize_tracks_to_wav(&self, solo_track: Option<usize>) -> Result<Vec<u8>, String> {
        let sample_rate = MIDI_SYNTH_SAMPLE_RATE;
        if !self.duration_sec.is_finite() || self.duration_sec < 0.0 {
            return Err("Invalid MIDI score duration".into());
        }
        let total_samples = ((self.duration_sec + 0.6) * sample_rate as f32).ceil() as usize;
        if total_samples > MAX_MIDI_SYNTH_SAMPLES {
            return Err("MIDI score exceeds the audio preview length limit".into());
        }
        let mut buffer = Vec::new();
        buffer
            .try_reserve_exact(total_samples)
            .map_err(|error| format!("Could not allocate MIDI sample buffer: {error}"))?;
        buffer.resize(total_samples, 0.0f32);

        // LCG PRNG state for drum noise
        let mut rng_state: u32 = 123456789;

        for note in &self.notes {
            if let Some(st) = solo_track
                && note.track != st
            {
                continue;
            }

            let start_sample = (note.start_sec * sample_rate as f32) as usize;
            if start_sample >= total_samples {
                continue;
            }

            // Clip sustained notes to the admitted output before adding release samples.
            let dur_samples = ((note.duration_sec * sample_rate as f32) as usize)
                .min(total_samples - start_sample);
            let inst_type = self.resolve_instrument(note);
            let vel_scale = (note.velocity as f32 / 127.0).clamp(0.15, 1.0) * 0.28;

            match inst_type {
                InstrumentType::Drums => {
                    let drum_len = match note.key {
                        35 | 36 => 0.20,      // Kick
                        38 | 40 => 0.18,      // Snare
                        42 | 44 => 0.05,      // Closed Hat
                        46 => 0.28,           // Open Hat
                        49 | 51 | 57 => 0.65, // Crash / Ride
                        _ => 0.15,
                    };
                    let drum_samples = (drum_len * sample_rate as f32) as usize;
                    let end_sample = (start_sample + drum_samples).min(total_samples);

                    for (s, sample) in buffer
                        .iter_mut()
                        .enumerate()
                        .take(end_sample)
                        .skip(start_sample)
                    {
                        let t = (s - start_sample) as f32 / sample_rate as f32;
                        rng_state = rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
                        let noise = (rng_state as f32 / u32::MAX as f32) * 2.0 - 1.0;

                        let wave = match note.key {
                            35 | 36 => {
                                // Kick: Pitch drop sweep + transient pop
                                let f = 42.0 + 90.0 * (-t * 32.0).exp();
                                let p = t * f * std::f32::consts::TAU;
                                let env = (-t * 16.0).exp();
                                let pop = if t < 0.004 { 0.4 } else { 0.0 };
                                p.sin() * env * 1.2 + pop
                            }
                            38 | 40 => {
                                // Snare: Body tone + filtered noise snap
                                let tone =
                                    (t * 180.0 * std::f32::consts::TAU).sin() * (-t * 22.0).exp();
                                let rattle = noise * (-t * 15.0).exp();
                                tone * 0.55 + rattle * 0.65
                            }
                            42 | 44 => {
                                // Closed Hi-Hat: Crisp high-frequency metallic sizzle
                                noise * (-t * 60.0).exp() * 0.5
                            }
                            46 => {
                                // Open Hi-Hat: Slower decaying noise
                                noise * (-t * 14.0).exp() * 0.55
                            }
                            49 | 51 | 57 => {
                                // Crash / Cymbal: Long shimmer
                                noise * (-t * 4.0).exp() * 0.4
                            }
                            _ => {
                                // Toms / Misc Percussion
                                let f = 80.0 + (note.key as f32) * 2.0;
                                let p = t * f * std::f32::consts::TAU;
                                p.sin() * (-t * 18.0).exp() * 0.8
                            }
                        };
                        (*sample) += wave * vel_scale;
                    }
                }
                InstrumentType::Bass => {
                    let release_samples = (0.05 * sample_rate as f32) as usize;
                    let end_sample =
                        (start_sample + dur_samples + release_samples).min(total_samples);
                    let freq = note.frequency();

                    let attack_samples = (0.008 * sample_rate as f32) as usize;
                    let decay_samples = (0.06 * sample_rate as f32) as usize;

                    for (s, sample) in buffer
                        .iter_mut()
                        .enumerate()
                        .take(end_sample)
                        .skip(start_sample)
                    {
                        let note_t = (s - start_sample) as f32 / sample_rate as f32;
                        let rel = s - start_sample;

                        let env = if rel < attack_samples {
                            rel as f32 / attack_samples as f32
                        } else if rel < attack_samples + decay_samples {
                            1.0 - 0.25 * ((rel - attack_samples) as f32 / decay_samples as f32)
                        } else if s < start_sample + dur_samples {
                            0.75
                        } else {
                            let rel_progress =
                                (s - (start_sample + dur_samples)) as f32 / release_samples as f32;
                            0.75 * (1.0 - rel_progress).max(0.0)
                        };

                        let p = note_t * freq * std::f32::consts::TAU;
                        let wave = (p.sin() + 0.3 * (p * 2.0).sin() + 0.1 * (p * 3.0).sin())
                            .clamp(-1.0, 1.0);
                        (*sample) += wave * env * vel_scale * 1.1;
                    }
                }
                InstrumentType::Piano => {
                    let release_samples = (0.15 * sample_rate as f32) as usize;
                    let end_sample =
                        (start_sample + dur_samples + release_samples).min(total_samples);
                    let freq = note.frequency();

                    let attack_samples = (0.004 * sample_rate as f32) as usize;

                    for (s, sample) in buffer
                        .iter_mut()
                        .enumerate()
                        .take(end_sample)
                        .skip(start_sample)
                    {
                        let note_t = (s - start_sample) as f32 / sample_rate as f32;
                        let rel = s - start_sample;

                        let env = if rel < attack_samples {
                            rel as f32 / attack_samples as f32
                        } else {
                            (-note_t * 3.2).exp()
                        };

                        let p = note_t * freq * std::f32::consts::TAU;
                        let wave = p.sin()
                            + 0.5 * (p * 2.0).sin() * (-note_t * 4.5).exp()
                            + 0.25 * (p * 3.0).sin() * (-note_t * 6.0).exp()
                            + 0.12 * (p * 4.0).sin() * (-note_t * 8.0).exp();
                        (*sample) += wave * env * vel_scale * 0.9;
                    }
                }
                InstrumentType::StringsPad => {
                    let release_samples = (0.4 * sample_rate as f32) as usize;
                    let end_sample =
                        (start_sample + dur_samples + release_samples).min(total_samples);
                    let freq = note.frequency();

                    let attack_samples = (0.12 * sample_rate as f32) as usize;

                    for (s, sample) in buffer
                        .iter_mut()
                        .enumerate()
                        .take(end_sample)
                        .skip(start_sample)
                    {
                        let note_t = (s - start_sample) as f32 / sample_rate as f32;
                        let rel = s - start_sample;

                        let env = if rel < attack_samples {
                            rel as f32 / attack_samples as f32
                        } else if s < start_sample + dur_samples {
                            1.0
                        } else {
                            let rel_progress =
                                (s - (start_sample + dur_samples)) as f32 / release_samples as f32;
                            (1.0 - rel_progress).max(0.0)
                        };

                        let p1 = note_t * (freq * 0.998) * std::f32::consts::TAU;
                        let p2 = note_t * (freq * 1.002) * std::f32::consts::TAU;
                        let wave = 0.5 * (p1.sin() + p2.sin())
                            + 0.25 * ((p1 * 2.0).sin() + (p2 * 2.0).sin());
                        (*sample) += wave * env * vel_scale * 0.7;
                    }
                }
                InstrumentType::Organ => {
                    let release_samples = (0.02 * sample_rate as f32) as usize;
                    let end_sample =
                        (start_sample + dur_samples + release_samples).min(total_samples);
                    let freq = note.frequency();

                    let attack_samples = (0.005 * sample_rate as f32) as usize;

                    for (s, sample) in buffer
                        .iter_mut()
                        .enumerate()
                        .take(end_sample)
                        .skip(start_sample)
                    {
                        let note_t = (s - start_sample) as f32 / sample_rate as f32;
                        let rel = s - start_sample;

                        let env = if rel < attack_samples {
                            rel as f32 / attack_samples as f32
                        } else if s < start_sample + dur_samples {
                            1.0
                        } else {
                            let rel_progress =
                                (s - (start_sample + dur_samples)) as f32 / release_samples as f32;
                            (1.0 - rel_progress).max(0.0)
                        };

                        let p = note_t * freq * std::f32::consts::TAU;
                        let wave = p.sin()
                            + 0.5 * (p * 2.0).sin()
                            + 0.3 * (p * 3.0).sin()
                            + 0.2 * (p * 4.0).sin();
                        (*sample) += wave * env * vel_scale * 0.6;
                    }
                }
                InstrumentType::GuitarPluck => {
                    let release_samples = (0.1 * sample_rate as f32) as usize;
                    let end_sample =
                        (start_sample + dur_samples + release_samples).min(total_samples);
                    let freq = note.frequency();

                    let attack_samples = (0.002 * sample_rate as f32) as usize;

                    for (s, sample) in buffer
                        .iter_mut()
                        .enumerate()
                        .take(end_sample)
                        .skip(start_sample)
                    {
                        let note_t = (s - start_sample) as f32 / sample_rate as f32;
                        let rel = s - start_sample;

                        let env = if rel < attack_samples {
                            rel as f32 / attack_samples as f32
                        } else {
                            (-note_t * 5.5).exp()
                        };

                        let p = note_t * freq * std::f32::consts::TAU;
                        let wave = (p * 0.5).sin().signum() * 0.5 + p.sin() * 0.5;
                        (*sample) += wave * env * vel_scale * 0.8;
                    }
                }
                InstrumentType::LeadBrass => {
                    let release_samples = (0.08 * sample_rate as f32) as usize;
                    let end_sample =
                        (start_sample + dur_samples + release_samples).min(total_samples);
                    let freq = note.frequency();

                    let attack_samples = (0.03 * sample_rate as f32) as usize;

                    for (s, sample) in buffer
                        .iter_mut()
                        .enumerate()
                        .take(end_sample)
                        .skip(start_sample)
                    {
                        let note_t = (s - start_sample) as f32 / sample_rate as f32;
                        let rel = s - start_sample;

                        let env = if rel < attack_samples {
                            rel as f32 / attack_samples as f32
                        } else if s < start_sample + dur_samples {
                            0.95
                        } else {
                            let rel_progress =
                                (s - (start_sample + dur_samples)) as f32 / release_samples as f32;
                            0.95 * (1.0 - rel_progress).max(0.0)
                        };

                        let p = note_t * freq * std::f32::consts::TAU;
                        let wave =
                            (2.0 * (p / std::f32::consts::TAU).fract() - 1.0) * 0.6 + p.sin() * 0.4;
                        (*sample) += wave * env * vel_scale * 0.75;
                    }
                }
            }
        }

        // Soft-clip limiter to avoid harsh digital wrapping
        let mut max_val: f32 = 0.0;
        for &sample in &buffer {
            let abs = sample.abs();
            if abs > max_val {
                max_val = abs;
            }
        }

        let gain = if max_val > 0.95 { 0.95 / max_val } else { 1.0 };

        // Render 16-bit PCM RIFF WAV
        let num_channels: u16 = 1;
        let bits_per_sample: u16 = 16;
        let byte_rate = sample_rate * num_channels as u32 * (bits_per_sample / 8) as u32;
        let block_align = num_channels * (bits_per_sample / 8);
        let data_size = u32::try_from(buffer.len() * usize::from(block_align))
            .map_err(|_| "MIDI audio exceeds the WAV data size limit")?;
        let riff_size = data_size
            .checked_add(36)
            .ok_or("MIDI audio exceeds the RIFF size limit")?;

        let mut wav = Vec::new();
        wav.try_reserve_exact(44 + data_size as usize)
            .map_err(|error| format!("Could not allocate MIDI WAV buffer: {error}"))?;
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&riff_size.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&num_channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&byte_rate.to_le_bytes());
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&bits_per_sample.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_size.to_le_bytes());

        for &sample in &buffer {
            let clamped = (sample * gain).clamp(-1.0, 1.0);
            let s16 = (clamped * 32767.0) as i16;
            wav.extend_from_slice(&s16.to_le_bytes());
        }

        Ok(wav)
    }

    /// Synthesizes the MIDI notes into an in-memory 44.1kHz 16-bit Mono WAV byte buffer.
    /// Distinguishes drum channels and synthesizes rich instruments per track/program.
    ///
    /// # Errors
    /// Returns the duration, size or allocation error from [Self::synthesize_tracks_to_wav].
    pub fn synthesize_to_wav(&self) -> Result<Vec<u8>, String> {
        self.synthesize_tracks_to_wav(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_note_names() {
        let n = MidiNote {
            track: 0,
            channel: 0,
            program: 0,
            key: 60,
            velocity: 100,
            start_sec: 0.0,
            duration_sec: 1.0,
        };
        assert_eq!(n.note_name(), "C");
        assert_eq!(n.octave(), 4);
        assert_eq!(n.full_name(), "C4");
        assert!((n.frequency() - 261.63).abs() < 0.1);

        let a4 = MidiNote {
            track: 0,
            channel: 0,
            program: 0,
            key: 69,
            velocity: 100,
            start_sec: 0.0,
            duration_sec: 1.0,
        };
        assert_eq!(a4.full_name(), "A4");
        assert!((a4.frequency() - 440.0).abs() < 0.01);
    }

    #[test]
    fn test_wav_synthesis() {
        let mut midi = MidiData {
            title: "Test Multi-track".to_string(),
            track_count: 2,
            track_names: vec!["Piano".to_string(), "Drums".to_string()],
            total_notes: 4,
            duration_sec: 1.0,
            bpm: 120.0,
            min_key: 36,
            max_key: 67,
            notes: vec![
                MidiNote {
                    track: 0,
                    channel: 0,
                    program: 0,
                    key: 60,
                    velocity: 90,
                    start_sec: 0.0,
                    duration_sec: 0.8,
                },
                MidiNote {
                    track: 0,
                    channel: 0,
                    program: 0,
                    key: 64,
                    velocity: 85,
                    start_sec: 0.0,
                    duration_sec: 0.8,
                },
                MidiNote {
                    track: 0,
                    channel: 0,
                    program: 0,
                    key: 67,
                    velocity: 80,
                    start_sec: 0.0,
                    duration_sec: 0.8,
                },
                MidiNote {
                    track: 1,
                    channel: 9,
                    program: 0,
                    key: 36,
                    velocity: 100,
                    start_sec: 0.0,
                    duration_sec: 0.2,
                },
            ],
            metadata: Default::default(),
        };
        let wav = midi.synthesize_to_wav().unwrap();
        assert!(wav.len() > 44);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[4..8], &((wav.len() - 8) as u32).to_le_bytes());
        assert_eq!(&wav[40..44], &((wav.len() - 44) as u32).to_le_bytes());

        midi.notes[0].duration_sec = f32::MAX;
        assert_eq!(midi.synthesize_to_wav().unwrap().len(), wav.len());
        midi.duration_sec = f32::MAX;
        assert!(
            midi.synthesize_to_wav()
                .unwrap_err()
                .contains("length limit")
        );
        midi.duration_sec = f32::NAN;
        assert!(midi.synthesize_to_wav().is_err());
    }

    #[test]
    fn test_midi_slice_and_export_roundtrip() {
        let midi = MidiData {
            title: "Test Composition".to_string(),
            track_count: 2,
            track_names: vec!["Lead Synth".to_string(), "Bassline".to_string()],
            total_notes: 4,
            duration_sec: 4.0,
            bpm: 120.0,
            min_key: 36,
            max_key: 72,
            notes: vec![
                MidiNote {
                    track: 0,
                    channel: 0,
                    program: 80,
                    key: 60,
                    velocity: 90,
                    start_sec: 0.5,
                    duration_sec: 1.0,
                },
                MidiNote {
                    track: 0,
                    channel: 0,
                    program: 80,
                    key: 64,
                    velocity: 85,
                    start_sec: 1.8,
                    duration_sec: 1.0,
                },
                MidiNote {
                    track: 1,
                    channel: 1,
                    program: 38,
                    key: 36,
                    velocity: 100,
                    start_sec: 0.0,
                    duration_sec: 2.0,
                },
                MidiNote {
                    track: 1,
                    channel: 1,
                    program: 38,
                    key: 38,
                    velocity: 95,
                    start_sec: 2.2,
                    duration_sec: 1.5,
                },
            ],
            metadata: Default::default(),
        };

        // 1. Slice all tracks between 1.0s and 3.0s
        let slice_all = midi.slice(1.0, 3.0, None);
        assert_eq!(slice_all.track_count, 2);
        // All 4 notes intersect [1.0, 3.0]:
        // Note 0: start 0.5, dur 1.0 -> ends 1.5 > 1.0 (intersects)
        // Note 1: start 1.8, dur 1.0 -> intersects
        // Note 2: start 0.0, dur 2.0 -> ends 2.0 > 1.0 (intersects)
        // Note 3: start 2.2, dur 1.5 -> starts 2.2 < 3.0 (intersects)
        assert_eq!(slice_all.total_notes, 4);
        assert!((slice_all.duration_sec - 2.0).abs() < 0.01);

        // Export slice_all to MIDI bytes and re-parse
        let bytes = slice_all.to_midi_bytes().expect("to_midi_bytes failed");
        assert!(bytes.starts_with(b"MThd"));
        let parsed =
            MidiData::parse_bytes(&bytes, "Parsed".to_string()).expect("parse_bytes failed");
        assert_eq!(parsed.track_count, 2);
        assert_eq!(parsed.notes.len(), 4);

        // 2. Slice solo track 1 (Bassline) between 1.0s and 3.0s
        let slice_solo = midi.slice(1.0, 3.0, Some(1));
        assert_eq!(slice_solo.track_count, 1);
        assert_eq!(slice_solo.track_names, vec!["Bassline".to_string()]);
        assert_eq!(slice_solo.total_notes, 2); // only notes from track 1
        for n in &slice_solo.notes {
            assert_eq!(n.track, 0); // remapped to single track 0
            assert_eq!(n.channel, 1);
        }

        // Export solo slice to bytes and re-parse
        let solo_bytes = slice_solo
            .to_midi_bytes()
            .expect("solo to_midi_bytes failed");
        let parsed_solo = MidiData::parse_bytes(&solo_bytes, "Parsed Solo".to_string())
            .expect("parse solo failed");
        assert_eq!(parsed_solo.track_count, 1);
        assert_eq!(parsed_solo.track_names, vec!["Bassline".to_string()]);
        assert_eq!(parsed_solo.notes.len(), 2);

        // 3. Test solo audio synthesis
        let wav_solo0 = midi.synthesize_tracks_to_wav(Some(0)).unwrap();
        let wav_solo1 = midi.synthesize_tracks_to_wav(Some(1)).unwrap();
        let wav_full = midi.synthesize_tracks_to_wav(None).unwrap();

        assert!(wav_solo0.len() > 44);
        assert!(wav_solo1.len() > 44);
        assert!(wav_full.len() > 44);
        assert_ne!(wav_solo0, wav_solo1);
    }

    #[test]
    fn smpte_division_ignores_tempo_events() {
        // -25 fps × 40 ticks/frame, 1000 ticks between note-on and note-off.
        let bytes = b"MThd\0\0\0\x06\0\0\0\x01\xe7\x28MTrk\0\0\0\x14\0\xff\x51\x03\x03\xd0\x90\0\x90\x3c\x64\x87\x68\x80\x3c\0\0\xff\x2f\0";
        let data = MidiData::parse_bytes(bytes, "fixed".into()).unwrap();
        assert!((data.notes[0].duration_sec - 1.).abs() < 0.0001);
    }

    #[test]
    fn test_parse_bytes_multi_track_tempo_map_and_spanning_notes() {
        use midly::num::{u4, u7, u15, u24, u28};
        use midly::{Format, Header, TrackEvent};

        // 480 ticks per beat:
        // Tick 0..480 at 500,000 us/beat (120 BPM => 0.5s per beat)
        // Tick 480.. at 1,000,000 us/beat (60 BPM => 1.0s per beat)
        let smf = Smf {
            header: Header::new(Format::Parallel, Timing::Metrical(u15::new(480))),
            tracks: vec![
                vec![
                    TrackEvent {
                        delta: u28::new(0),
                        kind: TrackEventKind::Meta(MetaMessage::Tempo(u24::new(500_000))),
                    },
                    TrackEvent {
                        delta: u28::new(480),
                        kind: TrackEventKind::Meta(MetaMessage::Tempo(u24::new(1_000_000))),
                    },
                    TrackEvent {
                        delta: u28::new(0),
                        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
                    },
                ],
                vec![
                    // Note 60: tick 0..480 -> start 0.0s, dur 0.5s
                    TrackEvent {
                        delta: u28::new(0),
                        kind: TrackEventKind::Midi {
                            channel: u4::new(0),
                            message: MidiMessage::NoteOn {
                                key: u7::new(60),
                                vel: u7::new(100),
                            },
                        },
                    },
                    // Note 64: tick 240..720 (spans tempo change at 480) -> start 0.25s, end 1.0s, dur 0.75s
                    TrackEvent {
                        delta: u28::new(240),
                        kind: TrackEventKind::Midi {
                            channel: u4::new(0),
                            message: MidiMessage::NoteOn {
                                key: u7::new(64),
                                vel: u7::new(100),
                            },
                        },
                    },
                    TrackEvent {
                        delta: u28::new(240),
                        kind: TrackEventKind::Midi {
                            channel: u4::new(0),
                            message: MidiMessage::NoteOff {
                                key: u7::new(60),
                                vel: u7::new(0),
                            },
                        },
                    },
                    // Note 67: tick 480..960 -> start 0.5s, end 1.5s, dur 1.0s
                    TrackEvent {
                        delta: u28::new(0),
                        kind: TrackEventKind::Midi {
                            channel: u4::new(0),
                            message: MidiMessage::NoteOn {
                                key: u7::new(67),
                                vel: u7::new(100),
                            },
                        },
                    },
                    TrackEvent {
                        delta: u28::new(240),
                        kind: TrackEventKind::Midi {
                            channel: u4::new(0),
                            message: MidiMessage::NoteOff {
                                key: u7::new(64),
                                vel: u7::new(0),
                            },
                        },
                    },
                    TrackEvent {
                        delta: u28::new(240),
                        kind: TrackEventKind::Midi {
                            channel: u4::new(0),
                            message: MidiMessage::NoteOff {
                                key: u7::new(67),
                                vel: u7::new(0),
                            },
                        },
                    },
                    TrackEvent {
                        delta: u28::new(0),
                        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
                    },
                ],
            ],
        };

        let mut bytes = Vec::new();
        smf.write(&mut bytes).unwrap();
        let parsed = MidiData::parse_bytes(&bytes, "TempoMapTest".to_string()).unwrap();

        assert!((parsed.bpm - 120.0).abs() < 0.01);
        assert_eq!(parsed.notes.len(), 3);
        assert_eq!(parsed.notes[0].key, 60);
        assert!((parsed.notes[0].start_sec - 0.0).abs() < 1e-4);
        assert!((parsed.notes[0].duration_sec - 0.5).abs() < 1e-4);

        assert_eq!(parsed.notes[1].key, 64);
        assert!((parsed.notes[1].start_sec - 0.25).abs() < 1e-4);
        assert!((parsed.notes[1].duration_sec - 0.75).abs() < 1e-4);

        assert_eq!(parsed.notes[2].key, 67);
        assert!((parsed.notes[2].start_sec - 0.5).abs() < 1e-4);
        assert!((parsed.notes[2].duration_sec - 1.0).abs() < 1e-4);
        assert!((parsed.duration_sec - 1.5).abs() < 1e-4);
    }

    #[test]
    fn parses_copyright_tempo_time_signature_and_lyric_meta_events() {
        use midly::num::{u4, u7, u15, u24, u28};
        use midly::{Format, Header, TrackEvent};

        let smf = Smf {
            header: Header::new(Format::SingleTrack, Timing::Metrical(u15::new(480))),
            tracks: vec![vec![
                TrackEvent {
                    delta: u28::new(0),
                    kind: TrackEventKind::Meta(MetaMessage::TrackName(b"Lead")),
                },
                TrackEvent {
                    delta: u28::new(0),
                    kind: TrackEventKind::Meta(MetaMessage::Copyright(b"(C) 2026 Test")),
                },
                TrackEvent {
                    delta: u28::new(0),
                    kind: TrackEventKind::Meta(MetaMessage::TimeSignature(3, 2, 24, 8)),
                },
                TrackEvent {
                    delta: u28::new(0),
                    kind: TrackEventKind::Meta(MetaMessage::Tempo(u24::new(500_000))),
                },
                TrackEvent {
                    delta: u28::new(0),
                    kind: TrackEventKind::Meta(MetaMessage::Lyric(b"La")),
                },
                TrackEvent {
                    delta: u28::new(480),
                    kind: TrackEventKind::Meta(MetaMessage::Tempo(u24::new(1_000_000))),
                },
                TrackEvent {
                    delta: u28::new(0),
                    kind: TrackEventKind::Meta(MetaMessage::Lyric(b"di")),
                },
                TrackEvent {
                    delta: u28::new(0),
                    kind: TrackEventKind::Midi {
                        channel: u4::new(0),
                        message: MidiMessage::NoteOn {
                            key: u7::new(60),
                            vel: u7::new(80),
                        },
                    },
                },
                TrackEvent {
                    delta: u28::new(480),
                    kind: TrackEventKind::Midi {
                        channel: u4::new(0),
                        message: MidiMessage::NoteOff {
                            key: u7::new(60),
                            vel: u7::new(0),
                        },
                    },
                },
                TrackEvent {
                    delta: u28::new(0),
                    kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
                },
            ]],
        };

        let mut bytes = Vec::new();
        smf.write(&mut bytes).unwrap();
        let parsed = MidiData::parse_bytes(&bytes, "MIDI".into()).unwrap();
        assert_eq!(parsed.track_names, vec!["Lead"]);
        assert_eq!(parsed.metadata.copyright.as_deref(), Some("(C) 2026 Test"));
        assert_eq!(parsed.metadata.time_signatures, vec![(0.0, 3, 4)]);
        assert_eq!(parsed.metadata.tempo_changes.len(), 2);
        assert!((parsed.metadata.tempo_changes[0].1 - 120.0).abs() < 0.01);
        assert!((parsed.metadata.tempo_changes[1].0 - 0.5).abs() < 1e-4);
        assert!((parsed.metadata.tempo_changes[1].1 - 60.0).abs() < 0.01);
        assert_eq!(parsed.metadata.lyrics.len(), 2);
        assert_eq!(parsed.metadata.lyrics[0].1, "La");
        assert_eq!(parsed.metadata.lyrics[1].1, "di");
        assert!((parsed.metadata.lyrics[1].0 - 0.5).abs() < 1e-4);
    }
}
