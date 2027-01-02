use super::*;
use clip_timeline::Audio;
use rusqlite::Connection;
use std::{
    fs,
    io::{Seek, SeekFrom},
    os::unix::{ffi::OsStrExt, fs::symlink},
};

#[test]
fn passive_inspection_leaves_the_cursor_and_sidecars_alone() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("editable.aup4");
    let cancel = AtomicBool::new(false);
    let mut db = Connection::open(&path).unwrap();
    let mut project = Session::new("Inspected", 48_000);
    project.append(
        Audio::planar(48_000, vec![vec![0.5; 256]]).unwrap(),
        "Clip",
        0.,
        None,
    );
    audacity::write::write_copy(&mut db, &project, 4, &cancel).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL").unwrap();
    drop(db);
    let sidecar = path.with_extension("aup4-wal");
    fs::write(&sidecar, b"untouched sidecar").unwrap();

    let mut file = File::open(&path).unwrap();
    file.seek(SeekFrom::Start(91)).unwrap();
    let index = inspect(&file, "Given title", &cancel).unwrap();
    assert_eq!(file.stream_position().unwrap(), 91);
    assert_eq!(index.project.title, "Inspected");
    assert_eq!(index.project.tracks[0].clips[0].name, "Clip");
    assert_eq!(fs::read(sidecar).unwrap(), b"untouched sidecar");
    assert!(!path.with_extension("aup4-shm").exists());
}

#[test]
fn legacy_blocks_stay_in_a_losslessly_named_directory_and_refuse_symlinks() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory
        .path()
        .join(std::ffi::OsStr::from_bytes(b"n\xe9ame.aup"));
    let project = br#"<project rate="44100"><wavetrack name="A">
        <waveclip offset="0"><sequence numsamples="2">
            <waveblock start="0"><simpleblockfile filename="e000055a.au"/></waveblock>
        </sequence></waveclip></wavetrack></project>"#;
    fs::write(&path, project).unwrap();
    let shard = directory
        .path()
        .join(std::ffi::OsStr::from_bytes(b"n\xe9ame_data"))
        .join("e00/d00");
    fs::create_dir_all(&shard).unwrap();
    let filename = shard.join("e000055a.au");
    let mut audio = b".snd".to_vec();
    for word in [24u32, 4, 3, 44_100, 1] {
        audio.extend(word.to_be_bytes());
    }
    audio.extend([0x40, 0x00, 0xC0, 0x00]);
    fs::write(&filename, &audio).unwrap();
    let cancel = AtomicBool::new(false);
    assert_eq!(open(&path, &cancel).unwrap().media.len(), 1);
    let outside = directory.path().join("another.au");
    fs::rename(&filename, &outside).unwrap();
    symlink(&outside, &filename).unwrap();
    assert!(inspect(&File::open(&path).unwrap(), "Preview", &cancel).is_ok());
    assert!(open(&path, &cancel).is_err());
}

#[test]
fn stale_editor_revision_is_rejected_before_opening_content() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.aup");
    fs::write(&path, b"<project/>").unwrap();
    let source = FileSource::capture(&path).unwrap();
    fs::rename(&path, directory.path().join("before.aup")).unwrap();
    fs::write(&path, b"<project/>").unwrap();
    let error = open_checked(&path, Some(&source), &ReadCheck::default(), &false.into())
        .err()
        .unwrap();
    assert!(error.contains("changed"), "{error}");
}

#[test]
#[ignore = "Set LITTLE_CLIP_TEST_AUDACITY to a private folder containing rich-3.aup3 and rich-4.aup4"]
fn opens_saved_audacity_fixtures_and_decodes_audio() {
    let root = std::path::PathBuf::from(std::env::var_os("LITTLE_CLIP_TEST_AUDACITY").unwrap());
    for name in ["rich-3.aup3", "rich-4.aup4"] {
        let path = root.join(name);
        let cancel = AtomicBool::new(false);
        let project = open(&path, &cancel).unwrap();
        assert_eq!(project.project.tracks.len(), 2);
        assert_eq!(project.project.labels.len(), 2);
        assert_eq!(project.project.tracks[0].gain, 1.);
        let clip = &project.project.tracks[0].clips[0];
        let audio = project.media.get(&clip.source).unwrap();
        let mut samples = [0.; 256];
        audio.read(1, 0, &mut samples).unwrap();
        assert!(samples.iter().any(|sample| sample.abs() > 0.1));
    }
}

#[test]
fn editor_never_silently_uses_an_older_commit_while_a_wal_is_active() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("project.aup3");
    let wal = path.with_extension("aup3-wal");
    let shm = path.with_extension("aup3-shm");
    let cancel = AtomicBool::new(false);
    let mut db = Connection::open(&path).unwrap();
    let project = Session::new("First", 48000);
    audacity::write::write_copy(&mut db, &project, 3, &cancel).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; PRAGMA wal_checkpoint(TRUNCATE);",
    )
    .unwrap();
    // Commit a second saved document without checkpointing the first.
    let mut other = Connection::open_in_memory().unwrap();
    let mut revised = Session::new("Second", 44100);
    revised
        .project
        .add_track(clip_timeline::Kind::Audio, "New take");
    audacity::write::write_copy(&mut other, &revised, 3, &cancel).unwrap();
    let (dict, doc): (Vec<u8>, Vec<u8>) = other
        .query_row("SELECT dict, doc FROM project", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    db.execute("UPDATE project SET dict = ?1, doc = ?2", [dict, doc])
        .unwrap();
    let bytes = || [&path, &wal, &shm].map(|p| fs::read(p).unwrap());
    let before = bytes();
    assert!(!before[1].is_empty());
    let link = directory.path().join("alias.aup3");
    symlink(&path, &link).unwrap();
    let err = open(&link, &cancel).err().unwrap();
    assert!(err.contains("-wal"), "{err}");
    assert!(
        inspect(&File::open(&path).unwrap(), "Preview", &cancel)
            .unwrap()
            .project
            .tracks
            .is_empty()
    );
    assert_eq!(bytes(), before);
    drop(db);
    assert_eq!(
        open(&link, &cancel).unwrap().project.tracks[0].name,
        "New take"
    );
}

#[test]
fn editor_never_follows_a_journal_link_and_tolerates_empty_regular_wals() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("scratch.aup4");
    let wal = path.with_extension("aup4-wal");
    let journal = path.with_extension("aup4-journal");
    let cancel = AtomicBool::new(false);
    let mut db = Connection::open(&path).unwrap();
    audacity::write::write_copy(&mut db, &Session::new("", 48000), 4, &cancel).unwrap();
    drop(db);
    fs::write(&wal, []).unwrap();
    assert_eq!(open(&path, &cancel).unwrap().project.title, "scratch");
    symlink(&wal, &journal).unwrap();
    let err = open(&path, &cancel).err().unwrap();
    assert!(err.contains("-journal"), "{err}");
    assert!(journal.is_symlink());
}
