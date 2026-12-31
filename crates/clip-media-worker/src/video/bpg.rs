//! A BPG plane is already one complete HEVC access unit. Decode it directly
//! from the pipe without a demuxer, a filename, or arbitrary filter options.
use super::{FrameFilter, Result, codec, ffmpeg, format, frame, message};
use std::io::{Read, Write};

pub(crate) fn render(
    args: &[String],
    input: &mut impl Read,
    output: &mut impl Write,
) -> Result<()> {
    let [width, height, pixel, len] = args else {
        return Err("Expected BPG dimensions, pixel format and packet size".into());
    };
    let width = width.parse().map_err(message)?;
    let height = height.parse().map_err(message)?;
    let size = clip_media_protocol::bpg_plane_size(width, height).ok_or("Invalid BPG size")?;
    let (format, channels) = match pixel.as_str() {
        "rgba" => (format::Pixel::RGBA, 4),
        "gray" => (format::Pixel::GRAY8, 1),
        _ => return Err("Invalid BPG pixel format".into()),
    };
    let mut image = decode(input, len.parse().map_err(message)?)?;
    // BPG rounds coded dimensions up to the next block of 8 to 64 pixels.
    // The visible image always begins at (0,0), so narrowing the view leaves
    // pointers and strides intact, including for odd chroma dimensions.
    if !(width..width + 64).contains(&image.width())
        || !(height..height + 64).contains(&image.height())
    {
        return Err("Unexpected HEVC plane dimensions".into());
    }
    image.set_width(width);
    image.set_height(height);
    let plane = convert(image, size, pixel)?;
    let row = size.0 as usize * channels;
    if plane.format() != format || (plane.width(), plane.height()) != size || plane.stride(0) < row
    {
        return Err("Unexpected converted plane".into());
    }
    let mut out = std::io::BufWriter::new(output);
    for line in plane.data(0).chunks_exact(plane.stride(0)) {
        out.write_all(&line[..row]).map_err(message)?;
    }
    out.flush().map_err(message)
}

fn decode(input: &mut impl Read, len: usize) -> Result<frame::Video> {
    // The 64 MiB source gains only regenerated parameter sets and start codes.
    if !(1..=(64 << 20) + 4096).contains(&len) {
        return Err("Invalid HEVC packet size".into());
    }
    let mut packet = ffmpeg::Packet::new(len);
    input
        .read_exact(packet.data_mut().ok_or("HEVC allocation failed")?)
        .map_err(message)?;
    if input.read(&mut [0]).map_err(message)? != 0 {
        return Err("Unexpected trailing HEVC data".into());
    }
    let codec = codec::decoder::find(codec::Id::HEVC).ok_or("HEVC decoder unavailable")?;
    let mut options = ffmpeg::Dictionary::new();
    options.set("threads", "1");
    options.set("max_pixels", "36000000"); // includes coding block padding
    options.set("err_detect", "explode");
    let mut decoder = codec::Context::new_with_codec(codec)
        .decoder()
        .open_as_with(codec, options)
        .and_then(|d| d.video())
        .map_err(message)?;
    decoder.send_packet(&packet).map_err(message)?;
    decoder.send_eof().map_err(message)?;
    let mut frame = frame::Video::empty();
    decoder.receive_frame(&mut frame).map_err(message)?;
    if frame.is_corrupt() || frame.has_decode_errors() {
        return Err("Damaged HEVC picture".into());
    }
    Ok(frame)
}

fn convert(image: frame::Video, size: (u32, u32), pixel: &str) -> Result<frame::Video> {
    let args = format!(
        "video_size={}x{}:pix_fmt={}:time_base=1/1:pixel_aspect=1/1:colorspace={}:range={}:chroma_location={}",
        image.width(),
        image.height(),
        ffmpeg::ffi::AVPixelFormat::from(image.format()) as i32,
        ffmpeg::ffi::AVColorSpace::from(image.color_space()) as i32,
        ffmpeg::ffi::AVColorRange::from(image.color_range()) as i32,
        ffmpeg::ffi::AVChromaLocation::from(image.chroma_location()) as i32,
    );
    let mut spec = String::new();
    if size != (image.width(), image.height()) {
        spec = format!("scale={}:{}:flags=area,", size.0, size.1);
    }
    spec.push_str(&format!("format=pix_fmts={pixel}"));
    let mut graph = FrameFilter::from_buffer(&args, &spec)?;
    graph.source.source().add(&image).map_err(message)?;
    let mut plane = frame::Video::empty();
    graph.sink.sink().frame(&mut plane).map_err(message)?;
    Ok(plane)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: &[u8] = include_bytes!("../../tests/fixtures/red.hevc");

    #[test]
    fn strips_coded_padding_and_row_strides_from_both_planes() {
        let picture = |mode: &str| {
            let args = ["29".into(), "23".into(), mode.into(), RED.len().to_string()];
            let mut output = Vec::new();
            render(&args, &mut &RED[..], &mut output).unwrap();
            output
        };
        let rgba = picture("rgba");
        assert_eq!(rgba.len(), 29 * 23 * 4);
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0] >= 250 && p[1] < 4 && p[2] < 4 && p[3] == 255)
        );
        let gray = picture("gray");
        assert_eq!(gray.len(), 29 * 23);
        assert!(gray.iter().all(|y| y.abs_diff(76) <= 2));
    }

    #[test]
    fn bad_parameters_and_incomplete_packets_cannot_publish_pixels() {
        for (width, mode, len) in [
            (33, "rgba", RED.len()),
            (29, "rgb", RED.len()),
            (29, "gray", RED.len() - 1),
            (29, "gray", RED.len() + 1),
            (29, "gray", usize::MAX),
        ] {
            let args = [width.to_string(), "23".into(), mode.into(), len.to_string()];
            let mut output = Vec::new();
            assert!(render(&args, &mut &RED[..], &mut output).is_err());
            assert!(output.is_empty());
        }
    }
}
