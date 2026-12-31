//! Bounded video decoding with actual source clocks and display orientation.
pub(super) mod bpg;
mod preview;
use clip_media_protocol::{VideoFrame, VideoFrameInfo, VideoStream};
use ffmpeg::{Rescale, codec, filter, format, frame, media};
use ffmpeg_next as ffmpeg;
pub(super) use preview::render as preview;
mod timeline;
use std::{fs::File, io::Write};
pub(super) use timeline::render as timeline;

type Result<T> = std::result::Result<T, String>;
const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;

// A video strip needs both an ordinary video stream and a small first frame.
// The probe remains useful even when the stream is too large or undecodable.
pub(super) fn poster(file: File, output: &mut impl Write) -> Result<()> {
    use clip_media_protocol::{MAX_PLAYBACK_PIXELS, MAX_POSTER_BYTES, POSTER_EDGE, VIDEO_FORMATS};
    let len = file.metadata().map_err(message)?.len();
    let mut input = crate::probe::open_input(file.try_clone().map_err(message)?, VIDEO_FORMATS)?;
    let value = crate::probe::describe(&mut input, len);
    crate::write_preview_probe(&value, output)?;
    let mut job = VideoFrame::new(VIDEO_FORMATS, POSTER_EDGE, POSTER_EDGE);
    job.max_source_pixels = MAX_PLAYBACK_PIXELS;
    let Ok(stream) = select_stream(&input, &job.stream) else {
        return Ok(());
    };
    let metadata = &value["streams"][stream.index()];
    let width = metadata["width"].as_u64().unwrap_or_default();
    let height = metadata["height"].as_u64().unwrap_or_default();
    if !clip_media_protocol::playback_dimensions(width, height) {
        return Ok(());
    }
    // Measuring an elementary MPEG stream consumes its packets. Only this
    // demuxer needs to rewind and reopen the still-pinned file.
    if input.format().name() == "mpegvideo" {
        drop(input);
        input = crate::probe::open_input(file, VIDEO_FORMATS)?;
    }
    let mut frame = Vec::new();
    // For a single small still, frame threading decodes extra packets before
    // the first frame can be returned. Larger sources benefit from two threads.
    let threads = if width * height <= 640 * 360 { 1 } else { 2 };
    let result = VideoSource::from_input(input, &job, ffmpeg::Discard::Default, threads)
        .and_then(|source| snapshot_from_source(source, &job, &mut frame));
    if result.is_ok() && frame.len() <= MAX_POSTER_BYTES {
        output.write_all(&frame).map_err(message)?;
    }
    Ok(())
}

pub(super) fn snapshot(file: File, job: &VideoFrame, output: &mut impl Write) -> Result<()> {
    validate(job)?;
    let source = VideoSource::open(
        file,
        job,
        ffmpeg::Discard::Default,
        2,
        std::time::Duration::from_secs(30),
    )?;
    snapshot_from_source(source, job, output)
}

fn snapshot_from_source(
    mut source: VideoSource,
    job: &VideoFrame,
    output: &mut impl Write,
) -> Result<()> {
    let Some(decoded) = snapshot_frame(&mut source, job)? else {
        return Ok(());
    };
    let spec = scale_spec(decoded.matrix.as_ref(), job, "rgba")?;
    let mut graph = FrameFilter::new(&decoded.image, &source, &spec)?;
    graph.source.source().add(&decoded.image).map_err(message)?;
    let mut filtered = frame::Video::empty();
    graph.sink.sink().frame(&mut filtered).map_err(message)?;
    filtered.remove_side_data(ffmpeg::util::frame::side_data::Type::DisplayMatrix);
    write_snapshot(&mut filtered, decoded.seconds, output)
}

fn snapshot_frame(source: &mut VideoSource, job: &VideoFrame) -> Result<Option<DecodedVideoFrame>> {
    let mut previous = None;
    while let Some(decoded) = source.next_frame()? {
        if job.at_or_before {
            if decoded.seconds > job.seconds {
                break;
            }
            previous = Some(decoded);
        } else if !job.accurate || decoded.seconds + 0.000001 >= job.seconds {
            return Ok(Some(decoded));
        }
    }
    // Empty success permits a preceding-seek-point retry for sparse clips.
    Ok(previous)
}

