use super::*;
use std::io::Write;

static RUN: AtomicBool = AtomicBool::new(false);

#[test]
fn ambiguous_files_need_the_right_content_and_name() {
    let trace = br#"[{"name":"write","ts":11,"ph":"i"}]"#;
    assert_eq!(
        identify(Path::new("record.trace"), trace),
        Some("capture-chrome")
    );
    assert_eq!(
        identify(Path::new("trace.json"), trace),
        Some("capture-chrome")
    );
    assert_eq!(identify(Path::new("other.json"), trace), None);
    assert_eq!(identify(Path::new("bus.trace"), b"0.12 rx 34 11"), None);
    assert_eq!(identify(Path::new("core.rs"), b"pub mod state;"), None);
    assert_eq!(identify(Path::new("sql.dmp"), &[0; 100]), None);
}

#[test]
fn chrome_pairs_each_thread_and_counts_timed_spans_separately() {
    let data = br#"{"traceEvents":[
        {"tid":1,"ph":"B","ts":10,"name":"job"},
        {"tid":2,"ph":"B","ts":11,"name":"job"},
        {"tid":1,"ph":"X","ts":12,"dur":1,"name":"inner"},
        {"tid":1,"ph":"E","ts":17},
        {"tid":1,"ph":"i","ts":18,"name":"job"},
        {"tid":2,"ph":"E","ts":24}
    ]}"#;
    let doc = chrome::parse(data, &RUN).unwrap();
    let profile = doc.profile.unwrap();
    let elapsed = &profile.metrics[0];
    assert_eq!(elapsed.unit, "µs");
    assert_eq!(elapsed.entries["job"].value, 20.);
    assert_eq!(elapsed.entries["job"].count, 2);
    assert_eq!(profile.metrics[1].entries["job"].count, 3);
    assert_eq!(doc.rows[0].span.unwrap().end, 7.);
    assert_ne!(
        doc.rows[0].span.unwrap().lane,
        doc.rows[2].span.unwrap().lane
    );
    assert!(!doc.limited);
    assert!(chrome::parse(data, &AtomicBool::new(true)).is_err());
}

#[test]
fn recursive_frames_count_once_and_sibling_widths_sum_to_parent() {
    let mut samples = stacks::Samples::new(
        vec![
            Metric::new("cpu", "ns", true),
            Metric::new("heap", "bytes", true),
        ],
        0,
    );
    samples
        .record(&["a".into(), "a".into(), "main".into()], &[3., 40.])
        .unwrap();
    samples
        .record(&["b".into(), "main".into()], &[1., 20.])
        .unwrap();
    let doc = samples.finish("samples");
    let metrics = doc.profile.unwrap().metrics;
    let entries = &metrics[0].entries;
    assert_eq!(entries["a"].inclusive, 3.);
    assert_eq!(entries["main"].inclusive, 4.);
    assert_eq!(entries["main"].value, 0.);
    assert_eq!(metrics[1].entries["a"].value, 40.);
    let span = doc
        .rows
        .iter()
        .find(|r| r.name == "b")
        .unwrap()
        .span
        .unwrap();
    assert_eq!((span.start, span.end), (75., 100.));
}

#[test]
fn malformed_or_unbounded_captures_return_errors() {
    assert!(wire::Message::parse(&[10, 4, 2]).is_err());
    assert!(
        wire::Message::parse(&[10, 2, 1, 2])
            .unwrap()
            .list(1, 1)
            .is_err()
    );
    assert!(expand(&[0; 10][..], 9, &RUN).is_err());
    assert!(pprof::parse(&[50, 0], &RUN).is_err());
    assert!(perf::parse(b"PERFILE2", &RUN).is_err());
    assert!(etl::parse(&[0; 80], &RUN).is_err());
    assert!(perfetto::parse(&[10, 2, 10], &RUN).is_err());
}

#[test]
fn omitted_dump_streams_never_become_display_strings() {
    let mut file = tempfile::tempfile().unwrap();
    let mut buf = [0; 64];
    buf[..6].copy_from_slice(b"MDMP\x93\xa7");
    buf[8] = 1;
    buf[12] = 32;
    buf[32] = 10; // CommentStreamA
    buf[36] = 6;
    buf[40] = 48;
    buf[48..54].copy_from_slice(b"secret");
    file.write_all(&buf).unwrap();
    let doc = dumps::minidump(&file, &RUN).unwrap();
    assert_eq!(doc.rows[0].detail, "Payload omitted");
    file.set_len(50).unwrap();
    assert!(dumps::minidump(&file, &RUN).is_err());
}

