//! Bounded sequential timeline sampling.
use super::*;
use clip_media_protocol::{
    VideoTimeline,
    timeline::{MAX_IMAGE, MAX_PROGRESS, MAX_SNAPSHOTS},
};
use std::time::{Duration, Instant};

pub(crate) fn render(
    file: File,
    job: &VideoTimeline,
    output: &mut impl Write,
    stream: bool,
) -> Result<()> {
    if stream && (job.start_ms != Some(0) || job.frame.height != 64) {
        return Err("Progressive timelines require a full strip from zero".into());
    }
    let progress = stream.then(|| Snapshots::new(output));
    let image = render_image(file, job, progress)?;
    let bytes = encode(image)?;
    if stream {
        if bytes.len() > MAX_IMAGE {
            return Err("Timeline result exceeds the stream limit".into());
        }
        output.write_all(&0u32.to_le_bytes()).map_err(message)?;
    }
    output.write_all(&bytes).map_err(message)?;
    output.flush().map_err(message)
}

fn render_image(
    file: File,
    job: &VideoTimeline,
    progress: Option<Snapshots<'_>>,
) -> Result<frame::Video> {
    let (frame, discard) = sampling(job)?;
    let fps = sampling_rate(job.columns, job.duration_ms)?;
    let mut source = VideoSource::open(
        file,
        &frame,
        discard,
        job.decoder_threads.unwrap_or(2),
        std::time::Duration::from_secs(240),
    )?;
    let Some(first) = source.next_frame()? else {
        return Err("No timeline frames".into());
    };
    let origin = source.origin as f64 / 1_000_000.0 + frame.seconds;
    let spec = format!(
        "setpts=PTS-{origin:.9}/TB,{}scale=1:{}:flags=area,format=pix_fmts=yuvj444p",
        orientation(first.matrix.as_ref())?,
        job.frame.height,
    );
    let mut graph = FrameFilter::new(&first.image, &source, &spec)?;
    let first = scaled_column(&mut graph, first)?;
    let image = pack_columns(&mut source, &mut graph, first, job, fps, progress)?;
    // A seek can return a preceding keyframe even beyond EOF. Do not invent
    // content for a window that starts after the last source frame.
    // Rescale the decoded end instead of rounding a sub-frame request to
    // coarse container ticks. Keyframe-only decoding cannot prove the end.
    if let Some(start @ 1..) = job.start_ms
        && matches!(discard, ffmpeg::Discard::Default)
        && let Some(end) = source.last_end
        && end
            .rescale(source.time_base, ffmpeg::rescale::TIME_BASE)
            .saturating_sub(source.origin)
            <= (start * 1000) as i64
    {
        return Err("No video frames in the requested window".into());
    }
    Ok(image)
}

struct Snapshots<'a> {
    output: &'a mut dyn Write,
    remaining: usize,
    next_column: usize,
    last: Option<Instant>,
}

impl<'a> Snapshots<'a> {
    fn new(output: &'a mut dyn Write) -> Self {
        Self {
            output,
            remaining: MAX_PROGRESS,
            next_column: 0,
            last: None,
        }
    }

    fn publish(&mut self, image: &mut frame::Video, held: &frame::Video, end: usize) -> Result<()> {
        let width = image.width() as usize;
        if end < self.next_column
            || self.remaining == 0
            || self
                .last
                .is_some_and(|t| t.elapsed() < Duration::from_millis(50))
        {
            return Ok(());
        }
        // Extend the most recent sample over the still unknown suffix.
        // Never encode uninitialized columns. Every later run overwrites its
        // own complete span, leaving the final JPEG identical to a direct run.
        fill_columns(image, held, end..width)?;
        let bytes = encode(image.clone())?;
        let size = 4 + bytes.len();
        if size > self.remaining {
            self.remaining = 0;
            return Ok(());
        }
        self.output
            .write_all(&(bytes.len() as u32).to_le_bytes())
            .map_err(message)?;
        self.output.write_all(&bytes).map_err(message)?;
        self.output.flush().map_err(message)?;
        self.remaining -= size;
        self.next_column = end + width.div_ceil(MAX_SNAPSHOTS);
        self.last = Some(Instant::now());
        Ok(())
    }
}

fn pack_columns(
    source: &mut VideoSource,
    graph: &mut FrameFilter,
    mut held: frame::Video,
    job: &VideoTimeline,
    fps: ffmpeg::Rational,
    mut progress: Option<Snapshots<'_>>,
) -> Result<frame::Video> {
    let mut image = frame::Video::new(
        ffmpeg::format::Pixel::YUVJ444P,
        job.columns,
        job.frame.height,
    );
    if image.planes() != 3 {
        return Err("Cannot allocate video timeline planes".into());
    }
    image.set_pts(Some(0));
    // Match FFmpeg's fps filter. Local windows have an explicit origin even
    // when a seek returns a preceding frame. Keyframe streams start at the
    // first rounded presentation timestamp. Equal timestamps keep the last.
    let time_base = source.time_base;
    let tick = |column: &frame::Video| {
        column
            .pts()
            .map(|pts| pts.rescale(time_base, fps.invert()))
            .ok_or("Missing timeline timestamp")
    };
    let offset = if job.start_ms.is_some() {
        0
    } else {
        tick(&held)?
    };
    let width = job.columns as usize;
    let mut start = 0;
    while let Some(decoded) = source.next_frame()? {
        let next = scaled_column(graph, decoded)?;
        let boundary = tick(&next)?.saturating_sub(offset);
        let end = boundary.clamp(0, width as i64) as usize;
        if end > start {
            fill_columns(&mut image, &held, start..end)?;
            start = end;
            if start == width {
                return Ok(image);
            }
            if let Some(snapshots) = &mut progress {
                snapshots.publish(&mut image, &held, end)?;
            }
        }
        held = next;
    }
    // Hold the last sample through the end of the window, even when the
    // window is shorter than a single frame and ends just past EOF.
    fill_columns(&mut image, &held, start..width)?;
    Ok(image)
}