fn write_snapshot(image: &mut frame::Video, seconds: f64, output: &mut impl Write) -> Result<()> {
    let png = encode_image(image, codec::Id::PNG, None)?;
    let info = VideoFrameInfo {
        seconds,
        width: image.width(),
        height: image.height(),
        encoded_bytes: png.len() as u32,
    };
    let header = serde_json::to_vec(&info).map_err(message)?;
    output
        .write_all(&(header.len() as u32).to_le_bytes())
        .map_err(message)?;
    output.write_all(&header).map_err(message)?;
    output.write_all(&png).map_err(message)?;
    output.flush().map_err(message)
}

fn validate(job: &VideoFrame) -> Result<()> {
    if job.version != 1
        || !job.seconds.is_finite()
        || !(0.0..9.0e9).contains(&job.seconds)
        || !(1..=4096).contains(&job.width)
        || !(1..=4096).contains(&job.height)
        || !(1..=8192 * 8192).contains(&job.max_source_pixels)
        || job.formats.is_empty()
        || job.formats.contains('\0')
    {
        return Err("Invalid video frame settings".into());
    }
    Ok(())
}

struct VideoSource {
    input: format::context::Input,
    decoder: codec::decoder::Video,
    stream: usize,
    time_base: ffmpeg::Rational,
    origin: i64,
    matrix: Option<[i32; 9]>,
    attached: bool,
    sequential_mpeg: bool,
    eof_sent: bool,
    max_source_pixels: u64,
    default_frame_duration: i64,
    rate: ffmpeg::Rational,
    last_end: Option<i64>,
}

struct DecodedVideoFrame {
    image: frame::Video,
    seconds: f64,
    matrix: Option<[i32; 9]>,
}
impl VideoSource {
    fn open(
        file: File,
        job: &VideoFrame,
        discard: ffmpeg::Discard,
        threads: u8,
        timeout: std::time::Duration,
    ) -> Result<Self> {
        let input = crate::probe::open_input_with_deadline(
            file,
            &job.formats,
            Some(std::time::Instant::now() + timeout),
        )?;
        Self::from_input(input, job, discard, threads)
    }

    fn from_input(
        mut input: format::context::Input,
        job: &VideoFrame,
        discard: ffmpeg::Discard,
        threads: u8,
    ) -> Result<Self> {
        // SAFETY: this dedicated process has finished its one-time library init.
        // Still/video frames may need larger planes than audio/probing jobs.
        unsafe {
            ffmpeg::ffi::av_max_alloc(256 * 1024 * 1024);
        }
        let stream = select_stream(&input, &job.stream)?;
        let index = stream.index();
        let time_base = crate::checked_time_base(stream.time_base(), "input video stream")?;
        let rate = [stream.avg_frame_rate(), stream.rate()]
            .into_iter()
            .find(|rate| rate.numerator() > 0 && rate.denominator() > 0)
            .unwrap_or(ffmpeg::Rational(25, 1));
        let default_frame_duration = 1_i64
            .rescale((rate.denominator(), rate.numerator()), time_base)
            .max(1);
        let attached = stream
            .disposition()
            .contains(format::stream::Disposition::ATTACHED_PIC);
        let matrix = stream_matrix(&stream)?;
        let sequential_mpeg =
            matches!(discard, ffmpeg::Discard::Default) && input.format().name() == "mpegvideo";
        let decoder = open_video_decoder(
            stream.parameters(),
            time_base,
            discard,
            threads,
            job.max_source_pixels,
        )?;
        // SAFETY: input owns this live format context throughout the read.
        let origin = unsafe { (*input.as_ptr()).start_time };
        let origin = if origin == ffmpeg::ffi::AV_NOPTS_VALUE {
            0
        } else {
            origin
        };
        if job.seconds > 0.0 && !attached {
            let target = (job.seconds * 1_000_000.0).round() as i64;
            let target = target.saturating_add(origin);
            input.seek(target, ..target).map_err(message)?;
        }
        Ok(Self {
            input,
            decoder,
            stream: index,
            time_base,
            origin,
            matrix,
            attached,
            sequential_mpeg,
            eof_sent: false,
            max_source_pixels: job.max_source_pixels,
            default_frame_duration,
            rate,
            last_end: None,
        })
    }

    fn next_frame(&mut self) -> Result<Option<DecodedVideoFrame>> {
        loop {
            let mut image = frame::Video::empty();
            match self.decoder.receive_frame(&mut image) {
                Ok(()) => return self.describe_frame(image).map(Some),
                Err(ffmpeg::Error::Eof) => return Ok(None),
                Err(ffmpeg::Error::Other { errno }) if errno == libc::EAGAIN => {}
                Err(error) => return Err(message(error)),
            }
            if self.eof_sent {
                return Err("Video decoder requested packets after EOF".into());
            }
            match self.next_packet()? {
                Some(packet) => self.decoder.send_packet(&packet).map_err(message)?,
                None => {
                    self.decoder.send_eof().map_err(message)?;
                    self.eof_sent = true;
                }
            }
        }
    }

