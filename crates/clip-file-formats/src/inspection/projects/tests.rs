use super::*;
use flate2::{Compression, write::GzEncoder};
use std::io::{Seek, Write};

fn source(bytes: &[u8]) -> File {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bytes).unwrap();
    file.rewind().unwrap();
    file
}

fn entry(report: &Report, name: &str) -> (usize, f64, f64) {
    let span = report
        .rows
        .iter()
        .filter(|row| row.name == name)
        .find_map(|row| row.span)
        .unwrap();
    (span.lane, span.start, span.end)
}

#[test]
fn reaper_items_and_overlapping_envelopes_have_separate_lanes() {
    let bytes = br#"<REAPER_PROJECT 0.1 "7.0"
  TEMPO 118 7 8
  SAMPLERATE 48000 1 0
  MARKER 1 8 "Start" 0
  <RECORD_CFG
    ZXZhdxgA
  >
  <TRACK {fixture}
    NAME "Field group"
    PEAKCOL 33488896
    <ITEM
      POSITION 1.25
      LENGTH 3.5
      NAME "Owned sample"
      <SOURCE WAVE
        FILE "/missing/session/noise.wav"
      >
    >
    <FXCHAIN
      <VST "VST3: Meter" "Meter.vst3"
      >
    >
    <VOLENV2
      PT 1.25 0.25 0
      PT 3.0 0.6 0
    >
  >
>"#;
    let mut file = source(bytes);
    let info = inventory(&mut file, "rpp", &false.into()).unwrap();
    assert_eq!(
        (info.bpm, info.tracks, info.clips),
        (Some(118.0), Some(1), Some(1))
    );
    assert_eq!(info.signature.as_deref(), Some("7/8"));
    assert_eq!((info.rate, info.record_bits), (Some(48000), Some(24)));
    assert_eq!(info.absent_members, None);
    let counts = info.arrangement.unwrap();
    assert_eq!(
        (
            counts.references,
            counts.plugins,
            counts.automation,
            counts.markers
        ),
        (1, 1, 1, 1)
    );
    file.rewind().unwrap();
    let report = read(&mut file, "rpp", &AtomicBool::new(false)).unwrap();
    assert!(matches!(report.visual, Visual::Timeline { unit: "s" }));
    assert_eq!(entry(&report, "Owned sample"), (1, 1.25, 4.75));
    assert_eq!(entry(&report, "VOLENV2"), (2, 1.25, 3.0));
    assert_eq!(report.lane_colors[&1], report.lane_colors[&2]);
    assert!(
        report
            .rows
            .iter()
            .any(|row| row.name == "Tempo" && row.value == "118 BPM")
    );
    assert!(report.rows.iter().any(|row| row.name == "VST3: Meter"));
    assert!(
        report
            .rows
            .iter()
            .any(|row| row.detail.contains("/missing/session/noise.wav"))
    );
}

#[test]
fn ableton_arrangement_ignores_launcher_spans_and_keeps_sample_paths_passive() {
    let xml = br#"<Ableton Creator="Fixture Live"><LiveSet>
  <MainTrack><Tempo><Manual Value="96"/></Tempo></MainTrack>
  <Tracks><AudioTrack Id="1"><Name><EffectiveName Value="Field notes"/></Name><Color Value="22"/>
    <DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>
      <AudioClip Time="4"><Name Value="Gull clip"/><CurrentStart Value="4"/><CurrentEnd Value="12"/>
        <SampleRef><FileRef><RelativePath Value="Samples/owned.wav"/></FileRef></SampleRef>
      </AudioClip>
    </Events></ArrangerAutomation></Sample></MainSequencer>
    <DeviceChain><Devices><Utility Id="1"/></Devices></DeviceChain></DeviceChain>
    <ClipSlot><AudioClip Time="0"><Name Value="Launcher only"/></AudioClip></ClipSlot>
    <AutomationEnvelopes><AutomationEnvelope><PointeeId Value="18"/>
      <FloatEvent Time="-63072000" Value="0"/><FloatEvent Time="5" Value="0.7"/>
      <FloatEvent Time="8" Value="0.8"/>
    </AutomationEnvelope></AutomationEnvelopes>
  </AudioTrack></Tracks>
</LiveSet></Ableton>"#;
    let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
    gzip.write_all(xml).unwrap();
    let mut file = source(&gzip.finish().unwrap());
    let info = inventory(&mut file, "als", &false.into()).unwrap();
    assert_eq!(info.arrangement.as_ref().unwrap().references, 1);
    assert_eq!(
        (info.bpm, info.tracks, info.clips),
        (Some(96.0), Some(1), Some(1))
    );
    file.rewind().unwrap();
    let report = read(&mut file, "als", &AtomicBool::new(false)).unwrap();
    assert_eq!(entry(&report, "Gull clip"), (1, 4.0, 12.0));
    assert_eq!(entry(&report, "Automation"), (2, 5.0, 8.0));
    assert_eq!(report.lane_colors[&1], report.lane_colors[&2]);
    assert!(report.rows.iter().any(|row| row.name == "Utility"));
    assert!(
        report
            .rows
            .iter()
            .any(|row| row.detail.contains("Samples/owned.wav"))
    );
    assert!(!report.rows.iter().any(|row| row.name == "Launcher only"));
}

