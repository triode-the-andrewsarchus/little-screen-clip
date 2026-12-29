//! Read further pages from the same pinned file. Never resolve the filename again.
use super::*;
use std::sync::Arc;
#[path = "heif.rs"]
mod heif;
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Location {
    pub page: usize,
    pub column: usize,
    pub section: usize,
}
#[derive(Clone)]
pub struct Navigation {
    source: FileSource,
    file: Arc<File>,
    ext: String,
    pub at: Location,
    pub sections: Vec<String>,
    pub more: bool,
    pub columns: usize,
}
impl Navigation {
    pub(super) fn new(
        file: &File,
        ext: &str,
        at: Location,
        sections: Vec<String>,
        more: bool,
        columns: usize,
    ) -> Result<Self, String> {
        Ok(Self {
            source: FileSource::capture_file(file)?,
            file: Arc::new(file.try_clone().map_err(|e| e.to_string())?),
            ext: ext.into(),
            at,
            sections,
            more,
            columns,
        })
    }
    pub fn is_resin(&self) -> bool {
        matches!(self.ext.as_str(), "ctb" | "photon" | "pws" | "pwma")
    }
    pub fn request(&self, at: Location, cancel: &AtomicBool) -> Result<Report, String> {
        if at.page > 100_000_000
            || at.column >= self.columns.div_ceil(32).max(1)
            || at.section >= self.sections.len().max(1)
        {
            return Err("Page outside this document".into());
        }
        self.source.check_file(&self.file)?;
        let page = match self.ext.as_str() {
            "djv" | "djvu" | "xps" | "oxps" | "lottie" | "heics" | "heifs" => {
                render(&self.file, &self.ext, at, true, cancel)?
            }
            _ if self.is_resin() => resin::page(&self.file, &self.ext, at.page, cancel)?,
            _ => tables::page(&self.file, &self.ext, at, cancel)?,
        };
        self.source.check_file(&self.file)?;
        Ok(page)
    }
}

pub struct Frames {
    pub id: u64,
    pub width: usize,
    pub height: usize,
    pub fps: f32,
    /// Cumulative presentation times in seconds, including the end of the
    /// final frame. Empty for sources with only a fixed frame rate.
    pub timestamps: Vec<f64>,
    pub count: usize,
    pub pixels: Vec<u8>,
    pub pages: usize,
    pub first: usize,
    pub total: usize,
}
impl Frames {
    pub fn pixels(&self, index: usize) -> &[u8] {
        let stride = self.width * self.height * 4;
        let start = index.min(self.count - 1) * stride;
        &self.pixels[start..start + stride]
    }
}
#[derive(serde::Deserialize)]
struct Header {
    width: usize,
    height: usize,
    count: usize,
    fps: f32,
    pages: usize,
    first: usize,
    total: usize,
    sections: Vec<String>,
    #[serde(default)]
    timestamps: Vec<f64>,
    sequence: Option<heif::Sequence>,
}
impl Header {
    /// Check the response against both the requested decoder and its RGBA payload.
    fn decode(out: &mut Vec<u8>, is_sequence: bool) -> Result<Self, String> {
        let cut = out
            .iter()
            .take(256 << 10)
            .position(|b| *b == b'\n')
            .ok_or("Missing rendered page header")?;
        let header: Self = serde_json::from_slice(&out[..cut]).map_err(|e| e.to_string())?;
        if !(1..=2048).contains(&header.width)
            || !(1..=2048).contains(&header.height)
            || !(1..=256).contains(&header.count)
            || header.width * header.height * 4 * header.count != out.len() - cut - 1
            || header.first.saturating_add(header.count) > header.total
            || !header.fps.is_finite()
            || header.sequence.is_some() != is_sequence
            || (!is_sequence && !header.timestamps.is_empty())
        {
            return Err("Invalid frame dimensions".into());
        }
        out.drain(..=cut);
        Ok(header)
    }
}

pub(super) fn read(file: &File, ext: &str, token: &AtomicBool) -> Result<Inspection, String> {
    let report = render(file, ext, Location::default(), false, token)?;
    let Visual::Frames(ref frames) = report.visual else {
        unreachable!()
    };
    let image = Some(ImageThumbnail {
        width: frames.width as u32,
        height: frames.height as u32,
        premultiplied_rgba: frames.pixels(0).to_vec(),
    });
    Ok(Inspection { report, image })
}

