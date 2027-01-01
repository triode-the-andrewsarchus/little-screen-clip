use super::*;

const FILES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../clip-file-manager/tests/fixtures"
);
const CORE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../little-clip-core/tests/fixtures"
);
const FORMATS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../clip-file-formats/tests/fixtures"
);

#[test]
fn classification_covers_archive_aliases_and_leaves_specialized_files_alone() {
    for name in [
        "book.epub",
        "book.fb2",
        "comic.cbz",
        "comic.CBT",
        "comic.cb7",
        "comic.cbr",
        "set.zip",
        "set.TAR",
        "set.tAr.Gz",
        "set.tar.bz2",
        "set.tar.xz",
        "set.tar.zst",
        "set.tgz",
        "set.tbz",
        "set.tbz2",
        "set.txz",
        "set.tzst",
        "set.7z",
        "set.rar",
        "set.cab",
        "set.cpio",
        "set.lha",
        "set.lzh",
        "data.gz",
        "data.bz2",
        "data.xz",
        "data.zst",
    ] {
        assert!(candidate(Path::new(name)), "{name}");
    }
    for name in ["book.mobi", "data.torrent", "font.psf.gz", "data.tgz.txt"] {
        assert!(!candidate(Path::new(name)), "{name}");
    }
}

#[test]
fn books_show_saved_content_and_zip_comics_show_a_raster_cover() {
    let cancel = AtomicBool::new(false);
    for path in [
        Path::new(CORE).join("ebooks/journey.epub"),
        Path::new(FORMATS).join("harbor.fb2"),
    ] {
        assert!(load(&path, &cancel).is_some(), "{}", path.display());
    }
    let path = Path::new(FILES).join("comic.cbz");
    assert!(matches!(load(&path, &cancel), Some(Preview::Page(_))));

    let root = tempfile::tempdir().unwrap();
    let zip = root.path().join("archive.zip");
    std::fs::copy(&path, &zip).unwrap();
    let Some(Preview::Summary(summary)) = load(&zip, &cancel) else {
        panic!("expected an archive member summary");
    };
    assert!(summary.rows.iter().any(|(_, value)| value == "page2.png"));
    assert!(load(&zip, &AtomicBool::new(true)).is_none());
    std::fs::write(&zip, b"not an archive").unwrap();
    assert!(load(&zip, &cancel).is_none());
}

#[test]
#[ignore = "requires the bundled clip-archive-worker alongside the test executable"]
fn packed_comics_render_covers_from_tar_rar_and_sevenzip() {
    let cancel = AtomicBool::new(false);
    for name in ["comic.cbt", "comic.cbr", "comic.cb7"] {
        let path = Path::new(FILES).join(name);
        assert!(
            matches!(load(&path, &cancel), Some(Preview::Page(_))),
            "{name}"
        );
    }
}

#[test]
#[ignore = "requires the bundled clip-archive-worker alongside the test executable"]
fn compressed_stream_card_reports_the_decoded_size_and_source_name() {
    // gzip encoding of "Harbor log".
    let bytes = b"\x1f\x8b\x08\0\0\0\0\0\x02\xff\xf3\x48\x2c\x4a\xca\x2f\x52\xc8\xc9\x4f\x07\0\x2d\x61\x5f\x7d\x0a\0\0\0";
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("harbor.txt.gz");
    std::fs::write(&path, bytes).unwrap();
    let cancel = AtomicBool::new(false);
    let Some(Preview::Summary(summary)) = load(&path, &cancel) else {
        panic!("expected a compressed stream summary");
    };
    assert_eq!(summary.rows[0].1, "harbor.txt");
    assert_eq!(summary.rows[1].1, format_size(10));
    let renamed = root.path().join("harbor.txt.xz");
    std::fs::write(&renamed, bytes).unwrap();
    assert!(load(&renamed, &cancel).is_none());
}

#[test]
fn an_ordinal_reply_contains_the_declared_payload_and_header() {
    let member = Member::new(1, "page2.png", false, 5).unwrap().unwrap();
    assert_eq!(
        selected_member(
            b"[\"page1.png\",false,7]\n[\"page2.png\",false,5]\n12345",
            &member
        ),
        Some(b"12345".as_slice())
    );
    assert!(
        selected_member(
            b"[\"page1.png\",false,7]\n[\"page3.png\",false,5]\n12345",
            &member
        )
        .is_none()
    );
    assert!(
        selected_member(
            b"[\"page1.png\",false,7]\n[\"page2.png\",false,5]\n123",
            &member
        )
        .is_none()
    );
}

#[test]
fn archive_members_cannot_use_absolute_traversing_or_mixed_paths() {
    for name in [
        "/outside.txt",
        "../outside.txt",
        "room/../outside.txt",
        "room\\inside.txt",
    ] {
        assert!(Member::new(0, name, false, 0).is_err(), "{name}");
    }
    let first = Member::new(0, "./room/inside.txt", false, 0)
        .unwrap()
        .unwrap();
    let duplicate = Member::new(1, "room/inside.txt", false, 0)
        .unwrap()
        .unwrap();
    assert!(archive_preview("Archive", vec![first, duplicate], false, |_| None).is_none());
    assert!(!comic_page_name("__MACOSX/._page0.png"));
    assert!(!comic_page_name("room/.page0.png"));
}
