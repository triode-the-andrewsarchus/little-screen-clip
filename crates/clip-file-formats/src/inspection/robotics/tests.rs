use super::*;
#[test]
fn future_events_are_never_filled_in_from_a_later_sensor_frame() {
    let token = &false.into();
    let mut c = Collector::new(false, token);
    let channel = c.topic("battery", "std_msgs/Float64", "ros1").unwrap();
    for (time, val) in [(200, 8.5f64), (0, 0.), (100, 7.25)] {
        c.message(channel, time, None, &val.to_le_bytes()).unwrap();
    }
    let rec = c.finish().unwrap();
    let topic = &rec.topics[0];
    assert_eq!(topic.at(150), Some(1));
    assert_eq!(topic.samples[1].value(0), Some(7.25));
    assert!(
        rec.inspect("ROS")
            .report
            .summary
            .starts_with("1 topic · 3 messages · ")
    );
}

use super::super::fixture;
use std::{fs, os::unix::fs::symlink};

#[test]
fn mcap_keeps_distinct_source_and_log_clocks_across_four_sensors() {
    let mut f = fixture("rover.mcap");
    let doc = super::super::read(&mut f, "mcap", &false.into()).unwrap();
    let Visual::Recording(r) = doc.report.visual else {
        panic!()
    };
    assert_eq!((r.messages, r.topics.len()), (42, 4));
    assert_eq!(r.topics[r.primary].name, "/camera");
    let [camera, joints, scan, tf] = r.topics.as_slice() else {
        panic!()
    };
    let cursor = r.interval[0] + 503_000_000;
    assert_eq!(camera.at(cursor), Some(1));
    assert_eq!(joints.at(cursor), Some(2));
    assert_eq!(scan.at(cursor), Some(2));
    assert_eq!(tf.at(cursor), Some(2));
    assert_eq!(joints.samples[2].value(0), Some(0.5));
    assert_eq!(joints.samples[2].source_time, Some(cursor - 4_000_000));
    assert!(joints.fields.iter().any(|key| key == "left · velocity"));
    assert_eq!(tf.samples[2].value(1), Some(0.9));
    let Some(Frame::Image(image)) = &camera.samples[1].frame else {
        panic!()
    };
    assert_eq!((image.width, image.height), (40, 24));
    let Some(Frame::Points(points)) = &scan.samples[2].frame else {
        panic!()
    };
    assert_eq!(points.len(), 91);
    assert!(
        project(points, 0.5, 1.3)
            .iter()
            .all(|(xy, _)| xy.iter().all(|v| (0.0..=1.).contains(v)))
    );
}

#[test]
fn indexed_bag_uses_log_time_and_enforces_declared_bounds() {
    let data = include_bytes!("../../../tests/fixtures/rover.bag");
    let token = &false.into();
    let mut c = Collector::new(true, token);
    bag::read(&mut fixture("rover.bag"), &mut c).unwrap();
    let r = c.finish().unwrap();
    assert_eq!(r.interval, [100_000_000_000, 109_750_000_000]);
    assert_eq!(r.topics[0].samples[0].value(0), Some(12.6));
    assert_eq!(r.topics[0].frequency(), 4.);
    let short = tempfile::NamedTempFile::new().unwrap();
    fs::write(short.path(), &data[..4109]).unwrap();
    assert!(
        bag::read(
            &mut short.reopen().unwrap(),
            &mut Collector::new(true, token)
        )
        .is_err()
    );
}

#[test]
fn sparse_signals_keep_both_timing_and_total_counts() {
    let token = &false.into();
    let mut c = Collector::new(true, token);
    let ch = c.topic("velocity", "std_msgs/msg/Float64", "cdr").unwrap();
    for t in 0..10_000u64 {
        let mut bytes = vec![0, 0, 0, 0];
        bytes.extend((t as f64).to_be_bytes());
        c.message(ch, t, None, &bytes).unwrap();
    }
    let r = c.finish().unwrap();
    assert_eq!(r.messages, 10_000);
    assert_eq!(r.interval, [0, 9999]);
    let events = &r.topics[0].samples;
    assert!(events.len() <= 384);
    assert!(events.last().unwrap().time > 9900);
    assert!(events.iter().all(|s| s.value(0) == Some(s.time as f64)));
}

#[test]
fn cancellation_or_an_unfinished_data_section_is_not_a_recording() {
    let cancel = &true.into();
    for (name, tag) in [("rover.mcap", "mcap"), ("rover.bag", "bag")] {
        assert!(super::super::read(&mut fixture(name), tag, cancel).is_err());
    }
    let token = &false.into();
    let mut c = Collector::new(false, token);
    let data = include_bytes!("../../../tests/fixtures/rover.mcap");
    assert!(capture::read(&data[..data.len() - 80], &mut c).is_err());
}