#[test]
fn dawproject_uses_arrangement_lanes_and_skips_conflicting_time_units() {
    let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    archive
        .start_file("project.xml", zip::write::SimpleFileOptions::default())
        .unwrap();
    archive.write_all(br##"<Project version="1.0">
  <Application name="Fixture"/>
  <Transport><Tempo value="105"/><TimeSignature numerator="5" denominator="4"/></Transport>
  <Structure><Track id="t1" name="Waterside" color="#346643" contentType="audio">
    <Channel><Devices><ClapPlugin name="Fixture Compressor" deviceRole="audioFX"/></Devices></Channel>
  </Track></Structure>
  <Arrangement><Lanes timeUnit="beats"><Lanes track="t1">
    <Clips><Clip name="Recorder" time="4" duration="8">
      <Clips><Clip time="0" duration="8"><Audio><File path="../absent.wav"/></Audio><Audio><File external="true" path="file:///offline.wav"/></Audio></Clip></Clips>
    </Clip></Clips>
    <Clips timeUnit="seconds"><Clip name="Seconds clip" time="2" duration="2"/></Clips>
    <Points><Target parameter="volume"/><RealPoint time="5" value="0.7"/><RealPoint time="10" value="0.8"/></Points>
  </Lanes></Lanes></Arrangement>
</Project>"##).unwrap();
    let mut file = source(&archive.finish().unwrap().into_inner());
    let info = inventory(&mut file, "dawproject", &false.into()).unwrap();
    assert_eq!(info.signature.as_deref(), Some("5/4"));
    assert_eq!(info.absent_members, Some(1));
    let counts = info.arrangement.as_ref().unwrap();
    assert_eq!(
        (counts.references, counts.plugins, counts.automation),
        (2, 1, 1)
    );
    assert_eq!(
        (info.bpm, info.tracks, info.clips),
        (Some(105.0), Some(1), Some(2))
    );
    file.rewind().unwrap();
    let report = read(&mut file, "dawproject", &AtomicBool::new(false)).unwrap();
    assert_eq!(entry(&report, "Recorder"), (1, 4.0, 12.0));
    assert_eq!(entry(&report, "Automation"), (2, 5.0, 10.0));
    assert_eq!(report.lane_colors[&1], report.lane_colors[&2]);
    assert!(
        report
            .rows
            .iter()
            .any(|row| row.name == "Fixture Compressor")
    );
    assert!(
        report
            .rows
            .iter()
            .any(|row| row.name == "Seconds clip" && row.span.is_none())
    );
    assert!(
        report
            .rows
            .iter()
            .any(|row| row.detail.contains("../absent.wav"))
    );
}

fn bitwig_header(kind: &str) -> Vec<u8> {
    fn string(data: &mut Vec<u8>, text: &str) {
        data.extend((text.len() as u32).to_be_bytes());
        data.extend(text.as_bytes());
    }
    let fields = [
        ("application_version_name", "6.0 Fixture"),
        ("title", "Harbor Layout"),
        ("type", kind),
    ];
    let mut metadata = Vec::new();
    for (index, (key, value)) in fields.iter().enumerate() {
        string(&mut metadata, key);
        metadata.push(8);
        string(&mut metadata, value);
        metadata.extend(u32::from(index + 1 < fields.len()).to_be_bytes());
    }
    // Original synthetic file with a header-only metadata map and an opaque body.
    let mut bytes = format!(
        "BtWg0003000200C9{:08X}000000000000000000",
        58 + metadata.len()
    )
    .into_bytes();
    bytes.extend(b"\0\0\0\x04\0\0\0\x04meta\0\0\0\x01");
    bytes.extend(metadata);
    bytes.extend([0; 8]);
    bytes
}

#[test]
fn bitwig_projects_report_native_version_and_reject_other_document_types() {
    let cancel = AtomicBool::new(false);
    let mut file = source(&bitwig_header("application/bitwig-project"));
    let info = inventory(&mut file, "bwproject", &cancel).unwrap();
    assert_eq!(info.title, "Harbor Layout");
    assert!(info.tracks.is_none());
    file.rewind().unwrap();
    let report = read(&mut file, "bwproject", &cancel).unwrap();
    assert!(report.limited);
    assert!(
        report
            .rows
            .iter()
            .any(|row| row.name == "Saved with Bitwig Studio" && row.value == "6.0 Fixture")
    );
    assert!(
        report
            .rows
            .iter()
            .any(|row| row.name == "Title" && row.value == "Harbor Layout")
    );
    for bytes in [
        b"not a project".to_vec(),
        bitwig_header("application/bitwig-preset"),
    ] {
        assert!(read(&mut source(&bytes), "bwproject", &cancel).is_err());
    }
}

#[test]
fn malformed_or_cancelled_projects_fail_before_publication() {
    let cancel = AtomicBool::new(false);
    assert!(
        read(
            &mut source(b"<REAPER_PROJECT 0.1\n  <TRACK"),
            "rpp",
            &cancel
        )
        .is_err()
    );
    assert!(read(&mut source(b"not gzip"), "als", &cancel).is_err());
    let cancel = AtomicBool::new(true);
    assert!(matches!(
        read(&mut source(b"<REAPER_PROJECT\n>"), "rpp", &cancel),
        Err(error) if error.contains("cancelled")
    ));
}

#[test]
fn sample_checks_distinguish_missing_and_outside_references_only_when_requested() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("here.wav"), []).unwrap();
    let resources =
        little_clip_core::kernel_interface::DocumentResources::in_directory(dir.path()).unwrap();
    let cancel = AtomicBool::new(false);
    let mut file = source(
        br#"<REAPER_PROJECT
 <TRACK
  <ITEM
   NAME demo
   <SOURCE WAVE
    FILE "here.wav"
   >
   <SOURCE WAVE
    FILE "absent.wav"
   >
   <SOURCE WAVE
    FILE "../escape.wav"
   >
  >
 >
>"#,
    );
    let mut report = read(&mut file, "rpp", &cancel).unwrap();
    assert!(!report.rows.iter().any(|r| r.detail.contains("Missing")));
    report.check_media(&resources, &cancel);
    let detail = &report
        .rows
        .iter()
        .find(|r| r.name == "demo")
        .unwrap()
        .detail;
    assert!(detail.contains("Available · here.wav"), "{detail}");
    assert!(detail.contains("Missing · absent.wav"), "{detail}");
    assert!(
        detail.contains("Unavailable or outside project · ../escape.wav"),
        "{detail}"
    );
}

