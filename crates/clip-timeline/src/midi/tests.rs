use super::*;
use crate::{Kind, Label, MeterChange, Note, Project, Tempo};

fn fixture(format: u16, division: u16, tracks: &[&[u8]]) -> Vec<u8> {
    let mut out = b"MThd\0\0\0\x06".to_vec();
    out.extend(format.to_be_bytes());
    out.extend((tracks.len() as u16).to_be_bytes());
    out.extend(division.to_be_bytes());
    for track in tracks {
        out.extend(b"MTrk");
        out.extend((track.len() as u32).to_be_bytes());
        out.extend(*track);
    }
    out
}

#[test]
fn format_zero_separates_independent_channels_and_matches_retriggered_notes() {
    let bytes = fixture(
        0,
        96,
        &[&[
            0, 0xc0, 9, // Program change on channel 1.
            0, 0x90, 60, 100, // Two overlapping gates for key 60.
            24, 60, 90, // Running status preserves the channel and event kind.
            0, 0x99, 42, 80, // Percussion on channel 10.
            24, 0x90, 60, 0, // Velocity zero ends the first gate.
            24, 0x80, 60, 11, 24, 0xff, 0x2f, 0, // The percussion gate is closed here.
        ]],
    );
    let project = import(&bytes, "fixture", &AtomicBool::new(false)).unwrap();
    assert_eq!(project.tracks.len(), 2);
    let melodic = &project.tracks[0].sequence;
    let drum = &project.tracks[1].sequence;
    assert_eq!(melodic.events[0].data, [0xc0, 9]);
    assert_eq!(melodic.notes[0].beat, 0.0);
    assert_eq!(melodic.notes[0].length, 0.5);
    assert_eq!(melodic.notes[1].beat, 0.25);
    assert_eq!(melodic.notes[1].length, 0.5);
    assert_eq!(melodic.notes[0].release, 0);
    assert_eq!(melodic.notes[1].release, 11);
    assert_eq!(drum.notes[0].channel, 9);
    assert_eq!(drum.notes[0].length, 0.75);
    assert!(
        project
            .warnings
            .iter()
            .any(|warning| warning.contains("Unterminated"))
    );
}

#[test]
fn tempo_meter_cue_program_and_sysex_round_trip() {
    let cancel = AtomicBool::new(false);
    let mut project = Project::new("fixture", 48_000);
    project.clock.meter = [6, 8];
    project.clock.changes.push(Tempo {
        beat: 4.0,
        bpm: 60.0,
    });
    project.clock.meters.push(MeterChange {
        beat: 6.0,
        meter: [3, 4],
    });
    project.labels.push(Label {
        start: 3.0,
        end: 3.0,
        title: "Cue".into(),
        lane: "MIDI Cues".into(),
        band: [None; 2],
    });
    let id = project.add_track(Kind::Instrument, "One");
    let mut note = Note::new(project.allocate(), 1.0, 0.5, 60, 100.0 / 127.0);
    note.channel = 3;
    let track = project.track_mut(id).unwrap();
    track.sequence.notes.push(note);
    track.sequence.events.push(crate::Event {
        beat: 0.0,
        data: vec![0xc3, 8],
    });
    track.sequence.events.push(crate::Event {
        beat: 0.25,
        data: vec![0xf0, 0x7d, 1, 0xf7],
    });
    let encoded = export(&project, &cancel).unwrap();
    let decoded = import(&encoded, "fixture", &cancel).unwrap();
    assert_eq!(decoded.clock, project.clock);
    assert_eq!(decoded.labels, project.labels);
    assert_eq!(decoded.tracks[0].name, "One");
    assert_eq!(
        decoded.tracks[0].sequence.events,
        project.tracks[0].sequence.events
    );
    let note = &decoded.tracks[0].sequence.notes[0];
    assert_eq!(
        (note.beat, note.length, note.channel, note.key),
        (1.0, 0.5, 3, 60)
    );
}

#[test]
fn mpe_recognizes_registered_zone_and_extracts_note_expression() {
    let bytes = fixture(
        0,
        96,
        &[&[
            0, 0xb0, 101, 0, 0, 0xb0, 100, 6, 0, 0xb0, 6, 3, 0, 0xb1, 101, 0, 0, 0xb1, 100, 0, 0,
            0xb1, 6, 2, // Two semitones on member channel 2.
            0, 0xe1, 0, 80, // Quarter bend before note on = 50 cents.
            0, 0x91, 60, 100, 24, 0xd1, 127, // Channel pressure.
            24, 0xb1, 74, 64, // Timbre.
            24, 0xe1, 0, 48, // Pitch bends down by 50 cents.
            24, 0x81, 60, 0, 0, 0xff, 0x2f, 0,
        ]],
    );
    let project = import(&bytes, "MPE", &AtomicBool::new(false)).unwrap();
    let sequence = &project.tracks[0].sequence;
    assert!(sequence.mpe);
    assert!(sequence.events.is_empty());
    let note = &sequence.notes[0];
    assert_eq!(
        note.pitch.points,
        [crate::Point::new(0.0, 50.0), crate::Point::new(0.75, -50.0)]
    );
    assert_eq!(note.pressure.at(0.25, 0.0), 1.0);
    assert_eq!(note.timbre.at(0.5, 0.0), 64.0 / 127.0);
}

