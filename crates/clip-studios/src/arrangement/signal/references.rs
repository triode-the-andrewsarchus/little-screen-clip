//! Opt-in differential tests with saved projects and float exports made by
//! stock Audacity builds. The fixture folder contains synthetic audio only.
use super::*;
use clip_timeline::audacity;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

#[test]
#[ignore = "needs Audacity project/WAV pairs and the sandboxed compatibility worker"]
fn stock_exports() {
    let root = PathBuf::from(std::env::var_os("LITTLE_CLIP_TEST_REFERENCES").unwrap());
    let mut failures = vec![];
    for name in [
        "Dry3.aup3",
        "Wide.aup3",
        "Rich.aup3",
        "basic.aup4",
        "rich.aup4",
        "pitch-only.aup4",
        "Comp.aup3",
        "Threshold.aup3",
        "Chain.aup3",
        "edited.aup4",
        "Bass.aup3",
    ] {
        let (max, rms) = compare(&root.join(name));
        eprintln!("{name}: max {max}, rms {rms}");
        // A decramped shelf has a deliberately different high-frequency
        // response. Stock compressor lookahead can vary at a block edge.
        // Bound average energy as well as the worst transient.
        let (peak_limit, rms_limit) = match name {
            "Bass.aup3" => (0.001, 0.00032), // at least 70 dB below full scale
            "Threshold.aup3" | "Chain.aup3" => (0.001, 0.00001),
            _ => (2e-6, 1e-7),
        };
        if max > peak_limit || rms > rms_limit {
            failures.push((name, max, rms));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

fn compare(path: &Path) -> (f32, f64) {
    let cancel = AtomicBool::new(false);
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let s = audacity::load(db, "Reference", &cancel).unwrap();
    let mut reference = hound::WavReader::open(path.with_extension("wav")).unwrap();
    let spec = reference.spec();
    assert_eq!(spec.channels, 2);
    let start = if path.ends_with("Rich.aup3") {
        s.project.tracks[0].clips[0].start
    } else {
        s.project.start()
    };
    let mut r = Runtime::default()
        .renderer(s, spec.sample_rate, start, Mode::Bounce, Racks::new())
        .unwrap();
    let frames = reference.duration() as usize;
    // 124587 source frames at 44.1 kHz end at 135604.898 frames at
    // 48 kHz. Audacity 4's WAV export truncates the last partial frame.
    let rounded_tail = usize::from(path.ends_with("rich.aup4"));
    let available = (r.end_frame() - r.frame()) as usize;
    if path.ends_with("edited.aup4") || path.ends_with("Chain.aup3") {
        // Render the stock window for comparison, then allow the remaining
        // reverb to decay instead of truncating at an export block boundary.
        assert!(
            available >= frames,
            "{available} frames, expected at least {frames}"
        );
    } else {
        assert_eq!(available, frames + rounded_tail, "{}", path.display());
    }
    let mut samples = reference.samples::<f32>();
    let mut block = [[0.; 2]; 997];
    let mut error = 0f32;
    let mut energy = 0f64;
    for i in (0..frames).step_by(block.len()) {
        let count = (frames - i).min(block.len());
        r.read(&mut block[..count], &cancel).unwrap();
        for &s in block[..count].iter().flatten() {
            let d = s - samples.next().unwrap().unwrap();
            error = error.max(d.abs());
            energy += f64::from(d).powi(2);
        }
    }
    r.finish(&cancel).unwrap();
    assert!(samples.next().is_none());
    (error, (energy / (2 * frames) as f64).sqrt())
}