#[test]
fn audacity_preview_needs_no_sidecars_or_recordings() {
    let xml=br#"<project time_signature_tempo="95" rate="48000"><tags><tag name="ARTIST" value="Test"/></tags><wavetrack name="Spoken" rate="44100">
    <waveclip name="Line" offset="2.5"><sequence numsamples="44100"><waveblock start="0"><simpleblockfile filename="e0001bad.au"/></waveblock></sequence></waveclip>
    </wavetrack><labeltrack name="Edits"><label t="3" title="Here"/></labeltrack></project>"#;
    let mut file = source(xml);
    let tags = inventory(&mut file, "aup", &false.into()).unwrap();
    assert_eq!(tags.creator, "Test");
    assert_eq!(tags.rate, Some(48000));
    assert_eq!(tags.bpm, Some(95.));
    assert_eq!(tags.arrangement.unwrap().markers, 1);
    let report = read(&mut file, "aup", &false.into()).unwrap();
    assert_eq!(entry(&report, "Line"), (0, 2.5, 3.5));
    assert_eq!(entry(&report, "Here"), (1, 3., 3.));
}

#[test]
#[ignore = "requires bubblewrap and clip-design-worker"]
fn large_audacity_strip_reads_index_from_read_only_mount() {
    use clip_timeline::{Audio, Session, audacity::write::write_copy};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.aup4");
    let mut project = Session::new("Original", 48000);
    let audio = Audio::planar(48000, vec![vec![0.01; 48000 * 90]]).unwrap();
    project.append(audio, "Spoken", 2.5, None);
    let mut db = rusqlite::Connection::open(&path).unwrap();
    write_copy(&mut db, &project, 4, &false.into()).unwrap();
    drop(db);
    let mut file = File::open(path).unwrap();
    let before = file.metadata().unwrap();
    assert!(before.len() > 16 << 20);
    let report = read(&mut file, "aup4", &false.into()).unwrap();
    assert_eq!(entry(&report, "Spoken"), (0, 2.5, 92.5));
    assert_eq!(
        file.metadata().unwrap().modified().unwrap(),
        before.modified().unwrap()
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}