#[test]
fn unsupported_or_truncated_files_and_cancellation_fail_explicitly() {
    let cancel = AtomicBool::new(false);
    let end: &[u8] = &[0, 0xff, 0x2f, 0];
    assert!(
        import(&fixture(2, 96, &[end]), "", &cancel)
            .unwrap_err()
            .contains("format 2")
    );
    assert!(
        import(&fixture(0, 0xe728, &[end]), "", &cancel)
            .unwrap_err()
            .contains("SMPTE")
    );
    assert!(import(&fixture(0, 96, &[&[0, 0x90]]), "", &cancel).is_err());
    assert!(
        import(&fixture(0, 96, &[end]), "", &AtomicBool::new(true))
            .unwrap_err()
            .contains("cancelled")
    );
}

#[test]
fn reassembles_split_sysex_at_its_completion_tick() {
    let bytes = fixture(
        0,
        96,
        &[&[0, 0xf0, 2, 0x7d, 1, 24, 0xf7, 2, 2, 0xf7, 0, 0xff, 0x2f, 0]],
    );
    let project = import(&bytes, "SysEx", &AtomicBool::new(false)).unwrap();
    assert_eq!(
        project.tracks[0].sequence.events,
        [crate::Event {
            beat: 0.25,
            data: vec![0xf0, 0x7d, 1, 2, 0xf7],
        }]
    );
}

#[test]
fn expressive_export_round_trips_a_zone_that_starts_after_beat_zero() {
    let cancel = AtomicBool::new(false);
    let mut project = Project::new("Expressive", 48_000);
    let id = project.add_track(Kind::Instrument, "MPE");
    let mut first = Note::new(project.allocate(), 1.0, 2.0, 69, 1.0);
    first.cents = 50.0;
    first.release = 93;
    first.pressure.set(crate::Point::new(0.0, 1.0));
    first.timbre.set(crate::Point::new(0.0, 0.25));
    let mut second = Note::new(project.allocate(), 1.5, 1.0, 71, 1.0);
    second.cents = -25.0;
    project.track_mut(id).unwrap().sequence.notes = vec![first, second];

    let bytes = export(&project, &cancel).unwrap();
    let decoded = import(&bytes, "Expressive", &cancel).unwrap();
    assert_eq!(decoded.tracks.len(), 1);
    let sequence = &decoded.tracks[0].sequence;
    assert!(sequence.mpe);
    assert!(sequence.events.is_empty());
    let [first, second] = sequence.notes.as_slice() else {
        panic!("expected two notes");
    };
    assert_ne!(first.channel, second.channel);
    assert_eq!(first.release, 93);
    assert!((first.pitch.at(0.0, 0.0) - 50.0).abs() < 0.5);
    assert!((second.pitch.at(0.0, 0.0) + 25.0).abs() < 0.5);
    assert_eq!(first.pressure.at(0.0, 0.0), 1.0);
    assert!((first.timbre.at(0.0, 0.0) - 0.25).abs() < 0.01);
}

#[test]
fn simultaneous_bends_route_before_the_first_zone_or_key_message() {
    use midly::{MetaMessage, Smf};
    let cancel = AtomicBool::new(false);
    let mut project = Project::new("Ports", 48_000);
    for cents in [50., 0., -25., 0.] {
        let id = project.add_track(Kind::Instrument, "Lead");
        let mut note = Note::new(project.allocate(), 0., 1., 60, 1.);
        note.cents = cents;
        project.track_mut(id).unwrap().sequence.notes.push(note);
    }
    let bytes = export(&project, &cancel).unwrap();
    let song = Smf::parse(&bytes).unwrap();
    assert_eq!(song.tracks.len(), 5);
    for (track, expected) in song.tracks[1..].iter().zip([1_u8, 0, 2, 0]) {
        let device = format!("Timeline port {}", expected + 1);
        assert_eq!(
            track[1].kind,
            TrackEventKind::Meta(MetaMessage::DeviceName(device.as_bytes()))
        );
        assert_eq!(
            track[2].kind,
            TrackEventKind::Meta(MetaMessage::MidiPort(expected.into()))
        );
        assert!(track[..3].iter().all(|e| e.delta.as_int() == 0));
        assert!(matches!(track[3].kind, TrackEventKind::Midi { .. }));
    }
    let decoded = import(&bytes, "Ports", &cancel).unwrap();
    assert_eq!(decoded.tracks.len(), 4);
    for (track, expected) in decoded.tracks.iter().zip([50., 0., -25., 0.]) {
        assert!((track.sequence.notes[0].pitch.at(0., 0.) - expected).abs() < 0.5);
    }
}

#[test]
fn port_overflow_cannot_silently_share_channels_between_zones() {
    let cancel = AtomicBool::new(false);
    let mut project = Project::new("Ports", 48_000);
    for _ in 0..129 {
        let id = project.add_track(Kind::Instrument, "Lead");
        let note = Note::new(project.allocate(), 0., 1., 60, 1.);
        let sequence = &mut project.track_mut(id).unwrap().sequence;
        sequence.mpe = true;
        sequence.notes.push(note);
    }
    assert!(export(&project, &cancel).unwrap_err().contains("128 ports"));
    project.tracks.pop();
    let bytes = export(&project, &cancel).unwrap();
    assert!(bytes.windows(4).any(|w| w == [255, 33, 1, 127]));
    project.tracks.truncate(1);
    let bytes = export(&project, &cancel).unwrap();
    assert!(!bytes.windows(3).any(|w| w == [255, 33, 1]));
}
