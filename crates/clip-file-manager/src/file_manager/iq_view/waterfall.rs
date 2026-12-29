use egui::{Color32, ColorImage, Pos2, Rect, pos2};
use little_clip_core::{
    ImageThumbnail,
    engineering::iq::{Spectrum, Waterfall},
};
use std::ops::Range;

pub(super) struct Image {
    pub data: Waterfall,
    pub pixels: ColorImage,
    pub low_dbfs: f32,
    pub high_dbfs: f32,
    pub has_absolute_axis: bool,
}

impl Image {
    pub(super) fn prepare(data: Waterfall, has_absolute_axis: bool) -> Self {
        let limits = contrast(&data);
        let time = data.rows.len();
        let frequencies = data.rows[0].bins_dbfs.len();
        let mut pixels = Vec::with_capacity(time * frequencies);
        for row in &data.rows {
            pixels.extend(row.bins_dbfs.iter().map(|&value| tone(value, limits)));
        }
        Self {
            data,
            pixels: ColorImage::new([frequencies, time], pixels),
            low_dbfs: limits.0,
            high_dbfs: limits.1,
            has_absolute_axis,
        }
    }
}

pub(super) struct Point<'a> {
    pub spectrum: &'a Spectrum,
    pub bin: usize,
}

pub(super) fn image_rect(frame: &Waterfall, rect: Rect, view: &Range<u64>) -> Rect {
    let time = window_edges(frame);
    let to_y = |offset: f64| {
        let relative = (i128::from(frame.samples.start) - i128::from(view.start)) as f64 + offset;
        rect.top() + (relative / (view.end - view.start).max(1) as f64) as f32 * rect.height()
    };
    Rect::from_min_max(
        pos2(rect.left(), to_y(time.start)),
        pos2(rect.right(), to_y(time.end)),
    )
}

pub(super) fn window_edges(frame: &Waterfall) -> Range<f64> {
    let first = &frame.rows[0].samples;
    let last = &frame.rows[frame.rows.len() - 1].samples;
    let width = (first.end - first.start) as f64;
    let center = (first.start - frame.samples.start) as f64 + width * 0.5;
    let distance = (last.start - first.start) as f64;
    // The FFT centers are evenly spaced to within a sample. Clip the half-row
    // margins separately so zooming does not stretch the centers to the edges.
    let half_row = if frame.rows.len() == 1 {
        width * 0.5
    } else {
        distance / (frame.rows.len() - 1) as f64 * 0.5
    };
    center - half_row..center + distance + half_row
}

pub(super) fn strip_pixels(data: &Waterfall) -> ImageThumbnail {
    let limits = contrast(data);
    let width = data.rows.len();
    let bins = data.rows[0].bins_dbfs.len();
    let height = bins.min(64);
    let mut pixels = Vec::with_capacity(width * height * 4);
    for strip_row in (0..height).rev() {
        let first = strip_row * bins / height;
        let end = (strip_row + 1) * bins / height;
        for spectrum in &data.rows {
            // Preserve thin carriers when several FFT bins share a screen row.
            let peak = spectrum.bins_dbfs[first..end]
                .iter()
                .copied()
                .filter(|value| value.is_finite())
                .fold(f32::NEG_INFINITY, f32::max);
            pixels.extend_from_slice(&tone(peak, limits).to_array());
        }
    }
    ImageThumbnail {
        width: width as u32,
        height: height as u32,
        premultiplied_rgba: pixels,
    }
}

pub(super) fn point(frame: &Waterfall, rect: Rect, position: Pos2) -> Option<Point<'_>> {
    let time = time_fraction(rect, position);
    let last = frame.rows.len().checked_sub(1)?;
    let row = ((time * frame.rows.len() as f32) as usize).min(last);
    let spectrum = &frame.rows[row];
    let frequency_fraction = super::plot::x_fraction(rect, position.x);
    let bin = super::plot::bin_at_fraction(frequency_fraction, spectrum.bins_dbfs.len());
    spectrum.bins_dbfs.get(bin)?;
    Some(Point { spectrum, bin })
}

pub(super) fn time_fraction(rect: Rect, position: Pos2) -> f32 {
    ((position.y - rect.top()) / rect.height().max(f32::EPSILON)).clamp(0.0, 1.0)
}

fn contrast(data: &Waterfall) -> (f32, f32) {
    let mut histogram = [0_u32; 221];
    let mut count = 0;
    for value in data.rows.iter().flat_map(|row| row.bins_dbfs.iter()) {
        if value.is_finite() {
            let bin = (value + 180.0).round().clamp(0.0, 220.0) as usize;
            histogram[bin] += 1;
            count += 1;
        }
    }
    let low = percentile(&histogram, count / 5).min(-25.0);
    let high = percentile(&histogram, count.saturating_sub(count / 400)).max(low + 25.0);
    (low, high)
}

