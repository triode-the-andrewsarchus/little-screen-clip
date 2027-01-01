//! Optional JSON properties shared by header-only and poster probes.
use super::ffmpeg;
use ffmpeg::{
    color,
    ffi::{AVCodecParameters, AVFieldOrder, AVPixelFormat},
    packet::side_data::Type,
};
use serde_json::{Value, json};

pub(super) fn describe(stream: &ffmpeg::Stream<'_>, raw: &AVCodecParameters, out: &mut Value) {
    let sar = raw.sample_aspect_ratio;
    if sar.num > 0 && sar.den > 0 {
        out["sample_aspect_ratio"] = format!("{}/{}", sar.num, sar.den).into()
    }
    if stream.frames() > 0 {
        out["nb_frames"] = stream.frames().into()
    }
    if let Some((depth, chroma)) = samples(raw.format) {
        out["bits_per_raw_sample"] = depth.into();
        out["chroma"] = chroma.into();
    } else if raw.bits_per_raw_sample > 0 {
        out["bits_per_raw_sample"] = raw.bits_per_raw_sample.into()
    }
    out["color_transfer"] = json!(color::TransferCharacteristic::from(raw.color_trc).name());
    out["color_primaries"] = json!(color::Primaries::from(raw.color_primaries).name());
    out["color_space"] = json!(color::Space::from(raw.color_space).name());
    out["field_order"] = match raw.field_order {
        AVFieldOrder::AV_FIELD_UNKNOWN => Value::Null,
        AVFieldOrder::AV_FIELD_PROGRESSIVE => "Progressive".into(),
        AVFieldOrder::AV_FIELD_TT | AVFieldOrder::AV_FIELD_BT => "Interlaced · top first".into(),
        _ => "Interlaced · bottom first".into(),
    };
    for side in stream.side_data().take(128) {
        if let Some((key, label)) = mapping(side.kind(), side.data()) {
            out[key] = label.into()
        }
    }
}

// AVCodecParameters.format is an integer, possibly unknown to these bindings.
// Match known pixel formats without reinterpreting arbitrary IDs as Rust enums.
fn samples(id: i32) -> Option<(u8, &'static str)> {
    use AVPixelFormat::*;
    [
        (
            8,
            "4:2:0",
            &[
                AV_PIX_FMT_YUV420P,
                AV_PIX_FMT_YUVJ420P,
                AV_PIX_FMT_YUVA420P,
                AV_PIX_FMT_NV12,
                AV_PIX_FMT_NV21,
            ][..],
        ),
        (
            8,
            "4:2:2",
            &[
                AV_PIX_FMT_YUV422P,
                AV_PIX_FMT_YUVJ422P,
                AV_PIX_FMT_YUVA422P,
                AV_PIX_FMT_YUYV422,
                AV_PIX_FMT_UYVY422,
            ],
        ),
        (
            8,
            "4:4:4",
            &[AV_PIX_FMT_YUV444P, AV_PIX_FMT_YUVJ444P, AV_PIX_FMT_YUVA444P],
        ),
        (8, "4:4:0", &[AV_PIX_FMT_YUV440P, AV_PIX_FMT_YUVJ440P]),
        (8, "4:1:1", &[AV_PIX_FMT_YUV411P, AV_PIX_FMT_YUVJ411P]),
        (
            8,
            "RGB",
            &[
                AV_PIX_FMT_RGB24,
                AV_PIX_FMT_BGR24,
                AV_PIX_FMT_RGBA,
                AV_PIX_FMT_BGRA,
                AV_PIX_FMT_GBRP,
            ],
        ),
        (8, "Gray", &[AV_PIX_FMT_GRAY8]),
        (
            10,
            "4:2:0",
            &[
                AV_PIX_FMT_YUV420P10LE,
                AV_PIX_FMT_YUV420P10BE,
                AV_PIX_FMT_P010LE,
                AV_PIX_FMT_P010BE,
            ],
        ),
        (
            10,
            "4:2:2",
            &[AV_PIX_FMT_YUV422P10LE, AV_PIX_FMT_YUV422P10BE],
        ),
        (
            10,
            "4:4:4",
            &[
                AV_PIX_FMT_YUV444P10LE,
                AV_PIX_FMT_YUV444P10BE,
                AV_PIX_FMT_YUVA444P10LE,
                AV_PIX_FMT_YUVA444P10BE,
            ],
        ),
        (10, "RGB", &[AV_PIX_FMT_GBRP10LE, AV_PIX_FMT_GBRP10BE]),
        (
            12,
            "4:2:0",
            &[AV_PIX_FMT_YUV420P12LE, AV_PIX_FMT_YUV420P12BE],
        ),
        (
            12,
            "4:2:2",
            &[AV_PIX_FMT_YUV422P12LE, AV_PIX_FMT_YUV422P12BE],
        ),
        (
            12,
            "4:4:4",
            &[
                AV_PIX_FMT_YUV444P12LE,
                AV_PIX_FMT_YUV444P12BE,
                AV_PIX_FMT_YUVA444P12LE,
                AV_PIX_FMT_YUVA444P12BE,
            ],
        ),
        (12, "RGB", &[AV_PIX_FMT_GBRP12LE, AV_PIX_FMT_GBRP12BE]),
        (
            16,
            "4:2:0",
            &[AV_PIX_FMT_YUV420P16LE, AV_PIX_FMT_YUV420P16BE],
        ),
        (
            16,
            "4:2:2",
            &[AV_PIX_FMT_YUV422P16LE, AV_PIX_FMT_YUV422P16BE],
        ),
        (
            16,
            "4:4:4",
            &[AV_PIX_FMT_YUV444P16LE, AV_PIX_FMT_YUV444P16BE],
        ),
    ]
    .into_iter()
    .find_map(|(depth, chroma, formats)| {
        formats
            .iter()
            .any(|&v| v as i32 == id)
            .then_some((depth, chroma))
    })
}

// AVStereo3D and AVSphericalMapping start with a native C enum. Use only
// that field, and never reinterpret the unaligned packet side data as a struct.
fn mapping(kind: Type, data: &[u8]) -> Option<(&'static str, &'static str)> {
    let code = u32::from_ne_bytes(*data.first_chunk()?) as usize;
    let (key, labels) = match kind {
        Type::Stereo3d => (
            "stereo_mode",
            &[
                "Mono",
                "Side by side",
                "Top and bottom",
                "Alternating frames",
                "Checkerboard",
                "Quincunx",
                "Interleaved rows",
                "Interleaved columns",
            ][..],
        ),
        Type::DataSpherical => (
            "projection",
            &[
                "Equirectangular",
                "Cube map",
                "Equirectangular tile",
                "Half equirectangular",
                "Rectilinear",
                "Fisheye",
                "Parametric immersive",
            ][..],
        ),
        _ => return None,
    };
    Some((key, labels.get(code)?))
}

#[test]
fn unknown_sample_and_projection_ids_stay_unknown() {
    assert_eq!(
        samples(AVPixelFormat::AV_PIX_FMT_YUV422P10LE as i32),
        Some((10, "4:2:2"))
    );
    assert_eq!(samples(-1), None);
    assert_eq!(
        mapping(Type::DataSpherical, &1u32.to_ne_bytes()),
        Some(("projection", "Cube map"))
    );
    assert_eq!(mapping(Type::Stereo3d, &[0; 3]), None);
    assert_eq!(mapping(Type::Stereo3d, &u32::MAX.to_ne_bytes()), None);
}
