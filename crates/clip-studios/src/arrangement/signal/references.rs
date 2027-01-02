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
    for name in [
        "Dry3.aup3",
        "Wide.aup3",
        "Rich.aup3",
        "basic.aup4",
        "rich.aup4",
        "pitch-only.aup4",
    ] {
        let (max, rms) = compare(&root.join(name));
        eprintln!("{name}: max {max}, rms {rms}");
        assert!(max <= 2e-6, "{name}: peak error {max}, RMS {rms}");
    }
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
    assert_eq!(
        (r.end_frame() - r.frame()) as usize,
        frames + rounded_tail,
        "{}",
        path.display()
    );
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