fn render(
    file: &File,
    ext: &str,
    at: Location,
    large: bool,
    token: &AtomicBool,
) -> Result<Report, String> {
    let is_sequence = matches!(ext, "heics" | "heifs");
    let script = if is_sequence {
        include_str!("heif/sequence.py")
    } else {
        include_str!("pages.py")
    };
    let mut out = sandbox::run(
        file,
        script,
        &[
            ext.to_owned(),
            at.page.to_string(),
            at.section.to_string(),
            if large { "large" } else { "small" }.to_owned(),
        ],
        true,
        token,
    )?;
    let header = Header::decode(&mut out, is_sequence)?;
    let Header {
        width,
        height,
        count,
        fps,
        pages,
        first,
        total,
        ..
    } = header;
    let mut report = if let Some(sequence) = &header.sequence {
        sequence.report(&header, ext, at, &mut out)?
    } else if ext == "lottie" {
        let mut report = Report::new("dotLottie");
        report.summary = format!(
            "{total} frames  ·  {fps:.2} fps  ·  {:.2} s",
            total as f32 / fps
        );
        report
    } else {
        let mut report = Report::new(format!("{} document", ext.to_uppercase()));
        report.summary = format!("Page {} of {pages}", at.page + 1);
        report
    };
    report.navigation = Some(Navigation::new(
        file,
        ext,
        at,
        header.sections,
        at.page + 1 < pages,
        0,
    )?);
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    report.visual = Visual::Frames(Frames {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        width,
        height,
        count,
        fps,
        timestamps: header.timestamps,
        pages,
        first,
        total,
        pixels: out,
    });
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(name: &str) -> File {
        File::open(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(name),
        )
        .unwrap()
    }
    fn frames(doc: &Report) -> &Frames {
        let Visual::Frames(f) = &doc.visual else {
            panic!()
        };
        f
    }
    #[test]
    #[ignore = "requires bubblewrap, Pillow, libgxps and DjVuLibre"]
    fn documents_reopen_the_requested_page() {
        let cancel = AtomicBool::new(false);
        for (ext, name, n) in [
            ("xps", "harbor.xps", 2),
            ("oxps", "harbor.xps", 2),
            ("djvu", "shore.djvu", 1),
        ] {
            let doc = read(&sample(name), ext, &cancel).unwrap().report;
            let first = frames(&doc);
            assert_eq!(first.pages, n);
            let page = doc
                .navigation
                .unwrap()
                .request(
                    Location {
                        page: n - 1,
                        ..Default::default()
                    },
                    &cancel,
                )
                .unwrap();
            let last = frames(&page);
            assert!(last.pixels.iter().any(|p| *p != 0));
            assert_eq!(page.navigation.unwrap().at.page, n - 1);
        }
    }
    #[test]
    #[ignore = "requires bubblewrap and libtlottie"]
    fn switch_animation_and_scrub_past_the_first_window() {
        let cancel = AtomicBool::new(false);
        let doc = read(&sample("beacon.lottie"), "lottie", &cancel)
            .unwrap()
            .report;
        let first = frames(&doc);
        assert_ne!(first.pixels(0), first.pixels(10));
        let page = doc
            .navigation
            .unwrap()
            .request(
                Location {
                    page: 68,
                    section: 1,
                    column: 0,
                },
                &cancel,
            )
            .unwrap();
        assert_eq!((frames(&page).first, frames(&page).count), (68, 4));
    }
    #[test]
    #[ignore = "requires bubblewrap and PyArrow"]
    fn wide_table_crosses_row_groups_and_column_windows() {
        let cancel = AtomicBool::new(false);
        let doc = tables::read(&sample("wide.parquet"), "parquet", &cancel).unwrap();
        let nav = doc.navigation.unwrap();
        assert!(nav.more);
        for (page, start, n) in [(1, 128, 128), (2, 256, 14)] {
            let doc = nav
                .request(
                    Location {
                        page,
                        column: 1,
                        section: 0,
                    },
                    &cancel,
                )
                .unwrap();
            let Visual::Table(rows) = doc.visual else {
                panic!()
            };
            assert_eq!(rows.len(), n);
            assert_eq!(rows[0].len(), 3);
            assert_eq!(rows[0][0], Some((32000 + start).to_string()));
            assert_eq!(doc.navigation.unwrap().more, page == 1);
        }
    }
}
