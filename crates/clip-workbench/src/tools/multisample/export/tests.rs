use super::*;
use little_clip_core::multisample::{self, EmbeddedSample};
use std::{
    fs,
    io::{Cursor, Read},
    sync::Arc,
};

fn take(key: u8, velocity: u8) -> Take {
    let mut audio = vec![[0.25, -0.5]; 520];
    audio[0] = [0.75, 0.5];
    audio[519] = [-0.3, 0.4];
    Take {
        key,
        velocity,
        rate: 48000,
        audio: audio.into(),
        start: 4,
        end: 516,
        sustain: Some((104, 404)),
    }
}
fn selection() -> Vec<Take> {
    let mut high = take(66, 80);
    high.sustain = None;
    vec![high, take(60, 110), take(60, 30)]
}
fn store(root: &Path, name: &str, format: usize) -> Result<String, String> {
    save(root, name, &selection(), format, 48, 72, &false.into())
}

#[test]
fn sparse_ranges_partition_only_the_sampled_keyboard() {
    let takes = selection();
    let zones = mappings(&takes, 48, 72).unwrap();
    for key in 0..128 {
        for v in 1..128 {
            let chosen: Vec<_> = zones
                .iter()
                .filter(|z| {
                    z.keys[0] <= key
                        && key <= z.keys[1]
                        && z.velocities[0] <= v
                        && v <= z.velocities[1]
                })
                .collect();
            if !(48..=72).contains(&key) {
                assert!(chosen.is_empty());
                continue;
            }
            assert_eq!(chosen.len(), 1);
            let t = chosen[0].take;
            assert_eq!(
                (t.key, t.velocity),
                if key > 63 {
                    (66, 80)
                } else if v <= 70 {
                    (60, 30)
                } else {
                    (60, 110)
                }
            );
        }
    }
}
#[test]
fn waves_embed_trimmed_stereo_instrument_and_inclusive_loop_end() {
    let takes = selection();
    let zones = mappings(&takes, 48, 72).unwrap();
    let mut bytes = Vec::new();
    wave::write(&mut bytes, &zones[0], &false.into()).unwrap();
    let reader = hound::WavReader::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(reader.duration(), 512);
    let info = reader.spec();
    assert_eq!(
        (info.sample_rate, info.channels, info.bits_per_sample),
        (48000, 2, 24)
    );
    let samples: Vec<_> = reader.into_samples::<i32>().map(Result::unwrap).collect();
    assert!(
        samples
            .as_chunks::<2>()
            .0
            .iter()
            .all(|&x| x == [2_097_152, -4_194_304])
    );
    let u32_at = |n| u32::from_le_bytes(bytes[n..n + 4].try_into().unwrap());
    assert_eq!(u32_at(4) as usize, bytes.len() - 8);
    assert_eq!(
        &bytes[bytes.len() - 8..bytes.len() - 1],
        &[60, 0, 0, 48, 63, 1, 70]
    );
    let start = bytes.windows(4).position(|b| b == b"smpl").unwrap() + 8;
    assert_eq!(u32_at(start + 12), 60);
    assert_eq!(u32_at(start + 28), 1);
    assert_eq!((u32_at(start + 44), u32_at(start + 48)), (100, 399));
}

