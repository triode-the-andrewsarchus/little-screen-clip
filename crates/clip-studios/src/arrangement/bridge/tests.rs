use super::*;
use std::{fs, os::unix::fs::symlink};

#[test]
fn fingerprint_uses_bundle_bytes_and_rejects_links() {
    let root = tempfile::tempdir().unwrap();
    let bundle = root.path().join("chosen.lv2");
    fs::create_dir(&bundle).unwrap();
    let file = bundle.join("manifest.ttl");
    fs::write(&file, "first").unwrap();
    let cancel = AtomicBool::new(false);
    let deadline = Deadline::new(&cancel, 1);
    let original = Module::capture(&bundle, &deadline).unwrap();
    assert_eq!(
        original.fingerprint,
        Module::capture(&bundle, &deadline).unwrap().fingerprint
    );
    fs::write(&file, "other").unwrap();
    assert_ne!(
        original.fingerprint,
        Module::capture(&bundle, &deadline).unwrap().fingerprint
    );
    symlink(file, bundle.join("link")).unwrap();
    assert!(Module::capture(&bundle, &deadline).is_err());
}

#[test]
fn reject_forged_editor_responses_before_reading_pixels() {
    let dev = Device {
        name: "test".into(),
        inputs: 2,
        outputs: 2,
        midi: false,
        ara: false,
        parameters: vec![],
        latency: 0,
    };
    let mut frame = Frame {
        width: u32::MAX,
        height: 2,
        parameters: vec![],
        state: None,
        bgrx: vec![],
        capture: true,
    };
    assert!(frame.validate(&dev, true, false).is_err());
    frame.width = 200;
    assert!(frame.validate(&dev, false, false).is_err());
    frame.state = Some("invalid".into());
    assert!(frame.validate(&dev, true, true).is_err());
    frame.state = Some("AAAA".into());
    assert!(frame.validate(&dev, true, false).is_err());
    frame.validate(&dev, true, true).unwrap();
    frame.parameters.push((1, 0.));
    assert!(frame.validate(&dev, true, true).is_err());
}

const PLUGINS: &[&str] = &[
    "/usr/lib/clap/ZaMaximX2.clap",
    "/usr/lib/vst3/ZaMaximX2.vst3",
    "/usr/lib/lv2/ZaMaximX2.lv2",
    "/usr/lib/vst/ZaMaximX2-vst.so",
];