    fn next_packet(&mut self) -> Result<Option<ffmpeg::Packet>> {
        loop {
            let mut packet = ffmpeg::Packet::empty();
            match packet.read(&mut self.input) {
                Ok(()) if packet.stream() == self.stream => return Ok(Some(packet)),
                Ok(()) => {}
                Err(ffmpeg::Error::Eof) => return Ok(None),
                Err(error) => return Err(message(error)),
            }
        }
    }

    fn describe_frame(&mut self, mut image: frame::Video) -> Result<DecodedVideoFrame> {
        check_dimensions(image.width(), image.height(), self.max_source_pixels)?;
        let timestamp = if self.attached {
            self.origin
                .rescale(ffmpeg::rescale::TIME_BASE, self.time_base)
        } else {
            image
                .timestamp()
                // Raw MPEG has no container PTS. Its delayed final picture can
                // arrive without even a best-effort clock when draining. Trust
                // only a contiguous preceding frame, never a seek or a keyframe gap.
                .or_else(|| {
                    self.last_end
                        .filter(|_| self.eof_sent && self.sequential_mpeg)
                })
                .ok_or("Decoded video timestamp unavailable")?
        };
        image.set_pts(Some(timestamp));
        let duration = image.packet().duration;
        self.last_end = Some(timestamp.saturating_add(if duration > 0 {
            duration
        } else {
            self.default_frame_duration
        }));
        let seconds = if self.attached {
            0.0
        } else {
            timestamp
                .rescale(self.time_base, ffmpeg::rescale::TIME_BASE)
                .saturating_sub(self.origin) as f64
                / 1_000_000.0
        };
        let matrix = image
            .side_data(ffmpeg::util::frame::side_data::Type::DisplayMatrix)
            .map(|side| display_matrix(side.data()))
            .transpose()?
            .or(self.matrix);
        Ok(DecodedVideoFrame {
            image,
            seconds,
            matrix,
        })
    }

    fn timestamp(&self, seconds: f64) -> i64 {
        ((seconds * 1_000_000.0).round() as i64)
            .saturating_add(self.origin)
            .rescale(ffmpeg::rescale::TIME_BASE, self.time_base)
    }
}

// Check both the container's declaration and the opened codec's dimensions.
// Individual decoded frames are checked again in case the stream changes size.
fn open_video_decoder(
    parameters: codec::Parameters,
    time_base: ffmpeg::Rational,
    discard: ffmpeg::Discard,
    threads: u8,
    pixel_budget: u64,
) -> Result<codec::decoder::Video> {
    // SAFETY: these parameters retain the demuxer that owns the selected
    // stream's initialized AVCodecParameters. No demuxer writes occur between
    // stream selection and these two reads. Copy the dimensions before moving
    // the parameters into the new context.
    let (width, height) = unsafe { ((*parameters.as_ptr()).width, (*parameters.as_ptr()).height) };
    check_dimensions(
        u32::try_from(width).map_err(message)?,
        u32::try_from(height).map_err(message)?,
        pixel_budget,
    )?;
    let context = codec::Context::from_parameters(parameters).map_err(message)?;
    let mut decoder = context.decoder();
    decoder.set_packet_time_base(time_base);
    decoder.skip_frame(discard);
    // Set only the count. Config::default() also disables libav's frame
    // and slice threading. Keep the same codec selection as Decoder::video.
    let codec = decoder
        .codec()
        .or_else(|| codec::decoder::find(decoder.id()))
        .ok_or_else(|| message(ffmpeg::Error::DecoderNotFound))?;
    let mut options = ffmpeg::Dictionary::new();
    options.set("threads", &threads.to_string());
    let decoder = decoder
        .open_as_with(codec, options)
        .and_then(|opened| opened.video())
        .map_err(message)?;
    check_dimensions(decoder.width(), decoder.height(), pixel_budget)?;
    Ok(decoder)
}

fn check_dimensions(width: u32, height: u32, budget: u64) -> Result<()> {
    if width == 0
        || height == 0
        || width > 16384
        || height > 16384
        || u64::from(width) * u64::from(height) > budget
    {
        Err("Video source dimensions exceed the frame budget".into())
    } else {
        Ok(())
    }
}