fn check_map(doc: multisample::Document) {
    let regions = &doc.instruments[0].regions;
    assert_eq!(regions.len(), 3);
    assert_eq!(
        (regions[0].root, regions[0].key, regions[0].velocity),
        (60, [48, 63], [1, 70])
    );
    assert_eq!(regions[1].velocity, [71, 127]);
    assert_eq!(regions[0].loops, [[100, 400]]);
    assert_eq!(regions[2].key, [64, 72]);
    assert!(regions[2].loops.is_empty());
    assert_eq!(regions[1].sample, "n060-v110.wav");
}
#[test]
fn pack_opens_in_workbench_readers_and_bitwig_contains_identical_stored_waves() {
    let temp = tempfile::tempdir().unwrap();
    let name = "Jazz & \"Keys\" Σ";
    store(temp.path(), name, 0).unwrap();
    let root = temp.path().join(name);
    let read = |ext: &str| fs::read(root.join(format!("{name}.{ext}"))).unwrap();
    check_map(multisample::sfz::parse(&read("sfz")).unwrap());
    let doc = multisample::xml::parse(&read("dspreset"), "").unwrap();
    assert_eq!(doc.instruments[0].name, name);
    check_map(doc);
    let mut archive = zip::ZipArchive::new(Cursor::new(read("multisample"))).unwrap();
    assert_eq!(archive.len(), 4);
    let mut xml = Vec::new();
    archive
        .by_name("multisample.xml")
        .unwrap()
        .read_to_end(&mut xml)
        .unwrap();
    let doc = multisample::xml::parse(&xml, "").unwrap();
    for region in &doc.instruments[0].regions {
        let mut file = archive.by_name(&region.sample).unwrap();
        assert_eq!(file.compression(), zip::CompressionMethod::Stored);
        let mut audio = Vec::new();
        file.read_to_end(&mut audio).unwrap();
        assert_eq!(audio, fs::read(root.join(&region.sample)).unwrap());
        assert_eq!(region.end, Some(512));
    }
    check_map(doc);
}
#[test]
fn soundfont_links_hard_panned_stereo_zones_and_uses_exclusive_loops() {
    let takes = selection();
    let zones = mappings(&takes, 48, 72).unwrap();
    let mut buf = Vec::new();
    soundfont::write(&mut buf, "Keys", &zones, &false.into()).unwrap();
    let doc = multisample::sf2::parse(Arc::from(buf.as_slice())).unwrap();
    let inst = &doc.instruments[0];
    assert_eq!(inst.name, "Keys");
    assert_eq!(inst.regions.len(), 6);
    let table = |name: &[u8]| buf.windows(4).position(|w| w == name).unwrap() + 8;
    let get = |n| u16::from_le_bytes([buf[n], buf[n + 1]]);
    for (i, region) in inst.regions.iter().enumerate() {
        let z = &zones[i / 2];
        assert_eq!(
            (region.key, region.velocity, region.root),
            (z.keys, z.velocities, z.take.key)
        );
        if i < 4 {
            assert_eq!(region.loops, [[100, 400]]);
        } else {
            assert!(region.loops.is_empty());
        }
        let Some(EmbeddedSample::Pcm16(data)) = &region.embedded else {
            panic!("Expected PCM16")
        };
        assert_eq!(data.rate, 48000);
        assert_eq!(data.bytes.len(), 1024);
        assert_eq!(
            get(data.bytes.start) as i16,
            if i % 2 == 0 { 8192 } else { -16384 }
        );
        assert!(
            buf[data.bytes.end..data.bytes.end + 92]
                .iter()
                .all(|v| *v == 0)
        );
        assert_eq!(get(table(b"shdr") + i * 46 + 42) as usize, i ^ 1);
        assert_eq!(
            get(table(b"shdr") + i * 46 + 44),
            if i % 2 == 0 { 4 } else { 2 }
        );
        assert_eq!(
            get(table(b"igen") + i * 24 + 10) as i16,
            if i % 2 == 0 { -500 } else { 500 }
        );
        assert_eq!(get(table(b"igen") + i * 24 + 18), if i < 4 { 3 } else { 0 });
    }
}
#[test]
fn individual_formats_only_create_their_required_files() {
    let temp = tempfile::tempdir().unwrap();
    for (format, total) in [(1, 4), (2, 1), (3, 4), (4, 3), (5, 1)] {
        let name = format!("export-{format}");
        store(temp.path(), &name, format).unwrap();
        assert_eq!(
            fs::read_dir(temp.path().join(&name)).unwrap().count(),
            total
        );
    }
}
#[test]
fn failed_cancelled_and_invalid_exports_do_not_publish_or_leak() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    for name in ["", "..", ".", "bad/name", "a\\b", "text\nline", "/absolute"] {
        assert!(store(path, name, 0).is_err());
    }
    assert!(store(path, "invalid", FORMATS.len()).is_err());
    assert!(save(path, "cancelled", &selection(), 0, 40, 90, &true.into()).is_err());
    let mut bad = selection();
    Arc::make_mut(&mut bad[0].audio)[20][1] = f32::NAN;
    assert!(save(path, "bad", &bad, 4, 40, 90, &false.into()).is_err());
    assert_eq!(fs::read_dir(path).unwrap().count(), 0);
    assert!(store(Path::new("/proc"), "forbidden", 4).is_err());
}
#[test]
fn invalid_markers_duplicates_and_out_of_range_midi_are_rejected() {
    let mut bad = selection();
    assert!(mappings(&bad, 61, 90).is_err());
    assert!(mappings(&[], 1, 60).is_err());
    bad.push(bad[0].clone());
    assert!(mappings(&bad, 1, 127).is_err());
    bad.pop();
    bad[0].sustain = Some((0, 218));
    assert!(mappings(&bad, 1, 127).is_err());
    bad[0].sustain = Some((99, 99));
    assert!(mappings(&bad, 1, 127).is_err());
    bad[0].sustain = None;
    bad[0].end = usize::MAX;
    assert!(mappings(&bad, 1, 127).is_err());
    assert_eq!(pcm(2., 32768.).unwrap(), 32767);
    assert_eq!(pcm(-2., 32768.).unwrap(), -32768);
}
#[test]
fn no_replace_is_checked_at_publication_and_parent_stays_pinned() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    let mut stage = Folder::begin(path, "keys").unwrap();
    stage
        .file("recording.wav", |out| out.write_all(&[4, 5]))
        .unwrap();
    fs::write(path.join("keys"), b"untouched").unwrap();
    assert!(stage.publish("keys").is_err());
    assert_eq!(fs::read(path.join("keys")).unwrap(), b"untouched");
    assert_eq!(fs::read_dir(path).unwrap().count(), 1);
    let dir = path.join("original");
    let moved = path.join("moved");
    fs::create_dir(&dir).unwrap();
    let mut stage = Folder::begin(&dir, "pack").unwrap();
    fs::rename(&dir, &moved).unwrap();
    fs::create_dir(&dir).unwrap();
    stage.file("file", |out| out.write_all(&[5])).unwrap();
    stage.publish("pack").unwrap();
    assert_eq!(fs::read(moved.join("pack/file")).unwrap(), [5]);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
}