fn installed_zam(
    mut exercise: impl FnMut(&Authorized, Slot, &AtomicBool) -> Result<(), String>,
) -> Result<(), String> {
    let cancel = AtomicBool::new(false);
    for path in PLUGINS {
        let authorized = probe(Path::new(path), 48000, &cancel)?;
        exercise(&authorized, authorized.slot(1), &cancel).map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(())
}

#[test]
#[ignore = "requires bwrap, clip-plugin-worker and the four Zam plug-in packages"]
fn native_stream_and_cancel() -> Result<(), String> {
    installed_zam(|authorized, mut slot, cancel| {
        assert!(authorized.matches(&slot));
        let mut stream = authorized.stream(&slot, 48000, 0, 120., cancel)?;
        let mut audio = [[0.1, 0.08]; 512];
        let p = &slot.device.parameters[1];
        stream.process(&mut audio, &[], &[(511, p.id, p.max)], 120., None, cancel)?;
        assert_eq!(audio[0], [0., 0.]);
        assert!(audio[511][0] > 0.);
        let mut short = [[0.1, 0.08]; 1];
        stream.process(&mut short, &[], &[], 123., None, cancel)?;
        stream.finish(cancel)?;
        let mut stream = authorized.stream(&slot, 48000, 0, 120., cancel)?;
        let dry = audio;
        assert!(
            stream
                .process(&mut audio, &[], &[], 120., None, &AtomicBool::new(true))
                .is_err()
        );
        assert_eq!(audio, dry);
        assert!(stream.finish(cancel).is_err());
        slot.fingerprint.clear();
        assert!(authorized.stream(&slot, 48000, 0, 120., cancel).is_err());
        Ok(())
    })
}

impl Editor {
    /// Leave the button down so callers can test intermediate control values.
    pub(in crate::arrangement) fn drag_maximizer(
        &mut self,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        self.poll(0, &[[0, 214, 66], [1, 1, 0]], false, true, cancel)?;
        self.poll(0, &[[0, 214, 28]], false, true, cancel)?;
        Ok(())
    }
}

#[test]
#[ignore = "requires bwrap, Weston, Xwayland, clip-plugin-worker and the four Zam plug-in packages"]
fn private_editor_pointer_capture_and_state() -> Result<(), String> {
    installed_zam(|authorized, mut slot, cancel| {
        if slot.format == "LV2" {
            assert!(authorized.editor(&slot, 48000, cancel).is_err());
            return Ok(());
        }
        let mut editor = authorized.editor(&slot, 48000, cancel)?;
        let before = editor.poll(0, &[], true, true, cancel)?;
        assert_eq!(
            before.bgrx.len(),
            (before.width * before.height * 4) as usize
        );
        assert!(before.bgrx.iter().any(|v| *v != 0));
        editor.drag_maximizer(cancel)?;
        let after = editor.poll(0, &[[2, 1, 0]], true, true, cancel)?;
        assert_ne!(before.parameters, after.parameters, "{}", slot.format);
        editor.poll(420, &[[3, 0xffe1, 0], [4, 0xffe1, 0]], true, false, cancel)?;
        editor.finish(cancel)?;
        slot.state = after.state;
        slot.values.extend(after.parameters);
        let mut stream = authorized.stream(&slot, 48000, 0, 120., cancel)?;
        let mut samples = [[0.1; 2]; 512];
        stream.process(&mut samples, &[], &[], 120., None, cancel)?;
        assert!(samples[511][0] > 0.11, "{}", slot.format);
        stream.finish(cancel)?;
        Ok(())
    })
}

#[test]
#[ignore = "requires bwrap, clip-plugin-worker and ZaMaximX2.clap"]
fn sealed_module_survives_replacement_and_idle_read_can_be_cancelled() -> Result<(), String> {
    use std::{
        sync::atomic::Ordering,
        thread,
        time::{Duration, Instant},
    };
    let cancel = AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("copy.clap");
    fs::copy(PLUGINS[0], &copy).unwrap();
    let approved = probe(&copy, 48000, &cancel)?;
    fs::write(&copy, b"changed after authorization").unwrap();
    let mut stream = approved.stream(&approved.slot(1), 48000, 0, 120., &cancel)?;
    stream.process(&mut [[0.1; 2]; 512], &[], &[], 120., None, &cancel)?;
    // No new packet: the worker is waiting for stdin. Neither a blocking
    // pipe read nor an abandoned child can be allowed to hold up stop.
    let start = Instant::now();
    thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(40));
            cancel.store(true, Ordering::Relaxed);
        });
        let error = stream
            .0
            .exchange(&cancel, |channel, deadline| {
                channel.read(&mut [0; 8], deadline)
            })
            .unwrap_err();
        assert!(error.contains("cancelled"));
        assert!(start.elapsed() < Duration::from_secs(1));
    });
    Ok(())
}

#[test]
fn windows_import_is_explicit_and_rejects_invalid_payloads() {
    use std::io::Write;
    let mut image = [0u8; 128];
    image[..2].copy_from_slice(b"MZ");
    image[60] = 64;
    image[64..68].copy_from_slice(b"PE\0\0");
    image[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
    image[86..88].copy_from_slice(&0x2000u16.to_le_bytes());
    image[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
    // Exercise only the loader's metadata check. Never execute this data.
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&image).unwrap();
    wine::validate(&file).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.DLL");
    let cancel = AtomicBool::new(false);
    for byte in [0, 60, 64, 68, 87, 88] {
        let mut broken = image;
        broken[byte] = 0;
        fs::write(&path, broken).unwrap();
        assert!(
            probe_windows(&path, 48000, &cancel)
                .unwrap_err()
                .contains("PE32+")
        );
    }
    assert_eq!(wine::Layout::select(&path).unwrap().format, "Win VST2");
    assert!(Module::capture(&path, &Deadline::new(&cancel, 1)).is_err());
    assert!(wine::Layout::select(Path::new("wrapper.so")).is_err());
    let clap = dir.path().join("effect.clap");
    fs::write(&clap, image).unwrap();
    let native = Module::capture(&clap, &Deadline::new(&cancel, 1)).unwrap();
    assert!(!native.windows);
}
