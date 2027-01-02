use super::*;
use crate::{Audio, Device, Event, Kind, Note, Parameter, Slot, Tempo, rhythm::Division};

fn example() -> Arc<Session> {
    let mut source = Session::new("Transfer", 8000);
    source.append(
        Audio::planar(8000, vec![vec![0.1; 32000]]).unwrap(),
        "Signal",
        0.,
        None,
    );
    let p = &mut source.project;
    p.tracks[0].clips[0].reverse = true;
    p.tracks[0].clips[0].fade(true, 2.);
    p.labels.push(Label {
        start: 0.,
        end: 2.,
        lane: "Marks".into(),
        band: [None; 2],
        title: "Span".into(),
    });
    p.add_track(Kind::Instrument, "Gesture");
    let mut note = Note::new(p.allocate(), 0., 4., 69, 0.5);
    note.pitch.set(Point::new(0., 0.));
    note.pitch.set(Point::new(1., 200.));
    note.pressure.set(Point::new(0., 0.));
    note.pressure.set(Point::new(1., 1.));
    note.timbre = note.pressure.clone();
    let s = &mut p.tracks[1].sequence;
    s.notes.push(note);
    s.events.push(Event {
        beat: 0.,
        data: vec![0xe0, 0, 96],
    });
    s.events.push(Event {
        beat: 1.5,
        data: vec![0xc0, 5],
    });
    s.events.push(Event {
        beat: 2.,
        data: vec![0xf0, 0x7d, 0x11, 0xf7],
    });
    s.events.push(Event {
        beat: 3.,
        data: vec![0xe0, 0, 64],
    });
    s.grid.divide(Division::equal(1., 3., None, 5)).unwrap();
    s.grid.divide(Division::equal(1., 1.4, None, 3)).unwrap();
    let mut fx = Slot::new(
        p.allocate(),
        Device {
            name: "Trim".into(),
            inputs: 2,
            outputs: 2,
            midi: false,
            ara: false,
            latency: 0,
            parameters: vec![Parameter {
                id: 7,
                name: "Amount".into(),
                min: 0.,
                max: 1.,
                default: 0.25,
            }],
        },
        "CLAP".into(),
        "test".into(),
    );
    let mut shape = Curve::default();
    shape.set(Point::new(0., 0.));
    shape.set(Point::new(2., 1.));
    p.tracks[0].volume = shape.clone();
    fx.automation.insert(7, shape);
    p.tracks[0].rack.push(fx);
    source.validate().unwrap();
    Arc::new(source)
}
#[test]
fn carries_intersections_controls_and_nested_cells_as_one_edit() {
    let s = example();
    let portion = Section::range(s.clone(), 0.5..1.5).unwrap();
    let paste = portion.paste(&s, 2., true, None).unwrap();
    let p = &paste.session.project;
    let audio = &p.tracks[0];
    let clip = &audio.clips[1];
    assert_eq!((clip.start, clip.duration, clip.offset), (2., 1., 2.5));
    assert!(clip.link.is_some() && clip.link == audio.clips[0].link);
    assert_eq!(clip.fades(2.25), audio.clips[0].fades(0.75));
    assert_eq!(p.labels.len(), 2);
    assert_eq!((p.labels[1].start, p.labels[1].end), (2., 3.));
    for lane in [&audio.volume, &audio.rack[0].automation[&7]] {
        assert_eq!(lane.at(1.75, 0.), 0.875);
        assert_eq!(lane.at(2.5, 0.), 0.5);
        assert_eq!(lane.at(3., 0.), 1.);
    }
    let seq = &p.tracks[1].sequence;
    let note = &seq.notes[1];
    assert_eq!((note.beat, note.end()), (4., 6.));
    assert_eq!(note.detune(4.), 50.);
    assert_eq!(note.detune(6.), 150.);
    assert_eq!(note.pressure.at(0., 0.), 0.25);
    assert_eq!(note.timbre.at(1., 0.), 0.75);
    assert!(
        seq.events
            .iter()
            .any(|e| e.data == [0xe0, 0, 96] && e.beat == 4.)
    );
    assert!(
        seq.events
            .iter()
            .any(|e| e.data == [0xe0, 0, 64] && e.beat == 6.)
    );
    assert!(
        seq.events
            .iter()
            .any(|e| e.data == [0xc0, 5] && e.beat == 4.5)
    );
    assert!(seq.events.iter().any(|e| e.data[0] == 0xf0 && e.beat == 5.));
    assert_eq!(seq.grid.groups().len(), 4);
    assert_eq!(seq.grid.depth(&seq.grid.groups()[3]), 1);
    assert_eq!(s.project.tracks[0].clips.len(), 1);
}

