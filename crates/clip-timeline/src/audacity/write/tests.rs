use std::sync::{Arc, atomic::AtomicBool};

use crate::{Audio, Event, Kind, Label, Note, Page, Peak, Session, audacity};

use super::{Connection, blocks::BLOCK_FRAMES, check_copy, write_copy};

#[test]
fn saves_trimmed_stereo_with_shared_blocks_and_labels() {
    let rate = 44_100;
    let samples = BLOCK_FRAMES + 1;
    let pcm = Audio::planar(rate, vec![vec![0.2; samples], vec![0.4; samples]]).unwrap();
    let mut session = Session::new("Project name", rate);
    let first = session.append(pcm, "Sample", 0., None);
    let second = session.project.allocate();
    let track = &mut session.project.tracks[0];
    let clip = &mut track.clips[0];
    clip.offset = 0.25;
    clip.duration = 1.;
    clip.gain = 0.5;
    let mut copy = clip.clone();
    copy.id = second;
    copy.start = 2.;
    track.clips.push(copy);
    let lane = session.project.add_label_track("Marker lane");
    session.project.labels.push(Label {
        lane,
        band: [None; 2],
        start: 0.5,
        end: 0.7,
        title: "São Paulo".into(),
    });

    for (format, sqlite_version) in [(3, 0x0307_0000), (4, 0x0400_0001)] {
        let mut db = Connection::open_in_memory().unwrap();
        let cancel = false.into();
        write_copy(&mut db, &session, format, &cancel).unwrap();
        let version: i32 = db
            .query_row("PRAGMA main.user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, sqlite_version);
        let count: i32 = db
            .query_row("SELECT count(*) FROM main.sampleblocks", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 4);
        let tail: (usize, usize) = db
            .query_row(
                "SELECT length(summary256), length(summary64k) FROM main.sampleblocks
             WHERE length(samples) = 4 LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(tail, (256 * 12, 12));

        let root = audacity::saved(&db, &cancel).unwrap();
        let index = audacity::index(&root, &session.project.title, &cancel).unwrap();
        let track = &index.project.tracks[0];
        assert_eq!(track.clips.len(), 2);
        assert_eq!(track.clips[0].source, track.clips[1].source);
        let source = index.sources.keys().next().unwrap();
        assert_eq!(source.channels.len(), 2);
        assert_eq!(source.frames, samples as u64);
        assert_eq!(
            track.clips[0].offset,
            session.project.clip(first).unwrap().offset
        );
        assert_eq!(track.clips[0].duration, 1.);
        assert_eq!(track.clips[0].envelope.at(0.5, 1.), 0.5);
        assert_eq!(track.clips[1].start, 2.);
        let saved = &index.project.labels[0];
        assert_eq!(index.project.lane_name(&saved.lane), "Marker lane");
        let mut expected = session.project.labels[0].clone();
        expected.lane = saved.lane.clone();
        assert_eq!(index.project.labels, [expected]);
    }
}

#[test]
fn saves_editable_time_track_in_aup3_and_rejects_aup4() {
    use crate::timewarp::{Display, Interpolation, RatePoint, TimeWarp};

    let mut session = Session::new("Time Track", 44_100);
    let warp = TimeWarp::new(
        Interpolation::Linear,
        &[
            RatePoint {
                time: -0.4,
                rate: 0.8,
            },
            RatePoint {
                time: 1.,
                rate: 1.3,
            },
            RatePoint {
                time: 1.,
                rate: 0.9,
            },
        ],
    )
    .unwrap()
    .with_display(Display {
        name: "Speed curve".into(),
        range_lower: 0.6,
        range_upper: 1.7,
        log: true,
    })
    .unwrap();
    session.project.time_warp = Some(warp.clone());
    let mut db = Connection::open_in_memory().unwrap();
    let cancel = false.into();
    assert!(check_copy(&session, 4).unwrap_err().contains("time tracks"));
    write_copy(&mut db, &session, 3, &cancel).unwrap();
    let root = audacity::saved(&db, &cancel).unwrap();
    let round_trip = audacity::index(&root, "Time Track", &cancel).unwrap();
    assert_eq!(round_trip.project.time_warp, Some(warp));
    assert!(round_trip.project.warnings.is_empty());
}

#[test]
fn rejects_nonempty_destinations_and_rolls_back_cancellation_during_reads() {
    let mut existing = Connection::open_in_memory().unwrap();
    existing
        .execute_batch("CREATE TABLE own (value); INSERT INTO own VALUES (42);")
        .unwrap();
    let session = Session::new("Untouched", 44_100);
    assert!(write_copy(&mut existing, &session, 3, &false.into()).is_err());
    assert_eq!(
        existing
            .query_row("SELECT value FROM own", [], |row| row.get::<_, i32>(0))
            .unwrap(),
        42
    );

    let cancel = Arc::new(AtomicBool::new(false));
    let cancelled_by_loader = Arc::clone(&cancel);
    let page = Page::deferred(1, vec![Peak { lo: 0.25, hi: 0.25 }], move || {
        cancelled_by_loader.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(vec![0.25])
    })
    .unwrap();
    let audio = Audio::pages(44_100, vec![vec![page]]).unwrap();
    let mut session = Session::new("Cancelled", 44_100);
    session.append(audio, "Sample", 0., None);
    let mut empty = Connection::open_in_memory().unwrap();
    let error = write_copy(&mut empty, &session, 4, &cancel).unwrap_err();
    assert!(error.contains("cancelled"), "{error}");
    let pages: i32 = empty
        .query_row("PRAGMA main.page_count", [], |row| row.get(0))
        .unwrap();
    assert_eq!(pages, 0);
}

#[test]
fn reports_fades_and_non_audio_tracks_before_writing() {
    let mut session = Session::new("Needs rendering", 48_000);
    let clip = session.append(
        Audio::planar(48_000, vec![vec![0.3; 48_000]]).unwrap(),
        "Sample",
        0.,
        None,
    );
    session.project.clip_mut(clip).unwrap().fade_in = 0.2;
    assert!(check_copy(&session, 4).unwrap_err().contains("fades"));
    session.project.clip_mut(clip).unwrap().fade_in = 0.;
    session.project.add_track(crate::Kind::Bus, "Bus");
    assert!(check_copy(&session, 4).unwrap_err().contains("routing"));
}

#[test]
fn reopens_note_and_audio_tracks_from_the_binary_database() {
    let mut session = Session::new("Notes and audio", 48_000);
    session.project.clock.meter = [6, 8];
    session.append(
        Audio::planar(48_000, vec![vec![0.25; 480]]).unwrap(),
        "Audio",
        0.,
        None,
    );
    let id = session.project.add_track(Kind::Instrument, "Notes");
    let mut note = Note::new(session.project.allocate(), -0.25, 0.5, 60, 96.0 / 127.0);
    note.channel = 2;
    let track = session.project.track_mut(id).unwrap();
    track.mute = true;
    track.sequence.notes.push(note);
    track.sequence.events.push(Event {
        beat: -0.5,
        data: vec![0xc2, 7],
    });

    let cancel = AtomicBool::new(false);
    for format in [3, 4] {
        let mut db = Connection::open_in_memory().unwrap();
        write_copy(&mut db, &session, format, &cancel).unwrap();
        let saved = audacity::saved(&db, &cancel).unwrap();
        let raw = saved.named("notetrack").next().unwrap();
        assert_eq!(raw.attr("offset").unwrap().parse::<f64>().unwrap(), -0.25);
        assert!(
            raw.attr("data")
                .unwrap()
                .starts_with("#offset 0\n#track 0\n")
        );
        let reopened = audacity::load(db, "", &cancel).unwrap();
        assert_eq!(reopened.project.clock.meter, [6, 8]);
        assert!(reopened.project.warnings.is_empty());
        assert_eq!(reopened.project.tracks[0].kind, Kind::Audio);
        let track = &reopened.project.tracks[1];
        assert_eq!(
            (track.kind, track.name.as_str(), track.mute),
            (Kind::Instrument, "Notes", true)
        );
        let [note] = track.sequence.notes.as_slice() else {
            panic!("expected one note")
        };
        assert_eq!(
            (note.beat, note.length, note.channel, note.key),
            (-0.25, 0.5, 2, 60)
        );
        assert_eq!(note.velocity, 96.0 / 127.0);
        assert_eq!(
            track.sequence.events,
            session.project.tracks[1].sequence.events
        );
        let media = reopened.media.values().next().unwrap();
        let mut samples = [0.0; 480];
        media.read(0, 0, &mut samples).unwrap();
        assert_eq!(samples, [0.25; 480]);
    }

    session.project.master = 0.5;
    assert!(check_copy(&session, 4).unwrap_err().contains("master gain"));
}

#[test]
fn copy_retains_both_sides_of_stretched_envelope_jumps_and_track_fader_ramps() {
    use crate::{Curve, PanLaw, Point, Shape};
    let mut session = Session::new("Gain", 48000);
    let id = session.append(
        Audio::planar(48000, vec![vec![0.25; 96000]]).unwrap(),
        "Splice",
        4.,
        None,
    );
    let t = &mut session.project.tracks[0];
    t.pan_law = PanLaw::Balance;
    let c = &mut t.clips[0];
    c.stretch = 2.;
    c.offset = 0.25;
    c.duration = 3.;
    c.gain = 0.5;
    c.envelope = Curve {
        shape: Shape::Log,
        points: vec![
            Point::new(0., 1.),
            Point::new(0.75, 0.25),
            Point::new(0.75, 1.),
            Point::new(1.75, 0.5),
        ],
    };
    let cancel = false.into();
    for shape in [Shape::Log, Shape::Hold] {
        session.project.tracks[0].volume = Curve {
            shape,
            points: vec![
                Point::new(2., 0.5),
                Point::new(5., 1.),
                Point::new(5., 0.75),
                Point::new(5.5, 1.25),
                Point::new(8., 1.),
            ],
        };
        for format in [3, 4] {
            let mut db = Connection::open_in_memory().unwrap();
            write_copy(&mut db, &session, format, &cancel).unwrap();
            let saved = audacity::load(db, "", &cancel).unwrap();
            let c = session.project.clip(id).unwrap();
            let copy = &saved.project.tracks[0].clips[0];
            let fader = &session.project.tracks[0].volume;
            for delta in [0., 0.4, 0.9999, 1., 1.0001, 1.3, 1.5, 2., 2.999] {
                let source = c.offset + delta / c.stretch;
                let expected = c.envelope.at(source, 1.) * c.gain * fader.at(c.start + delta, 1.);
                assert!(
                    (copy.envelope.at(source, 1.) - expected).abs() < 1e-6,
                    "{shape:?} at {delta}"
                );
            }
        }
    }
    session.project.tracks[0].volume.shape = Shape::Linear;
    assert!(
        check_copy(&session, 4)
            .unwrap_err()
            .contains("interpolation")
    );
    session.project.tracks[0].volume = Curve::default();
    assert!(check_copy(&session, 4).is_ok());
    session
        .project
        .clip_mut(id)
        .unwrap()
        .envelope
        .points
        .insert(2, Point::new(0.75, 0.8));
    assert!(check_copy(&session, 4).unwrap_err().contains("envelope"));
}

#[test]
fn identical_names_empty_tracks_and_partial_spectral_labels_keep_their_places() {
    let mut session = Session::new("Labels", 48000);
    let above = session.project.add_label_track("Band");
    session.append(
        Audio::planar(48000, vec![vec![0.; 480]]).unwrap(),
        "Room",
        0.,
        None,
    );
    session.project.add_label_track("Empty");
    let below = session.project.add_label_track("Band");
    for (lane, band) in [
        (below, [None, Some(760.)]),
        (above, [Some(120.), Some(360.)]),
    ] {
        session.project.labels.push(Label {
            start: 0.,
            end: 0.01,
            title: "Noise".into(),
            lane,
            band,
        });
    }
    let cancel = AtomicBool::new(false);
    for format in [3, 4] {
        let mut db = Connection::open_in_memory().unwrap();
        write_copy(&mut db, &session, format, &cancel).unwrap();
        let project = audacity::load(db, "", &cancel).unwrap().project;
        let names: Vec<_> = project
            .label_tracks
            .iter()
            .map(|t| (t.name.as_str(), t.after))
            .collect();
        assert_eq!(names, [("Band", 0), ("Empty", 1), ("Band", 1)]);
        assert_eq!(project.labels.len(), 2);
        for (i, n) in [(0, 0), (1, 2)] {
            assert_eq!(
                project.labels[i].lane,
                crate::LabelLane::Track(project.label_tracks[n].id)
            );
            assert_eq!(project.labels[i].band, session.project.labels[1 - i].band);
        }
    }
}

#[test]
fn tempo_metadata_survives_without_double_stretching_trimmed_sources() {
    use crate::{Anchor, ClipTempo};
    let mut session = Session::new("Tempo", 48000);
    let id = session.append(
        Audio::planar(48000, vec![vec![0.1; 48000]]).unwrap(),
        "Splice",
        1.,
        None,
    );
    let cancel = false.into();
    for anchor in [Anchor::Beat, Anchor::Stretch] {
        let c = session.project.clip_mut(id).unwrap();
        c.stretch = 1.5;
        c.offset = 0.125;
        c.duration = 0.75;
        c.tempo = ClipTempo {
            anchor,
            source: Some(90.),
            playback: Some(120.),
        };
        let tempo = c.tempo;
        for format in [3, 4] {
            let mut db = Connection::open_in_memory().unwrap();
            write_copy(&mut db, &session, format, &cancel).unwrap();
            let saved = audacity::saved(&db, &cancel).unwrap();
            let row = saved
                .named("wavetrack")
                .next()
                .unwrap()
                .named("waveclip")
                .next()
                .unwrap();
            assert_eq!(
                row.attr("clipStretchRatio")
                    .unwrap()
                    .parse::<f64>()
                    .unwrap(),
                2.
            );
            let mut p = audacity::load(db, "", &cancel).unwrap().project;
            let copy = &p.tracks[0].clips[0];
            if format == 4 {
                assert_eq!(copy.tempo, tempo);
            }
            assert_eq!(
                (copy.start, copy.stretch, copy.duration, copy.offset),
                (1., 1.5, 0.75, 0.125)
            );
            p.set_bpm(60.).unwrap();
            let copy = &p.tracks[0].clips[0];
            assert_eq!(copy.start, 2.);
            let follow = anchor == Anchor::Stretch || format == 3;
            assert_eq!(copy.duration, if follow { 1.5 } else { 0.75 });
            assert_eq!(copy.source_end(), 0.625);
        }
    }
}

#[test]
fn builtin_stacks_keep_order_bypass_and_voice_setting_on_both_project_versions() {
    use crate::audacity::{Builtin, Effect, EffectChain};
    for version in [3, 4] {
        let mut s = Session::new("Realtime FX", 48_000);
        let pcm = Audio::planar(48_000, vec![vec![0.3; 480]; 2]).unwrap();
        s.append(pcm, "Stereo", 0., None);
        let chain = EffectChain {
            active: true,
            entries: Builtin::ALL
                .into_iter()
                .map(|kind| Effect {
                    kind,
                    version,
                    active: kind != Builtin::Compressor,
                    parameters: [("Gain".to_string(), "-2.75".to_string())].into(),
                })
                .collect(),
        };
        let track = &mut s.project.tracks[0];
        track.effects = crate::effects::Rack::import(chain.clone(), 48_000);
        track.clips[0].pitch_mode = crate::PitchMode::Voice;
        track.clips[0].cents = 507.;
        s.project.master_effects = crate::effects::Rack::import(
            EffectChain {
                active: false,
                ..chain.clone()
            },
            48_000,
        );
        let mut db = Connection::open_in_memory().unwrap();
        write_copy(&mut db, &s, version, &false.into()).unwrap();
        let project = audacity::load(db, "Reload", &false.into()).unwrap().project;
        assert_eq!(project.master_effects, s.project.master_effects);
        assert!(project.master_effects.enabled().next().is_none());
        assert_eq!(project.tracks[0].effects.audacity(48_000).unwrap(), chain);
        assert_eq!(
            project.tracks[0].clips[0].pitch_mode,
            crate::PitchMode::Voice
        );
    }
}
