use super::*;

fn node(data: &str, offset: &str) -> Element {
    Element {
        tag: "notetrack".into(),
        attrs: vec![
            ("name".into(), "Fixture".into()),
            ("offset".into(), offset.into()),
            ("data".into(), data.into()),
        ],
        children: Vec::new(),
    }
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-7,
        "got {actual}, expected {expected}"
    );
}

#[test]
fn legacy_xml_seconds_offset_and_fractional_pitch() {
    let cancel = AtomicBool::new(false);
    let root = super::super::legacy(
        br##"<project><notetrack name="Fixture" offset="-0.25" mute="1" velocity="7"
            data="#offset 99&#10;#track 0&#10;T0 -tempor:100&#10;T0.5 V2 K60 P60.25 U0.5 L63 -lyrics:&quot;A T5 V4&quot;&#10;T0.25 V2 -programi:11"/></project>"##,
        &cancel,
    ).unwrap();
    let mut project = Project::new("", 48_000);
    project.clock.bpm = 90.0;
    import(&root.children()[0], &mut project, &cancel).unwrap();
    assert_eq!(project.clock.bpm, 90.0);
    let track = &project.tracks[0];
    assert!(track.mute);
    assert_eq!(track.name, "Fixture");
    let note = &track.sequence.notes[0];
    near(project.clock.seconds(note.beat), 0.25);
    near(project.clock.seconds(note.end()), 0.75);
    assert_eq!((note.key, note.channel, note.cents), (60, 2, 25.0));
    assert_eq!(note.velocity, 70.0 / 127.0);
    assert_eq!(track.sequence.events[0].data, [0xc2, 11]);
    assert_eq!(track.sequence.events[0].beat, 0.0);
    project.validate().unwrap();
}

#[test]
fn resolves_beat_rows_and_cross_tempo_duration_in_seconds() {
    let data = "#offset 0\n#track 0\nTW0 -tempor:120\nTW0.5 -tempor:60\nTW0.25 V0 K60 P60 Q2 L72";
    let mut project = Project::new("", 48_000);
    project.clock.bpm = 150.0;
    import(&node(data, "0.25"), &mut project, &AtomicBool::new(false)).unwrap();
    let note = &project.tracks[0].sequence.notes[0];
    near(project.clock.seconds(note.beat), 0.75);
    near(project.clock.seconds(note.end()), 2.25);
    assert!(project.clock.changes.is_empty());
}

#[test]
fn imports_only_complete_sysex_as_inert_data() {
    let data = "#track 0\nT0 V- -sysexs:\"7d01f7\"\nT0 V- -sysexs:\"f07d02\"";
    let mut project = Project::new("", 48_000);
    import(&node(data, "0"), &mut project, &AtomicBool::new(false)).unwrap();
    let track = &project.tracks[0];
    assert_eq!(track.sequence.events[0].data, [0xf0, 0x7d, 1, 0xf7]);
    assert_eq!(track.sequence.events.len(), 1);
    assert!(!project.warnings.is_empty());
    assert!(export(track, &project.clock, &AtomicBool::new(false)).is_err());
}

#[test]
fn malformed_rows_are_bounded_and_failed_imports_do_not_mutate_the_project() {
    let cancel = AtomicBool::new(false);
    let mut project = Project::new("", 48_000);
    project.add_track(Kind::Audio, "Audio");
    let before = project.clone();
    assert!(import(&node("T0 -tempor:nan", "0"), &mut project, &cancel).is_err());
    assert!(import(&node("#track 0", "0"), &mut project, &AtomicBool::new(true)).is_err());
    assert_eq!(before, project);

    let data = "T0 V0 K60 P60 U-1 L72\nT0 V0 K60 P60 U0.1 L72\nT0 V0 -control299r:0.25";
    import(&node(data, "0"), &mut project, &cancel).unwrap();
    assert_eq!(project.tracks[0].name, "Audio");
    assert_eq!(project.tracks[1].sequence.notes.len(), 1);
    assert!(project.tracks[1].sequence.events.is_empty());
    assert_eq!(project.warnings.len(), 1);
    project.validate().unwrap();
}

#[test]
fn plain_midi_round_trips_preroll_and_supported_channel_updates() {
    let cancel = AtomicBool::new(false);
    let mut initial = Project::new("", 48_000);
    initial.clock.bpm = 90.0;
    let id = initial.add_track(Kind::Instrument, "Test");
    let mut note = Note::new(initial.allocate(), -0.75, 2.5, 62, 96.0 / 127.0);
    note.channel = 3;
    let track = initial.track_mut(id).unwrap();
    track.sequence.notes.push(note);
    track.sequence.events = [
        &[0xc3, 11][..],
        &[0xb3, 7, 103],
        &[0xe3, 34, 64],
        &[0xd3, 72],
    ]
    .into_iter()
    .enumerate()
    .map(|(index, data)| Event {
        beat: -1.5 + index as f64 * 0.25,
        data: data.to_vec(),
    })
    .collect();
    let (offset, encoded) = export(initial.track(id).unwrap(), &initial.clock, &cancel).unwrap();
    near(offset, -1.0);
    assert!(encoded.starts_with("#offset 0\n#track 0\nT0 -tempor:"));
    let mut decoded = Project::new("", 48_000);
    decoded.clock = initial.clock.clone();
    import(&node(&encoded, &offset.to_string()), &mut decoded, &cancel).unwrap();
    let wanted = &initial.tracks[0].sequence;
    let actual = &decoded.tracks[0].sequence;
    near(actual.notes[0].beat, wanted.notes[0].beat);
    near(actual.notes[0].length, wanted.notes[0].length);
    assert_eq!(actual.notes[0].channel, 3);
    assert_eq!(actual.notes[0].velocity, wanted.notes[0].velocity);
    assert_eq!(actual.events.len(), wanted.events.len());
    for (actual, wanted) in actual.events.iter().zip(&wanted.events) {
        assert_eq!(actual.data, wanted.data);
        near(actual.beat, wanted.beat);
    }
}

#[test]
fn export_rejects_expressive_notes_without_coercion() {
    let mut track = Track::new(1, Kind::Instrument, "Expressive");
    let mut note = Note::new(2, 0.0, 1.0, 60, 1.0);
    note.cents = 20.0;
    track.sequence.notes.push(note);
    assert!(export(&track, &Clock::default(), &AtomicBool::new(false)).is_err());
}

#[test]
fn importing_polyphonic_pressure_does_not_make_a_note() {
    let mut project = Project::new("", 48_000);
    let cancel = AtomicBool::new(false);
    import(
        &node("T0 V3 K62 -pressurer:0.5", "0"),
        &mut project,
        &cancel,
    )
    .unwrap();
    let track = &project.tracks[0];
    assert!(track.sequence.notes.is_empty());
    assert_eq!(track.sequence.events[0].data, [0xa3, 62, 64]);
    assert!(
        export(track, &project.clock, &cancel)
            .unwrap_err()
            .contains("polyphonic pressure")
    );
}
