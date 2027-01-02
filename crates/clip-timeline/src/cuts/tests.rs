use super::*;
use crate::{Audio, Id, Section, Session, audacity, native};
use std::sync::Arc;

fn stereo() -> (Session, Id) {
    let mut session = Session::new("Hidden edit", 48000);
    let stereo = |value| Audio::planar(48000, vec![vec![0.; 48000], vec![value; 48000]]).unwrap();
    let id = session.append(stereo(0.), "survivor", 2., None);
    let mut cuts: Arc<[CutLine]> = Arc::default();
    for (name, sample) in [("inner", 0.25), ("outer", 0.75)] {
        let source = session.project.allocate();
        session.media.insert(source, stereo(sample).into());
        let mut removed = Clip::new(0, source, name, 0., 0.625);
        removed.offset = 0.125;
        removed.cuts = cuts;
        cuts = [CutLine::new(0.5, 1., removed)].into();
    }
    session.project.clip_mut(id).unwrap().cuts = cuts;
    (session, id)
}

#[test]
fn both_audacity_versions_keep_the_actual_hidden_samples_and_stretched_splice() {
    let (mut s, id) = stereo();
    let c = s.project.clip_mut(id).unwrap();
    c.trim(2.25, 3., 1.);
    c.set_stretch(2.);
    let cancel = false.into();
    for format in [3, 4] {
        let mut db = rusqlite::Connection::open_in_memory().unwrap();
        audacity::write::write_copy(&mut db, &s, format, &cancel).unwrap();
        let r = audacity::load(db, "reopened", &cancel).unwrap();
        assert_eq!(r.media.len(), 3);
        assert!(
            r.project
                .warnings
                .iter()
                .any(|w| w.contains("stereo cut lines"))
        );
        let track = &r.project.tracks[0];
        assert_eq!(track.clips.len(), 1);
        let clip = &track.clips[0];
        assert_eq!(clip.timeline_time(clip.cuts[0].at), 2.75);
        assert_eq!(clip.cuts[0].duration(clip), 1.25);
        let mut values = vec![];
        for part in clip.family() {
            let mut pcm = [0.];
            r.media[&part.source].read(1, 0, &mut pcm).unwrap();
            values.push((part.name.as_str(), pcm[0]));
        }
        assert_eq!(values, [("survivor", 0.), ("outer", 0.75), ("inner", 0.25)]);
    }
}

#[test]
fn native_document_and_paste_retain_dependencies_when_the_original_was_removed() {
    let (s, id) = stereo();
    let mut bytes = Vec::new();
    native::save(&s, &mut bytes, &false.into()).unwrap();
    let saved = native::load(
        bytes.len() as u64,
        move |offset, out| {
            let i = offset as usize;
            out.copy_from_slice(&bytes[i..i + out.len()]);
            Ok(())
        },
        &false.into(),
    )
    .unwrap();
    assert_eq!(saved.project, s.project);
    let section = Section::clip(saved.into(), id).unwrap();
    let mut cut = section.cut().unwrap();
    cut.release_unused_media();
    assert!(cut.media.is_empty());
    let mut pasted = section.paste(&cut, 1., false, None).unwrap().session;
    pasted.release_unused_media();
    pasted.validate().unwrap();
    assert_eq!(pasted.media.len(), 3);
}

#[test]
fn splitting_and_cutting_spans_do_not_duplicate_hidden_content() {
    let (mut s, id) = stereo();
    let right = s.project.split(id, 2.5).unwrap();
    assert!(s.project.clip(id).unwrap().cuts.is_empty());
    assert_eq!(s.project.clip(right).unwrap().cuts.len(), 1);
    let (mut s, id) = stereo();
    s.project.clip_mut(id).unwrap().reverse = true;
    let section = Section::range(s.into(), 2.25..2.75).unwrap();
    let mut cut = section.cut().unwrap();
    cut.release_unused_media();
    assert_eq!(cut.media.len(), 1);
    let pasted = section.paste(&cut, 4., false, None).unwrap();
    let clip = pasted.session.project.clip(pasted.clips[0]).unwrap();
    assert_eq!(clip.timeline_time(clip.cuts[0].at), 4.25);
}

