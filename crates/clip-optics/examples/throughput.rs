//! Compare complete centered transforms and a three-band native photo relay.
//! Run with `cargo run --release -p clip-optics --example throughput --features cuda-fft`.
//! Timings include packing, both transfers, synchronization and normalization.
use clip_optics::{
    C,
    field::{Field, accelerator},
    mask::{Mask, Preset},
    relay::{
        Relay,
        photograph::{Exposure, Layout},
    },
};
use std::{hint::black_box, time::Instant};

fn trial<T>(calculate: impl FnOnce() -> T) -> (T, f64) {
    let start = Instant::now();
    let output = black_box(calculate());
    (output, start.elapsed().as_secs_f64() * 1000.)
}

fn timing(field: &mut Field) -> (f64, f64) {
    let (_, first) = trial(|| field.fft(false));
    let mut pairs = [0.; 3];
    for sample in &mut pairs {
        let (_, elapsed) = trial(|| {
            field.fft(true);
            field.fft(false)
        });
        *sample = elapsed / 2.;
    }
    pairs.sort_by(f64::total_cmp);
    (first, pairs[1])
}

fn fft(n: usize) -> Result<(), String> {
    let layout = Layout::new([n as u32; 2], 1.)?;
    let grid = layout.grid(8., 550.)?;
    let mut a = Field::generate(grid, |x, y| C::new(x + y * x, y - x * x));
    let mut b = a.clone();
    let (first, cpu) = timing(&mut a);
    let (((_, gpu), report), total) = trial(|| accelerator::batch(n, || timing(&mut b)));
    if let Some(e) = report.fallback {
        return Err(e);
    }
    assert_eq!(report.transforms, 7);
    let err = (a
        .samples()
        .iter()
        .zip(b.samples())
        .map(|(a, b)| (a - b).norm_sqr())
        .sum::<f64>()
        / a.samples().iter().map(C::norm_sqr).sum::<f64>())
    .sqrt();
    assert!(err < 2e-11);
    println!(
        "{n:4}  CPU first {first:7.2} ms, median {cpu:7.2} ms    CUDA plan + 7 calls {total:8.2} ms, median {gpu:7.2} ms    relative L2 {err:.2e}"
    );
    Ok(())
}

fn render(layout: Layout) -> Result<Vec<f32>, String> {
    let relay = Relay::default();
    let mask = Mask {
        preset: Preset::HighPass,
        ..Mask::default()
    };
    let mut rgb = Vec::with_capacity(layout.pixels() * 3);
    for nm in [625., 545., 455.] {
        let exposure = Exposure {
            layout,
            grid: layout.grid(8., nm)?,
            relay: &relay,
            mask: &mask,
            image_mask: None,
            cancel: &false.into(),
            reference_nm: 545.,
            upright: true,
        };
        let sample = |i: usize| C::from(((i * 797 + 19) % 1051) as f64 / 1051.);
        rgb.extend(
            exposure
                .illuminated(Default::default(), 1., None, sample, || {})?
                .values,
        );
    }
    Ok(rgb)
}

fn photo(n: u32) -> Result<(), String> {
    let layout = Layout::new([n, 2 * n / 3], 1.)?;
    let (reference, cpu) = trial(|| render(layout));
    let ((result, report), gpu) = trial(|| accelerator::batch(layout.side(), || render(layout)));
    if let Some(e) = report.fallback {
        return Err(e);
    }
    assert_eq!(report.transforms, 6);
    let err = reference?
        .iter()
        .zip(result?)
        .map(|(a, b)| (a - b).abs())
        .fold(0f32, f32::max);
    assert!(err < 1e-6);
    println!(
        "{n} × {} native RGB high pass, CPU {cpu:.1} ms, GPU incl. plan {gpu:.1} ms, max ΔI {err:.2e} on {}",
        2 * n / 3,
        report.device.unwrap()
    );
    Ok(())
}

fn main() -> Result<(), String> {
    for n in [256, 512, 1024, 1080, 2048, 3072, 4096] {
        fft(n)?
    }
    for n in [1024, 2048, 3072, 4096] {
        photo(n)?
    }
    Ok(())
}