fn select_stream<'a>(
    input: &'a format::context::Input,
    selection: &VideoStream,
) -> Result<ffmpeg::Stream<'a>> {
    match *selection {
        VideoStream::Index(index) => input.stream(index),
        VideoStream::Ordinal(index) => input
            .streams()
            .filter(|stream| stream.parameters().medium() == media::Type::Video)
            .nth(index),
        VideoStream::FirstNonCover => input.streams().find(|stream| {
            stream.parameters().medium() == media::Type::Video
                && !stream
                    .disposition()
                    .contains(format::stream::Disposition::ATTACHED_PIC)
        }),
    }
    .filter(|stream| stream.parameters().medium() == media::Type::Video)
    .ok_or_else(|| "No selected video stream".to_owned())
}

pub(super) fn stream_matrix(stream: &ffmpeg::Stream<'_>) -> Result<Option<[i32; 9]>> {
    stream
        .side_data()
        .find(|side| side.kind() == ffmpeg::packet::side_data::Type::DisplayMatrix)
        .map(|side| display_matrix(side.data()))
        .transpose()
}

fn display_matrix(bytes: &[u8]) -> Result<[i32; 9]> {
    let bytes = bytes.get(..36).ok_or("Invalid video display matrix")?;
    let mut matrix = [0; 9];
    for (value, bytes) in matrix.iter_mut().zip(bytes.as_chunks::<4>().0) {
        *value = i32::from_ne_bytes(*bytes);
    }
    Ok(matrix)
}

pub(super) fn clockwise_rotation(matrix: &[i32; 9]) -> Result<i32> {
    // SAFETY: the owned, aligned array contains the nine native matrix entries.
    let angle = unsafe { ffmpeg::ffi::av_display_rotation_get(matrix.as_ptr()) };
    if !angle.is_finite() {
        return Err("Singular video display matrix".into());
    }
    // libav's reported angle is counterclockwise.
    Ok((-(angle.round() as i32)).rem_euclid(360))
}

fn orientation(matrix: Option<&[i32; 9]>) -> Result<String> {
    let Some(matrix) = matrix else {
        return Ok(String::new());
    };
    // Reflection signs distinguish the two possible transpositions.
    let clockwise = clockwise_rotation(matrix)?;
    let filters = match clockwise {
        90 if matrix[3] > 0 => "transpose=cclock_flip,".into(),
        90 => "transpose=clock,".into(),
        180 => {
            let mut filters = String::new();
            if matrix[0] < 0 {
                filters.push_str("hflip,");
            }
            if matrix[4] < 0 {
                filters.push_str("vflip,");
            }
            filters
        }
        270 if matrix[3] < 0 => "transpose=clock_flip,".into(),
        270 => "transpose=cclock,".into(),
        0 if matrix[4] < 0 => "vflip,".into(),
        0 => String::new(),
        _ => format!("rotate={clockwise}*PI/180,"),
    };
    Ok(filters)
}

fn scale_spec(matrix: Option<&[i32; 9]>, job: &VideoFrame, pixel: &str) -> Result<String> {
    Ok(format!(
        "{}scale={}:{}:force_original_aspect_ratio=decrease,format=pix_fmts={pixel}",
        orientation(matrix)?,
        job.width,
        job.height
    ))
}

struct FrameFilter {
    _graph: filter::Graph,
    source: filter::Context,
    sink: filter::Context,
}
impl FrameFilter {
    fn new(decoded: &frame::Video, source_info: &VideoSource, spec: &str) -> Result<Self> {
        let aspect = decoded.aspect_ratio();
        let aspect = if aspect.numerator() > 0 && aspect.denominator() > 0 {
            aspect
        } else {
            ffmpeg::Rational(1, 1)
        };
        // Rust's Pixel discriminants differ from AVPixelFormat. A direct cast
        // can negotiate a packed input and add a conversion before transpose.
        let pixel_format = ffmpeg::ffi::AVPixelFormat::from(decoded.format());
        let args = format!(
            "video_size={}x{}:pix_fmt={}:time_base={}:pixel_aspect={}:frame_rate={}",
            decoded.width(),
            decoded.height(),
            pixel_format as i32,
            source_info.time_base,
            aspect,
            source_info.rate
        );
        Self::from_buffer(&args, spec)
    }

