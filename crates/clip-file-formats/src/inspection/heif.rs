//! Inspect the movie index in Rust. Only the pinned input and numeric stream
//! selections reach the isolated FFprobe and FFmpeg processes.
#[path = "heif/probe.rs"]
mod probe;
#[path = "heif/tracks.rs"]
mod tracks;

use super::{AtomicBool, File, Header, Location, Report, sandbox};
use probe::{Probe, Stream};
use std::time::{Duration, Instant};
use tracks::Tracks;

const MOV: &[&str] = &[
    "-v",
    "error",
    "-threads",
    "1",
    "-f",
    "mov",
    "-protocol_whitelist",
    "file",
    "-enable_drefs",
    "0",
    "-ignore_editlist",
    "1",
];

pub fn sequence_dimensions(file: &File, token: &AtomicBool) -> Result<(u32, u32), String> {
    Tracks::read(file, token)?
        .dimensions
        .ok_or_else(|| "Missing HEIF picture dimensions".into())
}

/// The first timed picture stream, excluding poster items and auxiliary tracks.
pub struct SequenceInfo {
    pub dimensions: (u32, u32),
    pub timing: Option<(u64, f64)>,
    pub alpha: bool,
}
pub fn sequence_info(file: &File, token: &AtomicBool) -> Result<SequenceInfo, String> {
    let tracks = Tracks::read(file, token)?;
    Ok(SequenceInfo {
        dimensions: tracks.dimensions.ok_or("Missing HEIF picture dimensions")?,
        timing: tracks.timing,
        alpha: tracks.alpha.contains_key(&tracks.pictures[0]),
    })
}

fn frame_filter(
    stream: &Stream,
    alpha: Option<u32>,
    probe: &Probe,
    header: &Header,
) -> Result<String, String> {
    let scale = format!("scale={}:{}:flags=bicubic", header.width, header.height);
    let mut filter = format!("[0:{}]{scale},format=rgba", stream.index);
    if let Some(id) = alpha {
        let mask = probe.stream(id)?;
        mask.dimensions()?;
        if probe.timeline(mask)? != header.timestamps {
            return Err("HEIF alpha timing does not match the picture track".into());
        }
        filter.push_str(&format!(
            "[rgb];[0:{}]{scale},format=gray[a];[rgb][a]alphamerge",
            mask.index
        ));
    }
    filter.push_str("[out]");
    Ok(filter)
}

fn prepare(
    tracks: &Tracks,
    probe: &Probe,
    at: Location,
    large: bool,
) -> Result<(Header, String), String> {
    let first = at.page;
    let id = *tracks
        .pictures
        .get(at.section)
        .ok_or("Missing HEIF picture track")?;
    let stream = probe.stream(id)?;
    let timestamps = probe.timeline(stream)?;
    let total = timestamps.len() - 1;
    if first >= total {
        return Err("Frame outside this HEIF sequence".into());
    }
    let alpha = tracks.alpha.get(&id).copied();
    let (w, h) = stream.dimensions()?;
    let scale = ((if large { 960. } else { 192. }) / w.max(h) as f64).min(1.);
    let scaled = |x: usize| (x as f64 * scale).round_ties_even().max(1.) as usize;
    let (width, height) = (scaled(w), scaled(h));
    let count = (total - first)
        .min(if large { 96 } else { 24 })
        .min((30 << 20) / (width * height * 4));
    let sections = tracks
        .pictures
        .iter()
        .map(|id| {
            let codec = probe.stream(*id)?.codec_name.to_ascii_uppercase();
            Ok(format!("Track {id} · {codec}"))
        })
        .collect::<Result<_, String>>()?;
    let header = Header {
        width,
        height,
        count,
        first,
        total,
        pages: total,
        fps: (total as f64 / timestamps[total]) as f32,
        sections,
        timestamps,
        omitted_images: false,
        sequence: Some(Sequence {
            width: w,
            height: h,
            codec: stream.codec_name.to_ascii_uppercase(),
            pixel_format: stream.pix_fmt.clone(),
            alpha: alpha.is_some(),
        }),
    };
    let filter = frame_filter(stream, alpha, probe, &header)?;
    Ok((header, filter))
}