fn scaled_column(graph: &mut FrameFilter, decoded: DecodedVideoFrame) -> Result<frame::Video> {
    graph.source.source().add(&decoded.image).map_err(message)?;
    let mut column = frame::Video::empty();
    graph.sink.sink().frame(&mut column).map_err(message)?;
    Ok(column)
}

// A 25-frame video can occupy thousands of columns on a high-DPI display.
// Copy runs of the same color without cloning a frame for each screen pixel.
fn fill_columns(
    image: &mut frame::Video,
    column: &frame::Video,
    span: std::ops::Range<usize>,
) -> Result<()> {
    if column.width() != 1
        || column.height() != image.height()
        || column.format() != image.format()
        || column.planes() != 3
    {
        return Err("Unexpected timeline column format".into());
    }
    for plane in 0..3 {
        let input = column.stride(plane);
        let output = image.stride(plane);
        if input > i32::MAX as usize || output < span.end {
            return Err("Invalid timeline plane stride".into());
        }
        for (row, value) in image
            .data_mut(plane)
            .chunks_exact_mut(output)
            .zip(column.data(plane).chunks_exact(input))
        {
            row[span.clone()].fill(value[0]);
        }
    }
    Ok(())
}

fn sampling_rate(columns: u32, duration_ms: u64) -> Result<ffmpeg::Rational> {
    let scaled_columns = i64::from(columns) * 1000;
    let duration_ms = i64::try_from(duration_ms).map_err(message)?;
    let (mut numerator, mut denominator) = (0, 0);
    // SAFETY: the two output integers are distinct, writable stack locations.
    // The input duration and column count passed the sampling validation.
    unsafe {
        ffmpeg::ffi::av_reduce(
            &mut numerator,
            &mut denominator,
            scaled_columns,
            duration_ms,
            i64::from(i32::MAX),
        );
    }
    let rate = crate::checked_time_base(
        ffmpeg::Rational(numerator, denominator),
        "timeline sampling",
    )?;
    let expected = i128::from(scaled_columns) * i128::from(denominator);
    let actual = i128::from(numerator) * i128::from(duration_ms);
    // Reject a lossy approximation if it moves the full span by half a column.
    if 2 * (actual - expected).abs() >= 1000 * i128::from(denominator) {
        return Err("Timeline sampling rate loses column precision".into());
    }
    Ok(rate)
}

fn sampling(job: &VideoTimeline) -> Result<(VideoFrame, ffmpeg::Discard)> {
    validate(&job.frame)?;
    let start = job.start_ms.unwrap_or(0);
    if job.frame.seconds != 0.0
        || !(1..=16384).contains(&job.columns)
        || job
            .decoder_threads
            .is_some_and(|count| !(1..=8).contains(&count))
        || job.duration_ms == 0
        || start.saturating_add(job.duration_ms) > 9_000_000_000_000
    {
        return Err("Invalid timeline settings".into());
    }
    let mut frame = job.frame.clone();
    frame.seconds = start as f64 / 1000.0;
    let discard = if job.start_ms.is_some() && job.duration_ms <= 120_000 {
        ffmpeg::Discard::Default
    } else {
        ffmpeg::Discard::NonKey
    };
    Ok((frame, discard))
}

fn encode(mut image: frame::Video) -> Result<Vec<u8>> {
    image.remove_side_data(ffmpeg::util::frame::side_data::Type::DisplayMatrix);
    encode_image(
        &mut image,
        codec::Id::MJPEG,
        Some(2 * ffmpeg::ffi::FF_QP2LAMBDA),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elementary_mpeg_drains_the_last_picture_without_a_container_timestamp() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/video/synthetic.m2v");
        let job = VideoTimeline {
            frame: VideoFrame::new("mpegvideo", 1, 64),
            columns: 1078,
            start_ms: Some(0),
            duration_ms: 800,
            decoder_threads: Some(2),
        };
        let mut image = Vec::new();
        render(File::open(&path).unwrap(), &job, &mut image, false).unwrap();
        assert!(image.starts_with(&[0xff, 0xd8]));
        assert!(image.ends_with(&[0xff, 0xd9]));
        let mut streamed = Vec::new();
        render(File::open(path).unwrap(), &job, &mut streamed, true).unwrap();
        let reply = clip_media_protocol::timeline::parse(&streamed).unwrap();
        assert!(reply.snapshot.is_some());
        assert_eq!(reply.result, Some(image.as_slice()));
    }

    #[test]
    fn timeline_checks_decoder_budget_before_opening_input() {
        let mut job = VideoTimeline {
            frame: VideoFrame::new("mov", 1, 64),
            columns: 320,
            start_ms: Some(0),
            duration_ms: 8000,
            decoder_threads: None,
        };
        assert!(sampling(&job).is_ok());
        for count in [0, 1, 8, 9, 255] {
            job.decoder_threads = Some(count);
            assert_eq!(sampling(&job).is_ok(), (1..=8).contains(&count));
        }
    }

    #[test]
    fn timeline_rate_reduces_wide_terms_and_rejects_unrepresentable_cadence() {
        assert_eq!(sampling_rate(120, 30_000).unwrap(), ffmpeg::Rational(4, 1));
        assert_eq!(
            sampling_rate(10_000, 10_000_000_000).unwrap(),
            ffmpeg::Rational(1, 1000)
        );
        assert!(sampling_rate(1, 9_000_000_000_000).is_err());
    }
}