    fn from_buffer(args: &str, spec: &str) -> Result<Self> {
        let mut graph = filter::Graph::new();
        // SAFETY: this new graph is exclusively owned and not yet configured.
        unsafe {
            (*graph.as_mut_ptr()).nb_threads = 1;
        }
        let source = graph
            .add(
                &filter::find("buffer").ok_or("Video buffer unavailable")?,
                "in",
                args,
            )
            .map_err(message)?;
        let sink = graph
            .add(
                &filter::find("buffersink").ok_or("Video sink unavailable")?,
                "out",
                "",
            )
            .map_err(message)?;
        graph
            .output("in", 0)
            .map_err(message)?
            .input("out", 0)
            .map_err(message)?
            .parse(spec)
            .map_err(message)?;
        graph.validate().map_err(message)?;
        Ok(Self {
            _graph: graph,
            source,
            sink,
        })
    }
}

fn image_encoder(
    image: &frame::Video,
    id: codec::Id,
    quality: Option<i32>,
) -> Result<codec::encoder::video::Encoder> {
    let codec = ffmpeg::encoder::find(id).ok_or("Image encoder unavailable")?;
    let mut encoder = codec::Context::new_with_codec(codec)
        .encoder()
        .video()
        .map_err(message)?;
    encoder.set_width(image.width());
    encoder.set_height(image.height());
    encoder.set_format(image.format());
    encoder.set_time_base((1, 1000));
    // Small previews cross a local pipe. Preserve the pixels without spending
    // a large part of the first-frame budget searching for smaller PNG blocks.
    if id == codec::Id::PNG && image.width().max(image.height()) <= clip_media_protocol::POSTER_EDGE
    {
        encoder.set_compression(Some(1));
    }
    if let Some(quality) = quality {
        encoder.set_flags(codec::Flags::QSCALE);
        encoder.set_global_quality(quality);
    }
    encoder.open_as(codec).map_err(message)
}

fn encode_image(image: &mut frame::Video, id: codec::Id, quality: Option<i32>) -> Result<Vec<u8>> {
    let mut encoder = image_encoder(image, id, quality)?;
    if let Some(quality) = quality {
        // SAFETY: this exclusively borrowed frame owns its encoder metadata.
        unsafe {
            (*image.as_mut_ptr()).quality = quality;
        }
    }
    encoder.send_frame(image).map_err(message)?;
    encoder.send_eof().map_err(message)?;
    let mut bytes = Vec::new();
    loop {
        let mut packet = ffmpeg::Packet::empty();
        match encoder.receive_packet(&mut packet) {
            Ok(()) => {}
            Err(ffmpeg::Error::Eof) => break,
            Err(error) => return Err(message(error)),
        }
        let data = packet.data().ok_or("Empty encoded image")?;
        if bytes.len().saturating_add(data.len()) > MAX_IMAGE_BYTES {
            return Err("Image frame exceeds the output budget".into());
        }
        bytes.extend_from_slice(data);
    }
    if bytes.is_empty() {
        return Err("Image encoder produced no image".into());
    }
    Ok(bytes)
}

fn message(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transpose_preserves_the_decoded_chroma_format() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/video/with-cover.mp4");
        let mut source = VideoSource::open(
            File::open(path).unwrap(),
            &VideoFrame::new("mov", 160, 160),
            ffmpeg::Discard::Default,
            2,
            std::time::Duration::from_secs(30),
        )
        .unwrap();
        let decoded = source.next_frame().unwrap().unwrap().image;
        let format = decoded.format();
        let mut filter = FrameFilter::new(&decoded, &source, "transpose=clock").unwrap();
        filter.source.source().add(&decoded).unwrap();
        let mut rotated = frame::Video::empty();
        filter.sink.sink().frame(&mut rotated).unwrap();
        assert_eq!((rotated.width(), rotated.height()), (90, 160));
        assert_eq!(rotated.format(), format);
    }

    #[test]
    fn bounded_decoder_threads_remain_active_and_drain_delayed_frames() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/video/with-cover.mp4");
        for threads in [1, 2, 4, 8] {
            let mut source = VideoSource::open(
                File::open(&path).unwrap(),
                &VideoFrame::new("mov", 160, 160),
                ffmpeg::Discard::Default,
                threads,
                std::time::Duration::from_secs(30),
            )
            .unwrap();
            assert_eq!(source.decoder.threading().count, usize::from(threads));
            if threads > 1 {
                assert_ne!(
                    source.decoder.threading().kind,
                    codec::threading::Type::None
                );
            }
            let mut frames = 0;
            while source.next_frame().unwrap().is_some() {
                frames += 1;
            }
            assert_eq!(frames, 2);
        }
    }
}