pub(super) fn render(
    file: &File,
    at: Location,
    large: bool,
    token: &AtomicBool,
) -> Result<(Header, Vec<u8>), String> {
    let start = Instant::now();
    let tracks = Tracks::read(file, token)?;
    let probe = Probe::read(file, token)?;
    let (header, filter) = prepare(&tracks, &probe, at, large)?;
    let bytes = header.width * header.height * 4 * header.count;
    let remaining = Duration::from_secs(12)
        .checked_sub(start.elapsed())
        .ok_or("HEIF inspection timed out")?;
    // Seek by presentation time. Leave variable timing and loop playback to
    // the reader rather than synthesizing constant-rate output frames.
    let request = sandbox::input(file)?
        .timeout(remaining)
        .max_output_bytes(bytes)
        .args(["/usr/bin/ffmpeg", "-nostdin", "-xerror"])
        .args(MOV)
        .args([
            "-ss",
            &format!("{:.6}", header.timestamps[at.page]),
            "-i",
            "/input",
            "-filter_complex_threads",
            "1",
            "-filter_complex",
            &filter,
            "-map",
            "[out]",
            "-frames:v",
            &header.count.to_string(),
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            "rgba",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "-",
        ]);
    let pixels = sandbox::output(request, token)?;
    if pixels.len() != bytes {
        return Err("Incomplete HEIF frame window".into());
    }
    Ok((header, pixels))
}

#[derive(serde::Deserialize)]
pub(super) struct Sequence {
    width: usize,
    height: usize,
    codec: String,
    pixel_format: String,
    alpha: bool,
}

impl Sequence {
    fn validate(&self, header: &Header, at: Location) -> Result<(), String> {
        let times = &header.timestamps;
        if !(1..=8192).contains(&header.total)
            || header.pages != header.total
            || header.first != at.page
            || at.section >= header.sections.len()
            || header.sections.len() > 64
            || !header.fps.is_finite()
            || header.fps <= 0.
            || times.len() != header.total + 1
            || times[0] != 0.
            || !times.windows(2).all(|t| t[1].is_finite() && t[1] > t[0])
            || !(1..=32_000_000).contains(&self.width.saturating_mul(self.height))
        {
            return Err("Invalid HEIF track or presentation timeline".into());
        }

        Ok(())
    }

    pub(super) fn report(
        &self,
        header: &Header,
        ext: &str,
        at: Location,
        rgba: &mut [u8],
    ) -> Result<Report, String> {
        self.validate(header, at)?;
        premultiply(rgba);
        let times = &header.timestamps;
        let seconds = times[header.total];
        let variable = times
            .windows(2)
            .any(|t| (t[1] - t[0] - times[1]).abs() > 1e-7);
        let rate = if variable {
            "avg fps · variable"
        } else {
            "fps"
        };
        let kind = if ext == "heics" { "HEIC" } else { "HEIF" };
        let mut report = Report::new(format!("{kind} sequence"));
        let alpha = if self.alpha { " + alpha" } else { "" };
        let unit = if header.total == 1 { "frame" } else { "frames" };
        report.summary = format!(
            "{}{alpha} · {} × {} · {} {unit} · {:.2} {rate} · {seconds:.3} s",
            self.codec, self.width, self.height, header.total, header.fps
        );
        report.row("Picture track", &header.sections[at.section], &self.codec);
        report.row(
            "Source pixels",
            &self.pixel_format,
            format!("{} × {}", self.width, self.height),
        );
        report.row(
            "Decoded preview",
            format!("{} × {}", header.width, header.height),
            "RGBA",
        );
        Ok(report)
    }
}

