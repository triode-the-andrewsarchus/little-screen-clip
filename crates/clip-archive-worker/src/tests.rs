use super::*;

fn comic(extension: &str) -> File {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../clip-file-manager/tests/fixtures");
    File::open(directory.join(format!("comic.{extension}"))).unwrap()
}

#[test]
fn list_one_and_all_keep_the_original_member_order_and_payload_bounds() {
    for (extension, kind) in [("cb7", "7z"), ("cbr", "rar"), ("cbt", "tar")] {
        let read = |request, budget| {
            let mut out = Vec::new();
            scan(
                &mut open(comic(extension), kind)?,
                request,
                budget,
                &mut out,
            )?;
            Ok::<_, Box<dyn std::error::Error>>(out)
        };
        let headers = read(Selection::List, 0).unwrap();
        let mut rows = headers.split_inclusive(|b| *b == b'\n');
        let first = rows.next().unwrap();
        let second = rows.next().unwrap();
        let last = rows.next().unwrap();
        assert!(rows.next().is_none());
        assert_eq!(second, b"[\"page2.png\",false,7211]\n");
        let page = read(Selection::One(1), 7211).unwrap();
        let image = page
            .strip_prefix(first)
            .unwrap()
            .strip_prefix(second)
            .unwrap()
            .strip_suffix(last)
            .unwrap();
        assert!(image.starts_with(b"\x89PNG"));
        assert_eq!(image.len(), 7211);
        assert!(read(Selection::One(1), 7210).is_err());
        let total = 7260 + 7211 + 6431;
        let all = read(Selection::All, total).unwrap();
        assert_eq!(all.len(), headers.len() + total as usize);
        let offset = first.len() + 7260 + second.len();
        assert_eq!(&all[offset..offset + image.len()], image);
        assert!(read(Selection::All, total - 1).is_err());
        assert!(open(comic(extension), "cab").is_err());
    }
}

#[test]
fn a_plain_tar_or_other_archive_is_not_an_identified_compressed_stream() {
    for extension in ["cb7", "cbr", "cbt"] {
        for kind in ["gz", "bz2", "xz", "zst", "tgz", "tbz2", "txz", "tzst"] {
            assert!(
                open(comic(extension), kind).is_err(),
                "{extension} as {kind}"
            );
        }
    }
}

#[test]
fn only_ordinary_unencrypted_entries_with_known_sizes_are_accepted() {
    let mut entry = Entry::new();
    entry.set_pathname("story");
    entry.set_filetype(AE_IFREG);
    let mut names = 100;
    assert!(header(&entry, &mut names).is_err());
    entry.set_size(128);
    entry.set_is_metadata_encrypted(true);
    assert!(header(&entry, &mut names).is_err());
    entry.set_is_metadata_encrypted(false);
    entry.set_is_data_encrypted(true);
    assert!(header(&entry, &mut names).is_err());
    entry.set_is_data_encrypted(false);
    entry.set_filetype(archive::entry::AE_IFIFO);
    assert!(header(&entry, &mut names).is_err());
    entry.set_filetype(AE_IFREG);
    assert_eq!(header(&entry, &mut names).unwrap(), ("story", false, 128));
    entry.set_nlink(2);
    assert!(header(&entry, &mut names).is_err());
    entry.set_nlink(1);
    entry.set_hardlink("other");
    assert!(header(&entry, &mut names).is_err());
    let mut link = Entry::new();
    link.set_pathname("link");
    link.set_filetype(AE_IFREG);
    link.set_size(0);
    link.set_symlink("other");
    assert!(header(&link, &mut names).is_err());
}

#[test]
fn names_preserve_strict_utf8_and_obey_individual_and_aggregate_limits() {
    let mut entry = Entry::new();
    entry.set_filetype(AE_IFDIR);
    entry.set_size(0);
    let mut budget = 10_000;
    entry.set_pathname(b"\xff");
    assert!(header(&entry, &mut budget).is_err());
    entry.set_pathname("a".repeat(4097));
    assert!(header(&entry, &mut budget).is_err());
    entry.set_pathname("ä");
    let mut budget = 3;
    assert_eq!(header(&entry, &mut budget).unwrap(), ("ä", true, 0));
    assert_eq!(budget, 1);
    assert!(header(&entry, &mut budget).is_err());
}