#[test]
fn sparse_core_reads_only_metadata_and_reports_virtual_range() {
    let mut bytes = [0; 120];
    bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
    bytes[16] = 4;
    bytes[18] = 62;
    bytes[32] = 64;
    bytes[54] = 56;
    bytes[56] = 1;
    bytes[64] = 1;
    bytes[68] = 5;
    bytes[81] = 16;
    bytes[99] = 32;
    bytes[107] = 32;
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&bytes).unwrap();
    file.set_len(1 << 30).unwrap();
    let doc = dumps::core(&file, &RUN).unwrap();
    assert_eq!(doc.rows[0].name, "Mapping · R-X");
    assert!(doc.rows[0].value.contains("0x1000"));
    assert!(!doc.limited);
    assert!(doc.storage.map.is_some());
    file.set_len(100).unwrap();
    assert!(dumps::core(&file, &RUN).is_err());
}

#[test]
fn pprof_default_display_order_keeps_the_original_value_columns() {
    // Sample types cpu/ns, heap/bytes. The default measurement is the last.
    let proto = b"\x0a\x04\x08\x01\x10\x02\x0a\x04\x08\x03\x10\x04\
                \x12\x04\x12\x02\x03\x50\
                \x32\x00\x32\x03cpu\x32\x02ns\x32\x04heap\x32\x05bytes";
    let doc = pprof::parse(proto, &RUN).unwrap();
    let metrics = doc.profile.unwrap().metrics;
    assert_eq!(metrics[0].title(), "heap · bytes");
    assert_eq!(metrics[0].entries["[no stack]"].value, 80.);
    assert_eq!(metrics[1].entries["[no stack]"].value, 3.);
}

#[test]
fn perfetto_paired_track_events_keep_clock_units() {
    // TracePacket 8 timestamp, 11 track_event with type and a direct name.
    let proto = b"\x0a\x0c\x40\x07\x5a\x08\x48\x01\xba\x01\x03job\
                \x0a\x06\x40\x19\x5a\x02\x48\x02";
    let report = perfetto::parse(proto, &RUN).unwrap();
    let profile = report.profile.unwrap();
    assert_eq!(profile.metrics[0].unit, "ns");
    assert_eq!(profile.metrics[0].entries["job"].value, 18.);
}

#[test]
fn perf_reads_callchains_after_the_identifier_and_period() {
    let mut data = vec![0u8; 232];
    data[..8].copy_from_slice(b"PERFILE2");
    for (at, n) in [
        (8, 104u64),
        (16, 128),
        (24, 104),
        (32, 128),
        (40, 232),
        (48, 56),
        (128, (1 << 16) | (1 << 8) | 33),
    ] {
        data[at..at + 8].copy_from_slice(&n.to_le_bytes());
    }
    data.extend([9, 0, 0, 0, 0, 0, 56, 0]);
    for n in [99u64, 31, 400, 2, 31, 52] {
        data.extend(n.to_le_bytes());
    }
    let doc = perf::parse(&data, &RUN).unwrap();
    let profile = doc.profile.unwrap();
    let metric = &profile.metrics[0];
    assert_eq!(metric.entries["0x1f"].value, 1.);
    assert_eq!(metric.entries["0x34"].value, 0.);
    assert_eq!(metric.entries["0x34"].inclusive, 1.);
    data.pop();
    assert!(perf::parse(&data, &RUN).is_err());
}

#[test]
fn etw_buffer_reads_an_event_from_literal_xpress_data() {
    let mut buf = [0; 108];
    buf[0] = 108;
    buf[4] = 104;
    buf[52] = 64;
    buf[78] = 2;
    buf[79] = 0xc0;
    buf[80] = 32;
    buf[82] = 46;
    buf[83] = 15;
    let doc = etl::parse(&buf, &RUN).unwrap();
    assert_eq!(doc.rows[0].name, "CPU sample");
    buf[75] = 128;
    assert!(etl::parse(&buf, &RUN).is_err());
}