fn premultiply(rgba: &mut [u8]) {
    // FFmpeg outputs straight RGBA. The host and the thumbnail both use
    // premultiplied color, including on files with a separate alpha track.
    for [r, g, b, a] in rgba.as_chunks_mut::<4>().0 {
        if *a != 255 {
            for channel in [r, g, b] {
                *channel = ((u16::from(*channel) * u16::from(*a) + 127) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspection::{Visual, paging};
    use std::{fs::File, path::Path, sync::atomic::AtomicBool};

    #[test]
    fn select_rotated_track_and_require_synchronized_alpha() {
        let tracks = Tracks {
            pictures: vec![2, 7],
            dimensions: None,
            timing: None,
            alpha: [(7, 8)].into(),
        };
        let at = Location {
            section: 1,
            ..Location::default()
        };
        // Stream 3 is a standalone poster sharing track 7's ID. The video
        // packets below are in decoding order, with nonzero initial PTS.
        let mut data = serde_json::json!({
            "streams": [
                {"id":"2","index":0,"duration_ts":2,"codec_name":"av1"},
                {"id":"0x7","index":1,"duration_ts":4,"codec_name":"hevc","nb_frames":"2",
                    "time_base":"1/4","width":320,"height":160,"side_data_list":[{"rotation":-90}]},
                {"id":"0x8","index":2,"duration_ts":4,"nb_frames":"2",
                    "time_base":"1/4","width":160,"height":320},
                {"id":"0x7","index":3,"codec_name":"mjpeg","nb_frames":"1"}
            ],
            "packets": [
                {"stream_index":1,"pts":11,"duration":3},
                {"stream_index":1,"pts":10,"duration":1},
                {"stream_index":2,"pts":-1},
                {"stream_index":2,"pts":0}
            ]
        });
        let inspect = |value| prepare(&tracks, &serde_json::from_value(value).unwrap(), at, false);
        let (header, filter) = inspect(data.clone()).unwrap();
        assert_eq!(header.sections, ["Track 2 · AV1", "Track 7 · HEVC"]);
        assert_eq!((header.width, header.height), (96, 192));
        assert_eq!(header.timestamps, [0., 0.25, 1.]);
        assert!(
            filter.starts_with("[0:1]")
                && filter.contains("[0:2]")
                && filter.contains("alphamerge")
        );
        data["packets"][3]["pts"] = 1.into();
        assert!(inspect(data.clone()).is_err());
        data["packets"][3]["pts"] = (-1).into();
        assert!(inspect(data).is_err());
    }

    #[test]
    fn frame_times_must_cover_the_whole_track_and_be_strictly_increasing() {
        let sequence = Sequence {
            width: 1,
            height: 1,
            codec: "HEVC".into(),
            pixel_format: "yuv420p".into(),
            alpha: true,
        };
        let mut header = Header {
            width: 1,
            height: 1,
            count: 1,
            fps: 2.,
            pages: 2,
            first: 0,
            total: 2,
            sections: vec!["Track 1".into()],
            timestamps: vec![0., 0.25, 1.],
            omitted_images: false,
            sequence: None,
        };
        let mut rgba = [200, 100, 50, 128];
        let report = sequence
            .report(&header, "heics", Location::default(), &mut rgba)
            .unwrap();
        assert!(report.summary.contains("variable"));
        assert_eq!(rgba, [100, 50, 25, 128]);
        for bad in [
            vec![],
            vec![0., 1.],
            vec![0., 0., 1.],
            vec![0., 1., 0.5],
            vec![0., 1., f64::INFINITY],
        ] {
            header.timestamps = bad;
            assert!(
                sequence
                    .report(&header, "heics", Location::default(), &mut rgba)
                    .is_err()
            );
        }
    }

    #[test]
    #[ignore = "requires bubblewrap, ffprobe and FFmpeg with HEVC and AV1"]
    fn harbor_tracks_exclude_the_poster_and_seek_by_presentation_time() {
        let cancel = AtomicBool::new(false);
        for (ext, codec, t12) in [("heics", "HEVC", 1.), ("heifs", "AV1", 0.5)] {
            let path =
                Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/harbor.{ext}"));
            let file = File::open(path).unwrap();
            let inspection = paging::read(&file, ext, &cancel).unwrap();
            let Visual::Frames(strip) = &inspection.report.visual else {
                panic!()
            };
            assert_eq!((strip.first, strip.count, strip.total), (0, 24, 36));
            assert_eq!(strip.timestamps[12], t12);
            assert_eq!(strip.timestamps[36], 3.);
            assert_ne!(strip.pixels(0), strip.pixels(12));
            assert_eq!(
                strip.pixels(0),
                inspection.image.unwrap().premultiplied_rgba
            );
            let nav = inspection.report.navigation.unwrap();
            assert_eq!(nav.sections.len(), 1);
            assert!(nav.sections[0].contains(codec));
            let request = |page| {
                nav.request(
                    Location {
                        page,
                        ..Default::default()
                    },
                    &cancel,
                )
            };
            let Visual::Frames(full) = request(0).unwrap().visual else {
                panic!()
            };
            let Visual::Frames(tail) = request(31).unwrap().visual else {
                panic!()
            };
            assert_eq!(
                (tail.width, tail.height, tail.first, tail.count),
                (256, 144, 31, 5)
            );
            assert_eq!(tail.pixels(0), full.pixels(31));
            assert_eq!(tail.pixels(4), full.pixels(35));
            assert!(request(36).is_err());
        }
    }
}