#[test]
fn reject_damaged_cut_metadata_before_output() {
    let (mut s, id) = stereo();
    let clip = s.project.clip_mut(id).unwrap();
    Arc::make_mut(&mut clip.cuts)[0].at = 1.2;
    assert!(s.validate().is_err());
    assert!(audacity::write::check_copy(&s, 4).is_err());
    let clip = s.project.clip_mut(id).unwrap();
    Arc::make_mut(&mut clip.cuts)[0].parent_stretch = f64::NAN;
    assert!(s.project.validate().is_err());
}

#[test]
fn nested_limit_round_trips_and_deeper_trees_fail_validation() {
    let (mut s, id) = stereo();
    let mut region = s.project.clip(id).unwrap().clone();
    region.cuts = Arc::default();
    let wrap = |c: Clip| {
        let mut parent = c.clone();
        parent.cuts = [CutLine::new(0.5, 1., c)].into();
        parent
    };
    for _ in 0..MAX_DEPTH {
        region = wrap(region);
    }
    *s.project.clip_mut(id).unwrap() = region.clone();
    let mut bytes = Vec::new();
    native::save(&s, &mut bytes, &false.into()).unwrap();
    let saved = native::load(
        bytes.len() as u64,
        move |offset, out| {
            let i = offset as usize;
            out.copy_from_slice(&bytes[i..i + out.len()]);
            Ok(())
        },
        &false.into(),
    )
    .unwrap();
    assert_eq!(
        saved.project.clip(id).unwrap().family().count(),
        MAX_DEPTH + 1
    );
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    audacity::write::write_copy(&mut db, &s, 4, &false.into()).unwrap();
    let db = audacity::load(db, "depth", &false.into()).unwrap();
    assert_eq!(
        db.project.tracks[0].clips[0].family().count(),
        MAX_DEPTH + 1
    );
    *s.project.clip_mut(id).unwrap() = wrap(region);
    assert!(s.validate().is_err());
}

#[test]
fn restore_preserves_an_inner_cut_and_allowed_gap() {
    let (mut s, id) = stereo();
    let (_, take) = s.project.restore_cut(id, 0).unwrap();
    let row = &s.project.tracks[0].clips;
    assert_eq!(row.len(), 3);
    assert_eq!(row[0].end(), 2.5);
    assert_eq!(row[1].id, take);
    assert_eq!(row[1].start, 2.5);
    assert_eq!(row[1].end(), 3.125);
    assert_eq!(row[2].start, 3.125);
    assert_eq!(row[2].source_time(row[2].start), 0.5);
    assert!(row[0].cuts.is_empty() && row[2].cuts.is_empty());
    assert_eq!(row[1].cuts.len(), 1);
    assert_eq!(row[1].timeline_time(row[1].cuts[0].at), 2.875);
    s.validate().unwrap();
}

#[test]
fn overlapping_or_trimmed_cut_is_extractable_without_leaking_into_playback() {
    let (mut s, id) = stereo();
    s.project.duplicate(id, 3., false).unwrap();
    let before = s.project.clone();
    assert!(s.project.restore_cut(id, 0).is_err());
    assert_eq!(s.project, before);
    let clip = s.project.clip_mut(id).unwrap();
    clip.reverse = true;
    clip.trim(2., 2.25, 1.);
    clip.set_stretch(1.5);
    let original = s.project.tracks.clone();
    assert!(s.project.restore_cut(id, 0).is_err());
    let (track, child) = s.project.extract_cut(id, 0).unwrap();
    assert_eq!(s.project.tracks[..1], original);
    assert!(s.project.track(track).unwrap().mute);
    let c = s.project.clip(child).unwrap();
    assert_eq!(c.start, 2.75);
    assert_eq!(c.stretch, 1.5);
    assert!(c.reverse);
    assert_eq!(c.cuts.len(), 1);
    s.validate().unwrap();
}

#[test]
fn two_splices_at_the_same_time_recover_only_the_chosen_clip() {
    let (mut s, id) = stereo();
    let c = s.project.clip_mut(id).unwrap();
    c.cuts = [c.cuts[0].clone(), c.cuts[0].clone()].into();
    Arc::make_mut(&mut c.cuts)[1].region.name = "second".into();
    c.reverse = true;
    let (_, take) = s.project.restore_cut(id, 1).unwrap();
    assert_eq!(s.project.clip(take).unwrap().name, "second");
    let clips = &s.project.tracks[0].clips;
    assert!(clips[0].cuts.is_empty());
    assert_eq!(clips[2].cuts.len(), 1);
    assert_eq!(clips[2].cuts[0].name(), "outer");
    s.validate().unwrap();
}
