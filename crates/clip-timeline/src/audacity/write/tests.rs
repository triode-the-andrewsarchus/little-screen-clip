use std::sync::{Arc, atomic::AtomicBool};

use crate::{Audio, Label, Page, Peak, Session, audacity};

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
    session.project.labels.push(Label {
        lane: "Marker lane".into(),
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
        assert_eq!(index.project.labels, session.project.labels);
    }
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
