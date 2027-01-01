//! Optional prefix estimates. Use the media worker's pinned input, timeouts
//! and decoder limits. Failure here must leave the container columns intact.
use super::*;
use image::RgbImage;
use std::{io::Seek, time::Duration};

const SECONDS: f64 = 30.;
const FPS: u32 = 4;
const PICTURE_FIELDS: &[Field] = &[
    Field::Cuts,
    Field::ShotLength,
    Field::MotionScore,
    Field::Bars,
    Field::ActiveAspect,
];

pub(super) fn video(input: &Input<'_>, out: &mut Summary) {
    if input.wants(PICTURE_FIELDS)
        && let Some(sample) = pictures(input)
    {
        sample.publish(out);
    }
    if input.wants(&[Field::Speech])
        && out.count(Field::AudioTracks).is_some_and(|n| n != 0)
        && let Some(samples) = samples(input, media_backend::VIDEO_FORMATS, 16000, 1)
        && let Some(ratio) = speech(&samples, input.cancel)
    {
        out.measurement(Field::Speech, ratio, format!("≈{:.1}%", 100. * ratio));
    }
}

fn pictures(input: &Input<'_>) -> Option<Sample> {
    let job = media_backend::VideoPreview {
        frame: media_backend::VideoFrame::new(media_backend::VIDEO_FORMATS, 128, 96),
        fps: FPS,
        frames: FPS * SECONDS as u32,
        duration: Some(SECONDS),
    };
    let result = media_backend::video_preview_request(&job)
        .ok()?
        .arg_owned_content_file(input.file.try_clone().ok()?)
        .ok()?
        .timeout(Duration::from_secs(6))
        .max_output_bytes(4 << 20)
        .run_cancellable(input.cancel)
        .ok()?;
    if !result.status.success() || result.stdout_truncated {
        return None;
    }
    let mut sample = Sample::default();
    for data in little_clip_core::animation::extract_mjpeg_frames_from_bytes(&result.stdout)
        .into_iter()
        .take(job.frames as usize)
    {
        if input.cancel.load(Ordering::Relaxed) {
            return None;
        }
        let mut reader =
            image::ImageReader::with_format(std::io::Cursor::new(data), image::ImageFormat::Jpeg);
        let mut limits = little_clip_core::item::raster_preview_limits();
        limits.max_image_width = Some(job.frame.width);
        limits.max_image_height = Some(job.frame.height);
        reader.limits(limits);
        sample.add(reader.decode().ok()?.into_rgb8());
    }
    Some(sample)
}

pub(in crate::file_manager::metadata::read) fn samples(
    input: &Input<'_>,
    formats: &str,
    rate: u32,
    channels: u16,
) -> Option<Vec<f32>> {
    let mut output = tempfile::tempfile().ok()?;
    let mut settings = media_backend::AudioRender::new(
        vec![media_backend::AudioInput {
            formats: formats.into(),
            stream: None,
        }],
        "wav",
    );
    settings.sample_rate = Some(rate);
    settings.channels = Some(channels);
    settings.codec = Some("pcm_f32le".into());
    settings.range = Some((0., SECONDS));
    let result = media_backend::render_audio_to_request(&settings, &output)
        .ok()?
        .arg_owned_content_file(input.file.try_clone().ok()?)
        .ok()?
        .resource_limit(rustix::process::Resource::Fsize, 12 << 20)
        .timeout(Duration::from_secs(5))
        .run_cancellable(input.cancel)
        .ok()?;
    if !result.status.success() {
        return None;
    }
    output.rewind().ok()?;
    let mut reader = hound::WavReader::new(std::io::BufReader::new(output)).ok()?;
    if reader.spec().channels != channels || reader.spec().sample_rate != rate {
        return None;
    }
    let samples = reader
        .samples::<f32>()
        .take(rate as usize * SECONDS as usize * usize::from(channels))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    (!samples.is_empty() && samples.iter().all(|x| x.is_finite())).then_some(samples)
}

fn speech(data: &[f32], cancel: &AtomicBool) -> Option<f64> {
    let mut vad = earshot::Detector::default();
    let frames = data.as_chunks::<{ earshot::FRAME_SIZE }>().0;
    let count = frames.len();
    let mut voiced = 0;
    for frame in frames {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        voiced += usize::from(vad.predict(frame.as_slice()).is_voice());
    }
    (count > 0).then(|| voiced as f64 / count as f64)
}