#[test]
fn split_mcap_storage_cannot_escape_through_links_or_parent_paths() {
    let d = tempfile::tempdir().unwrap();
    let root = DocumentResources::in_directory(d.path()).unwrap();
    let marker = d.path().join("metadata.yaml");
    fs::write(&marker, "tag: ordinary metadata").unwrap();
    let read = || directory(&root, false, &false.into());
    assert!(read().is_none());
    let list = |names: &str| {
        fs::write(&marker,format!("rosbag2_bagfile_information:\n  storage_identifier: mcap\n  relative_file_paths: [{names}]\n")).unwrap()
    };
    fs::write(
        d.path().join("one.mcap"),
        include_bytes!("../../../tests/fixtures/rover.mcap"),
    )
    .unwrap();
    symlink("one.mcap", d.path().join("alias.mcap")).unwrap();
    for invalid in [
        "one.mcap, one.mcap",
        "alias.mcap",
        "../one.mcap",
        "/one.mcap",
        "bad.db3",
        "absent.mcap",
    ] {
        list(invalid);
        assert!(read().unwrap().is_err(), "{invalid}");
    }
    fs::copy(d.path().join("one.mcap"), d.path().join("two.mcap")).unwrap();
    list("one.mcap, two.mcap");
    let Visual::Recording(r) = read().unwrap().unwrap().report.visual else {
        panic!()
    };
    assert_eq!((r.topics.len(), r.messages), (4, 84));
}

#[test]
fn ros2_sqlite_reads_only_a_snapshot_and_decodes_zstd_messages() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("rover.db3");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE topics(id INTEGER, name TEXT, type TEXT, serialization_format TEXT);
        INSERT INTO topics VALUES(1,'/motor','std_msgs/msg/Float32','cdr');
        CREATE TABLE messages(topic_id INTEGER,timestamp INTEGER,data BLOB);",
    )
    .unwrap();
    let mut cdr = vec![0, 1, 0, 0];
    cdr.extend(37.25f32.to_le_bytes());
    let blob = zstd::stream::encode_all(&cdr[..], 1).unwrap();
    conn.execute("INSERT INTO messages VALUES(1,120,?)", [&blob])
        .unwrap();
    drop(conn);
    let original = fs::read(&db).unwrap();
    fs::write(dir.path().join("metadata.yaml"),"rosbag2_bagfile_information:\n  storage_identifier: sqlite3\n  relative_file_paths: [rover.db3]\n  compression_format: zstd\n  compression_mode: MESSAGE\n").unwrap();
    let root = DocumentResources::in_directory(dir.path()).unwrap();
    let Visual::Recording(r) = directory(&root, true, &false.into())
        .unwrap()
        .unwrap()
        .report
        .visual
    else {
        panic!()
    };
    assert_eq!(r.topics[0].samples[0].value(0), Some(37.25));
    assert_eq!(fs::read(&db).unwrap(), original);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn older_points_and_multi_axis_joint_messages_share_the_normal_renderers() {
    let mut header = vec![0u8; 16]; // ROS 1 sequence, stamp and empty frame.
    header.extend(1u32.to_le_bytes());
    let mut cloud = header.clone();
    for n in [1., 2., 3., 0.0f32] {
        cloud.extend(n.to_le_bytes());
    }
    let event = sensors::decode("sensor_msgs/PointCloud", "ros1", &cloud, 320);
    let Some(Frame::Points(points)) = event.frame else {
        panic!()
    };
    assert_eq!(points[0].xyz, [1., 2., 3.]);
    let mut joints = header;
    joints.extend(3u32.to_le_bytes());
    joints.extend(b"arm");
    joints.extend(1u32.to_le_bytes());
    for n in [1., 2., 3., 0., 0., 0., 1.0f64] {
        joints.extend(n.to_le_bytes());
    }
    joints.extend([0; 8]);
    let event = sensors::decode("sensor_msgs/MultiDOFJointState", "ros1", &joints, 320);
    assert_eq!(event.fields[2], ("arm z".to_owned(), 3.));
    assert_eq!(event.fields.len(), 7);
}

#[test]
fn oversized_sqlite_shows_declared_counts_without_faking_playback() {
    let d = tempfile::tempdir().unwrap();
    let root = DocumentResources::in_directory(d.path()).unwrap();
    fs::write(d.path().join("metadata.yaml"),"rosbag2_bagfile_information:\n  storage_identifier: sqlite3\n  relative_file_paths: [record.db3]\n  topics_with_message_count:\n    - topic_metadata: {name: /sweep, type: sensor_msgs/msg/LaserScan, serialization_format: cdr}\n      message_count: 42000\n").unwrap();
    let path = d.path().join("record.db3");
    fs::write(&path, b"SQLite format 3\0").unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(5 << 30)
        .unwrap();
    let doc = directory(&root, false, &false.into()).unwrap().unwrap();
    assert!(doc.report.limited && doc.report.summary.contains("Manifest only"));
    assert!(doc.report.summary.starts_with("Manifest only · 1 topic · "));
    assert_eq!(doc.report.rows[0].value, "42000 messages");
    assert!(matches!(doc.report.visual, Visual::List));
}

#[test]
fn indexes_match_full_recordings_and_headers_only_scans_skip_payloads() {
    let token = AtomicBool::new(false);
    for (name, tag) in [("rover.mcap", "mcap"), ("rover.bag", "bag")] {
        let inv = inventory(&mut fixture(name), tag, &token).unwrap();
        let mut c = Collector::counts(&token);
        if tag == "mcap" {
            capture::read(fixture(name), &mut c).unwrap()
        } else {
            bag::read(&mut fixture(name), &mut c).unwrap()
        }
        let recording = c.finish().unwrap();
        assert!(recording.topics.iter().all(|t| t.samples.is_empty()));
        assert_eq!(inv.messages, Some(recording.messages));
        assert_eq!(inv.topics, Some(recording.topics.len()));
        assert_eq!(inv.start_ns, Some(recording.interval[0]));
        assert_eq!(
            inv.duration_ns,
            Some(recording.interval[1] - recording.interval[0])
        );
        assert!(inventory(&mut fixture(name), tag, &true.into()).is_err());
    }
}
