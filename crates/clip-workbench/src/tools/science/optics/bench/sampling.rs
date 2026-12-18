//! Box integration over true pixel edges. The same weights resample all
//! Stokes components, linear camera measurements and emissive photographs.
mod photo;
use image::{Rgb, Rgb32FImage};
pub(super) use photo::{Cache, Input, Samples, linear, linear_source};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn fitted([w, h]: [u32; 2], side: usize) -> (u32, u32) {
    let scale = side as f64 / w.max(h) as f64;
    let scaled = |v: u32| (v as f64 * scale).round().clamp(1., side as f64) as u32;
    (scaled(w), scaled(h))
}

pub(super) fn channel([r, g, b]: [f32; 3], band: Option<usize>) -> f64 {
    f64::from(band.map_or(0.2126 * r + 0.7152 * g + 0.0722 * b, |k| [r, g, b][k]))
}

pub(super) fn footprint(
    [x, y]: [u32; 2],
    [w, h]: [u32; 2],
    [nw, nh]: [u32; 2],
    mut add: impl FnMut(u32, u32, f64),
) {
    let edges = |i: u32, n: u32, m: u32| {
        let scale = f64::from(n) / f64::from(m);
        let a = i as f64 * scale;
        let b = (i + 1) as f64 * scale;
        ((a as u32)..(b.ceil() as u32).min(n), move |k: u32| {
            (b.min((k + 1) as f64) - a.max(k as f64)) / scale
        })
    };
    let (rows, vertical) = edges(y, h, nh);
    let (cols, horizontal) = edges(x, w, nw);
    for y in rows {
        let wy = vertical(y);
        for x in cols.clone() {
            add(x, y, wy * horizontal(x));
        }
    }
}

pub(super) fn average(
    size: [u32; 2],
    dest: [u32; 2],
    cancel: &AtomicBool,
    pixel: impl Fn(u32, u32) -> [f32; 3],
) -> Result<Rgb32FImage, String> {
    integrate(size, dest, cancel, pixel, None)
}

/// Optionally retain the highest contributing sensor value in each channel.
/// A saturated texel with a small area may hardly affect the mean.
pub(super) fn integrate(
    size: [u32; 2],
    dest: [u32; 2],
    cancel: &AtomicBool,
    pixel: impl Fn(u32, u32) -> [f32; 3],
    mut peaks: Option<&mut Rgb32FImage>,
) -> Result<Rgb32FImage, String> {
    let [width, height] = dest;
    if peaks
        .as_ref()
        .is_some_and(|p| p.dimensions() != (width, height))
    {
        return Err("Peak image and integration grid do not match.".into());
    }
    let mut image = Rgb32FImage::new(width, height);
    for y in 0..height {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        for x in 0..width {
            let mut sum = [0f64; 3];
            let mut high = [f32::NEG_INFINITY; 3];
            footprint([x, y], size, dest, |u, v, weight| {
                let rgb = pixel(u, v);
                for k in 0..3 {
                    sum[k] += weight * f64::from(rgb[k]);
                    if peaks.is_some() && weight > 0. {
                        high[k] = high[k].max(rgb[k]);
                    }
                }
            });
            if let Some(peak) = peaks.as_mut() {
                peak[(x, y)] = Rgb(high);
            }
            let color = sum.map(|v| v as f32);
            if !color.iter().all(|v| v.is_finite()) {
                return Err("The exposure contains NaN or infinite samples.".into());
            }
            image[(x, y)] = Rgb(color);
        }
    }
    Ok(image)
}

#[test]
fn non_integral_width_preserves_the_mean_and_center_of_light() {
    let out = average([3, 1], [2, 1], &false.into(), |x, _| {
        [if x == 1 { 1. } else { 0. }; 3]
    })
    .unwrap();
    for p in out.pixels() {
        assert_eq!(p.0, [1. / 3.; 3]);
    }
    let up = average([1, 1], [3, 5], &false.into(), |_, _| [0.7; 3]).unwrap();
    assert!(up.pixels().all(|p| p.0 == [0.7; 3]));
}