fn percentile(histogram: &[u32], target: u32) -> f32 {
    let mut total = 0;
    for (index, count) in histogram.iter().enumerate() {
        total += count;
        if total >= target.max(1) {
            return index as f32 - 180.0;
        }
    }
    -65.0
}

fn tone(value: f32, (low, high): (f32, f32)) -> Color32 {
    if !value.is_finite() {
        return Color32::from_rgb(20, 21, 29);
    }
    const COLORS: [[u8; 3]; 5] = [
        [8, 12, 26],
        [24, 35, 76],
        [23, 99, 145],
        [56, 196, 179],
        [255, 196, 86],
    ];
    let value = (((value - low) / (high - low)).clamp(0.0, 1.0) * 4.0).min(3.999);
    let floor = value.floor() as usize;
    let fraction = value - floor as f32;
    let [red, green, blue] = std::array::from_fn(|channel| {
        let from = f32::from(COLORS[floor][channel]);
        let to = f32::from(COLORS[floor + 1][channel]);
        (from + (to - from) * fraction).round() as u8
    });
    Color32::from_rgb(red, green, blue)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn texture_and_pointer_share_frequency_columns_and_time_rows() {
        let row = |start, levels: [f32; 3]| Spectrum {
            samples: start..start + 8,
            sample_rate_hz: Some(250_000.0),
            center_hz: None,
            crosses_tuning: false,
            finite_samples: 8,
            noise_bandwidth_hz: None,
            bins_dbfs: levels.into(),
        };
        let waterfall = Waterfall {
            samples: 0..16,
            rows: vec![row(0, [-45.0, -90.0, -52.0]), row(8, [-76.0, -79.0, -16.0])],
            sampled: false,
        };
        let image = Image::prepare(waterfall, false);
        assert_eq!(image.pixels.resolution(), [3, 2]);
        let rect = Rect::from_min_size(pos2(20.0, 30.0), vec2(300.0, 200.0));
        assert_eq!(image_rect(&image.data, rect, &(0..16)), rect);
        for (position, time_row, bin) in [(pos2(70.0, 80.0), 0, 0), (pos2(270.0, 180.0), 1, 2)] {
            let point = point(&image.data, rect, position).unwrap();
            assert_eq!(point.spectrum.samples.start, time_row as u64 * 8);
            assert_eq!(point.bin, bin);
            assert_eq!(
                image.pixels.pixels()[time_row * 3 + bin],
                tone(
                    point.spectrum.bins_dbfs[bin],
                    (image.low_dbfs, image.high_dbfs)
                )
            );
        }
    }

    #[test]
    fn strip_keeps_time_left_to_right_and_preserves_high_frequency_peaks() {
        let row = |sample, bin| {
            let mut levels = vec![-120.0; 128];
            levels[bin] = -20.0;
            Spectrum {
                samples: sample..sample + 128,
                sample_rate_hz: Some(250_000.0),
                center_hz: Some(433_920_000.0),
                crosses_tuning: false,
                finite_samples: 128,
                noise_bandwidth_hz: None,
                bins_dbfs: levels,
            }
        };
        let data = Waterfall {
            samples: 0..256,
            rows: vec![row(0, 127), row(128, 0)],
            sampled: false,
        };
        let strip = strip_pixels(&data);
        let ink = |x, y| {
            let offset = (y * strip.width as usize + x) * 4;
            &strip.premultiplied_rgba[offset..offset + 4]
        };
        let limits = contrast(&data);
        assert_eq!([strip.width, strip.height], [2, 64]);
        assert_eq!(ink(0, 0), tone(-20.0, limits).to_array());
        assert_eq!(ink(1, 63), tone(-20.0, limits).to_array());
        assert_eq!(ink(0, 63), tone(-120.0, limits).to_array());
    }

    #[test]
    fn overlapping_fft_rows_stay_at_their_measured_times_when_zoomed() {
        let row = |start| Spectrum {
            samples: start..start + 4096,
            sample_rate_hz: None,
            center_hz: None,
            crosses_tuning: false,
            finite_samples: 4096,
            noise_bandwidth_hz: None,
            bins_dbfs: vec![-45.0, -90.0],
        };
        let span = 9_000..13_608;
        let frame = Waterfall {
            samples: span.clone(),
            rows: vec![row(9_000), row(9_256), row(9_512)],
            sampled: false,
        };
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 4608.0));
        let image = image_rect(&frame, rect, &span);
        assert!(!image.contains(pos2(100.0, 461.0)));
        for center in [2048, 2304, 2560] {
            let position = pos2(100.0, center as f32);
            let time = super::super::plot::sample_fraction(&span, time_fraction(rect, position));
            let window = &point(&frame, image, position).unwrap().spectrum.samples;
            assert_eq!(time, 9_000 + center);
            assert_eq!(time, window.start + 2048);
        }
    }
}
