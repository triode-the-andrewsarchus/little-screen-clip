//! Published-source retirement must apply even to cached GPS metadata.
use super::*;
use crate::file_manager::{FileManager, Navigation, filesystem};
use little_clip_core::gallery_image::metadata::test_support::{cached_metadata, write_gps_jpeg};
use std::{
    sync::{atomic::AtomicBool, mpsc},
    time::Instant,
};

fn photo_fixture() -> (tempfile::TempDir, Directory) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("located.jpg");
    write_gps_jpeg(&path, *b"S\0\0\0", *b"W\0\0\0").unwrap();
    let directory = filesystem::read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
    (folder, directory)
}

fn finish_scan(locations: &mut Locations, directory: &Directory) {
    let context = egui::Context::default();
    let started = Instant::now();
    while locations.scanning() {
        locations.poll(&context, directory);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "Location scan did not finish"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn withdrawn_sources_do_not_republish_cached_locations_and_ordinary_browsing_recovers() {
    let (_folder, directory) = photo_fixture();
    let visible = [0];
    let ordinary = PreviewContext::default();
    let mut locations = Locations::default();
    locations.sync(&directory, &visible, &ordinary);
    finish_scan(&mut locations, &directory);
    assert_eq!(locations.photos[&0].coordinates, [-33.5, -70.5]);
    let entry = &directory.entries[0];
    assert_eq!(
        cached_metadata(&entry.path, entry.revision)
            .expect("Fixture requires a writable metadata cache")
            .location,
        Some([-33.5, -70.5])
    );
    let withdrawn = PreviewContext::empty_results();
    assert_eq!(
        locations
            .current_photos(&directory, &visible, &withdrawn)
            .count(),
        0
    );
    assert!(locations.sync(&directory, &visible, &withdrawn));
    finish_scan(&mut locations, &directory);
    assert!(locations.photos.is_empty());
    // The metadata cache remains usable for a deliberate ordinary-file read;
    // withdrawing a result must not become a general browsing prohibition.
    assert_eq!(
        jobs::read_header(
            &ordinary,
            &entry.path,
            entry.revision,
            &AtomicBool::new(false)
        )
        .unwrap()
        .location,
        Some([-33.5, -70.5])
    );
    locations.sync(&directory, &visible, &ordinary);
    finish_scan(&mut locations, &directory);
    assert_eq!(locations.photos[&0].coordinates, [-33.5, -70.5]);
}

#[test]
fn index_policy_loss_retires_an_admitted_location_worker_before_late_delivery() {
    let (folder, directory) = photo_fixture();
    let mut manager = FileManager::new(folder.path().into());
    manager.pending = None;
    manager.commit(directory.clone(), Navigation::New);
    let ordinary = manager.search_preview_context();
    manager
        .photo_globe
        .locations
        .sync(&directory, &[0], &ordinary);
    finish_scan(&mut manager.photo_globe.locations, &directory);
    assert_eq!(manager.photo_globe.locations.photos.len(), 1);

    let workers = little_clip_core::BackgroundJobs::new_named(1, 2, "photo-context-test");
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (cancelled_tx, cancelled_rx) = mpsc::channel();
    let task = Task::start_unbounded(&workers, move |cancelled| {
        entered_tx.send(()).unwrap();
        let _ = release_rx.recv_timeout(Duration::from_secs(5));
        let _ = cancelled_tx.send(cancelled.load(Ordering::Relaxed));
        vec![LocatedPhoto {
            index: 0,
            coordinates: [1.0, 2.0],
            orientation: 1,
        }]
    });
    manager.photo_globe.locations.pending.push_back(task);
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    manager.search.draft = ":*.jpg located;scope:recursive".into();
    manager.search.applied =
        Some(crate::file_manager::search::query::Query::parse(&manager.search.draft).unwrap());
    assert!(manager.refresh_search_policy(false));
    assert!(manager.photo_globe.locations.pending.is_empty());
    let withdrawn = manager.search_preview_context();
    assert_eq!(
        manager
            .photo_globe
            .locations
            .current_photos(&directory, &[0], &withdrawn)
            .count(),
        0
    );
    manager
        .photo_globe
        .locations
        .sync(&directory, &[0], &withdrawn);
    release_tx.send(()).unwrap();
    assert!(cancelled_rx.recv_timeout(Duration::from_secs(5)).unwrap());
    // One worker runs these jobs in order. The sentinel proves the old result
    // has passed through its actual delivery wrapper before inspecting the view.
    let sentinel = Task::start_unbounded(&workers, |_| ());
    let started = Instant::now();
    loop {
        if let Some(result) = sentinel.poll() {
            result.unwrap();
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(2));
    }
    finish_scan(&mut manager.photo_globe.locations, &directory);
    assert!(manager.photo_globe.locations.photos.is_empty());
}
#[test]
fn fully_retained_batches_complete_without_launching_empty_jobs() {
    let temp = tempfile::tempdir().unwrap();
    for index in 0..=BATCH_SIZE {
        std::fs::write(temp.path().join(format!("{index}.jpg")), []).unwrap();
    }
    let directory = crate::file_manager::filesystem::read_directory(
        temp.path(),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let indices: Vec<_> = (0..directory.entries.len()).collect();
    let mut locations = Locations::default();
    assert!(locations.sync(&directory, &indices, &PreviewContext::default()));
    locations.photos = indices
        .into_iter()
        .map(|index| {
            (
                index,
                LocatedPhoto {
                    index,
                    coordinates: [0.0, 0.0],
                    orientation: 1,
                },
            )
        })
        .collect();
    locations.poll(&egui::Context::default(), &directory);
    assert!(locations.pending.is_empty());
    assert!(!locations.scanning());
    locations.suspend();
    assert_eq!(locations.scheduled, BATCH_SIZE + 1);
}

#[test]
fn drive_policy_withdraws_cached_locations_and_allows_explicit_reads() {
    use crate::file_manager::tests::{with_drive_policy, write_drive_policy};

    with_drive_policy(|root| {
        let path = root.join("location.jpg");
        write_gps_jpeg(&path, *b"S\0\0\0", *b"W\0\0\0").unwrap();
        let cancel = AtomicBool::new(false);
        let directory = filesystem::read_directory(root, &cancel).unwrap();
        let index = directory
            .entries
            .iter()
            .position(|entry| entry.name == "location.jpg")
            .unwrap();
        let entry = &directory.entries[index];
        let ordinary = PreviewContext::default();
        for excluded in [false, true, false] {
            write_drive_policy(excluded.then(|| path.clone()).into_iter().collect());
            let mut locations = Locations::default();
            locations.sync(&directory, &[index], &ordinary);
            finish_scan(&mut locations, &directory);
            assert_eq!(locations.photos.contains_key(&index), !excluded);
            assert_eq!(
                jobs::read_header(&ordinary, &path, entry.revision, &cancel)
                    .unwrap()
                    .location,
                Some([-33.5, -70.5])
            );
        }
    });
}