#[test]
fn cut_preserves_both_sides_of_gates_labels_and_envelopes() {
    let s = example();
    let cut = Section::range(s, 0.5..1.5).unwrap().cut().unwrap();
    cut.validate().unwrap();
    let a = &cut.project.tracks[0];
    assert_eq!(cut.project.labels.len(), 2);
    assert_eq!(a.clips.len(), 2);
    assert_eq!(a.volume.at(0.75, 9.), 1.);
    assert_eq!(a.rack[0].automation[&7].at(0.75, 9.), 0.25);
    let s = &cut.project.tracks[1].sequence;
    assert_eq!(s.notes.len(), 2);
    assert_ne!(s.notes[0].id, s.notes[1].id);
    assert_eq!(s.notes[0].detune(1.), 50.);
    assert_eq!(s.notes[1].detune(3.), 150.);
    assert!(s.grid.groups().is_empty());
}

#[test]
fn expression_follows_absolute_time_across_a_new_tempo_corner() {
    let s = example();
    let mut dest = (*s).clone();
    dest.project
        .clock
        .changes
        .push(Tempo { beat: 9., bpm: 60. });
    let pasted = Section::range(s, 0.5..1.5)
        .unwrap()
        .paste(&dest, 4., false, None)
        .unwrap();
    let n = &pasted.session.project.tracks[1].sequence.notes[1];
    assert_eq!((n.beat, n.end()), (8., 9.5));
    assert!((n.detune(9.) - 100.).abs() < 0.001);
    assert!((n.detune(9.25) - 125.).abs() < 0.001);
}

#[test]
fn region_paste_restores_evicted_media_and_rejects_incompatible_destinations() {
    let s = example();
    let section = Section::clip(s.clone(), s.project.tracks[0].clips[0].id).unwrap();
    let mut cut = section.cut().unwrap();
    cut.media.clear();
    assert!(
        section
            .paste(&cut, 3., false, Some(cut.project.tracks[1].id))
            .is_err()
    );
    let pasted = section.paste(&cut, 3., false, None).unwrap();
    let audio =
        &pasted.session.media[&pasted.session.project.clip(pasted.clips[0]).unwrap().source];
    assert!(Arc::ptr_eq(audio, s.media.values().next().unwrap()));
    assert_eq!(pasted.session.project.tracks[1], cut.project.tracks[1]);
    assert_eq!(pasted.session.project.labels, cut.project.labels);
    assert!(cut.media.is_empty());
}

#[test]
fn range_carries_spectral_masks_and_signed_track_and_master_modulation() {
    use crate::spectral::Action;
    let mut s = (*example()).clone();
    let t = &mut s.project.tracks[0];
    let mut stroke = Edit::stroke(
        &[
            Point::new(0.1, 300.),
            Point::new(1., 700.),
            Point::new(1.75, 300.),
        ],
        90.,
        24000.,
    )
    .unwrap();
    stroke.action = Action::Gain(-4.);
    stroke.brush.partials = 3;
    t.spectral.edits.push(stroke.clone());
    let mut lane = Curve::default();
    lane.set(Point::new(0., -1.));
    lane.set(Point::new(2., 1.));
    t.effects.sources.push(Source::Envelope(lane.clone()));
    s.project
        .master_effects
        .sources
        .push(Source::Envelope(lane));
    let section = Section::range(Arc::new(s), 0.5..1.5).unwrap();
    let cut = section.cut().unwrap();
    let paste = section.paste(&cut, 5., false, None).unwrap().session;
    let row = &paste.project.tracks[0];
    let masks = &row.spectral.edits;
    assert_eq!(masks.len(), 3);
    assert_eq!((masks[0].end, masks[1].start), (0.5, 1.5));
    assert_eq!((masks[2].start, masks[2].end), (5., 6.));
    assert_eq!(masks[2].action, Action::Gain(-4.));
    for (e, shift) in masks.iter().zip([0., 0., 4.5]) {
        assert_eq!(e.brush.partials, 3);
        for i in 0..=12 {
            let t = e.start + (e.end - e.start) * f64::from(i) / 12.;
            assert!((e.band_at(t).center() - stroke.band_at(t - shift).center()).abs() < 0.001);
        }
    }
    for rack in [&row.effects, &paste.project.master_effects] {
        let Source::Envelope(ref c) = rack.sources[0] else {
            panic!()
        };
        assert_eq!(c.at(0.75, 1.), 0.);
        assert_eq!(c.at(5.25, 1.), -0.25);
        assert_eq!(c.at(5.75, 1.), 0.25);
    }
}
