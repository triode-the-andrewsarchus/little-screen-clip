//! Validate native sequence output before exposing frames to the animation reader.
use super::{Header, Location, Report};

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
    #[ignore = "requires bubblewrap, Python, ffprobe and FFmpeg with HEVC and AV1"]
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