#[derive(Default)]
struct Sample {
    previous: Option<RgbImage>,
    frames: u32,
    cuts: u32,
    movement: f64,
    borders: Option<[u32; 2]>,
}

impl Sample {
    fn add(&mut self, frame: RgbImage) {
        if let Some(prev) = self
            .previous
            .as_ref()
            .filter(|p| p.dimensions() == frame.dimensions())
        {
            let (delta, change) = difference(prev, &frame);
            // A large spatial change plus a different color distribution rejects
            // most pans and object motion. This remains a sampled estimate.
            if delta > 0.18 && change > 0.45 {
                self.cuts += 1
            } else {
                self.movement += delta
            }
        }
        if let Some([x, y]) = borders(&frame) {
            self.borders = Some(self.borders.map_or([x, y], |[a, b]| [a.min(x), b.min(y)]));
        }
        self.frames += 1;
        self.previous = Some(frame)
    }

    fn publish(self, out: &mut Summary) {
        if self.frames < 2 {
            return;
        }
        let seconds = f64::from(self.frames) / f64::from(FPS);
        let shot = seconds / f64::from(self.cuts + 1);
        out.amount(Field::Cuts, self.cuts.into(), format!("≈{}", self.cuts));
        out.measurement(Field::ShotLength, shot, format!("≈{shot:.2} s"));
        let pairs = self.frames - 1 - self.cuts;
        if pairs > 0 {
            let delta = self.movement / f64::from(pairs);
            out.measurement(Field::MotionScore, delta, format!("≈{:.1}%", 100. * delta))
        }
        if let (Some(image), Some([x, y])) = (self.previous, self.borders) {
            let (w, h) = image.dimensions();
            let (x, y) = (if x >= 2 { x } else { 0 }, if y >= 2 { y } else { 0 });
            out.text(
                Field::Bars,
                match (x > 0, y > 0) {
                    (true, true) => "Windowbox",
                    (true, false) => "Pillarbox",
                    (false, true) => "Letterbox",
                    (false, false) => "None",
                },
            );
            out.aspect(
                Field::ActiveAspect,
                w.saturating_sub(2 * x),
                h.saturating_sub(2 * y),
            );
        }
    }
}

fn difference(a: &RgbImage, b: &RgbImage) -> (f64, f64) {
    let mut bins = [0i32; 48];
    let mut sum = 0u64;
    for (i, (&x, &y)) in a.as_raw().iter().zip(b.as_raw()).enumerate() {
        sum += u64::from(x.abs_diff(y));
        let offset = i % 3 * 16;
        bins[offset + usize::from(x >> 4)] += 1;
        bins[offset + usize::from(y >> 4)] -= 1;
    }
    let n = a.as_raw().len().max(1) as f64;
    let shift = bins.into_iter().map(i32::unsigned_abs).sum::<u32>();
    (sum as f64 / (255. * n), f64::from(shift) / (2. * n))
}

fn borders(frame: &RgbImage) -> Option<[u32; 2]> {
    let (w, h) = frame.dimensions();
    let (mut x, mut y) = (w, h);
    for (i, j, pixel) in frame.enumerate_pixels() {
        if pixel.0.iter().any(|&c| c > 20) {
            x = x.min(i).min(w - i - 1);
            y = y.min(j).min(h - j - 1);
        }
    }
    (x < w).then_some([x, y])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cuts_are_separate_from_motion_and_bars_are_persistent() {
        let mut sample = Sample::default();
        for color in [[250, 0, 0], [250, 0, 0], [0, 0, 250], [0, 0, 250]] {
            let frame = RgbImage::from_fn(64, 40, |_, y| {
                image::Rgb(if (4..36).contains(&y) { color } else { [0; 3] })
            });
            sample.add(frame);
        }
        let mut out = Summary::default();
        sample.publish(&mut out);
        assert_eq!(out.count(Field::Cuts), Some(1));
        assert_eq!(out.cell(Field::MotionScore), "≈0.0%");
        assert_eq!(out.cell(Field::Bars), "Letterbox");
        assert_eq!(out.cell(Field::ActiveAspect), "2:1");
    }

    #[test]
    fn silence_is_not_speech_and_cancelled_estimates_are_discarded() {
        let silence = vec![0.; 16000];
        assert_eq!(speech(&silence, &AtomicBool::new(false)), Some(0.));
        assert_eq!(speech(&silence, &AtomicBool::new(true)), None);
    }
}
