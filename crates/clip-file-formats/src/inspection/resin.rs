//! Saved resin jobs. Page zero is the printer thumbnail and pages 1..=count
//! resolve one layer each. Reads use the retained file, including on a seek.
mod raster;
#[cfg(test)]
mod tests;

use super::{
    paging::{Frames, Location, Navigation},
    *,
};
use raster::{Encoding, Picture};
use std::os::unix::fs::FileExt;

fn read_at(file: &File, offset: u64, bytes: &mut [u8]) -> Result<(), String> {
    file.read_exact_at(bytes, offset)
        .map_err(|e| format!("Incomplete resin job at byte {offset} ({e})"))
}

// Read fixed-size, little-endian records. Field offsets are relative to the start
// of the record, and the entire record must be present before we use any field.
struct Record<const N: usize>([u8; N]);
impl<const N: usize> Record<N> {
    fn load(file: &File, offset: u64) -> Result<Self, String> {
        let mut bytes = [0; N];
        read_at(file, offset, &mut bytes)?;
        Ok(Self(bytes))
    }
    fn named(file: &File, offset: u64, name: &[u8]) -> Result<Self, String> {
        let record = Self::load(file, offset)?;
        if !record.0.starts_with(name) {
            return Err("Invalid Photon Workshop section".into());
        }
        Ok(record)
    }
    fn word(&self, offset: usize) -> u32 {
        u32::from_le_bytes(self.0[offset..offset + 4].try_into().unwrap())
    }
    fn address(&self, offset: usize) -> u64 {
        self.word(offset).into()
    }
    fn number(&self, offset: usize) -> f32 {
        f32::from_bits(self.word(offset))
    }
}

/// Declared printer resolution and exposure settings. No raster data is read.
pub struct Job {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    table: u64,
    previews: [u64; 2],
    encoding: Encoding,
    pub height_mm: f32,
    pub exposure: f32,
    pub bottom: f32,
    pub bottom_count: u32,
    pub settings: Option<Settings>,
    pub seconds: u32,
}

pub fn inventory(file: &File, ext: &str) -> Result<Job, String> {
    header(file, ext, &mut Report::default())
}

fn header(file: &File, ext: &str, report: &mut Report) -> Result<Job, String> {
    let job = match ext {
        "pws" | "pwma" => workshop(file, ext, report)?,
        "ctb" | "photon" => chitu(file, report)?,
        _ => return Err("Unknown resin job".into()),
    };
    if !(1..=1_000_000).contains(&job.layers) || !job.height_mm.is_finite() || job.height_mm <= 0. {
        return Err("Invalid resin layer count or height".into());
    }
    Ok(job)
}

/// Job-wide resin estimates with both printer speed conventions normalized.
pub struct Settings {
    pub lift_mm_min: f32,
    pub retract_mm_min: f32,
    pub volume_ml: f32,
    pub grams: f32,
}
fn settings(
    report: &mut Report,
    lift: f32,
    speed: f32,
    retract: f32,
    volume: f32,
    grams: f32,
    per_second: bool,
) -> Settings {
    let unit = if per_second { "mm/s" } else { "mm/min" };
    if lift.is_finite() && speed.is_finite() && retract.is_finite() {
        report.row(
            "Lift",
            format!("{lift} mm at {speed} {unit} · return {retract} {unit}"),
            "",
        );
    }
    if volume.is_finite() && grams.is_finite() && (volume > 0. || grams > 0.) {
        report.row("Resin", format!("{volume:.2} mL · {grams:.2} g"), "");
    }
    let scale = if per_second { 60. } else { 1. };
    Settings {
        lift_mm_min: speed * scale,
        retract_mm_min: retract * scale,
        volume_ml: volume,
        grams,
    }
}

fn chitu(file: &File, report: &mut Report) -> Result<Job, String> {
    let h = Record::<100>::load(file, 0)?;
    let encoding = match h.word(0) {
        0x12fd0019 => Encoding::Photon,
        0x12fd0086 if Record::<4>::load(file, 100)?.word(0) == 0 => Encoding::Ctb,
        0x12fd0086 => Encoding::Protected,
        _ => return Err("Unsupported Chitu header".into()),
    };
    let settings = if h.address(84) > 0 && h.word(88) >= 28 {
        let p = Record::<28>::load(file, h.address(84))?;
        Some(settings(
            report,
            p.number(8),
            p.number(12),
            p.number(16),
            p.number(20),
            p.number(24),
            false,
        ))
    } else {
        None
    };
    report.row(
        "Chitu",
        format!(
            "Version {} · {} anti-aliasing planes",
            h.word(4),
            h.word(92).max(1)
        ),
        "",
    );
    Ok(Job {
        width: h.word(52),
        height: h.word(56),
        layers: h.word(68),
        table: h.address(64),
        previews: [h.address(60), h.address(72)],
        encoding,
        height_mm: h.number(32),
        exposure: h.number(36),
        bottom: h.number(40),
        bottom_count: h.word(48),
        settings,
        seconds: h.word(76),
    })
}

fn workshop(file: &File, ext: &str, report: &mut Report) -> Result<Job, String> {
    let index = Record::<40>::named(file, 0, b"ANYCUBIC\0")?;
    let h = Record::<88>::named(file, index.address(20), b"HEADER\0")?;
    let table = index.address(36);
    let layers = Record::<20>::named(file, table, b"LAYERDEF\0")?.word(16);
    let settings = settings(
        report,
        h.number(40),
        h.number(44),
        h.number(48),
        h.number(52),
        h.number(68),
        true,
    );
    report.row(
        "Photon Workshop",
        format!("Version {} · {} μm pitch", index.word(12), h.number(16)),
        "",
    );
    let encoding = if ext == "pws" {
        Encoding::Pws(h.word(56).max(1))
    } else {
        Encoding::Pwma
    };
    Ok(Job {
        width: h.word(60),
        height: h.word(64),
        layers,
        table: table + 20,
        previews: [index.address(28), 0],
        encoding,
        height_mm: h.number(20),
        exposure: h.number(24),
        bottom: h.number(32),
        bottom_count: h.number(36) as u32,
        settings: Some(settings),
        seconds: if h.word(12) >= 72 { h.word(84) } else { 0 },
    })
}

impl Job {
    fn describe_summary(&self, report: &mut Report) {
        report.summary = format!(
            "{} layers · {} mm · {} × {} px",
            self.layers, self.height_mm, self.width, self.height
        );
        if self.seconds > 0 {
            report.summary += &format!(
                " · {}h {:02}m {:02}s estimated",
                self.seconds / 3600,
                self.seconds % 3600 / 60,
                self.seconds % 60
            );
        }
    }
    fn describe(&self, report: &mut Report) {
        self.describe_summary(report);
        report.row(
            "Exposure",
            format!(
                "{} s · {} bottom layers at {} s",
                self.exposure, self.bottom_count, self.bottom
            ),
            "",
        );
        if matches!(self.encoding, Encoding::Protected) {
            report.summary += " · protected layers unavailable";
            report.row("Job", report.summary.clone(), "");
        } else if matches!(self.encoding, Encoding::Photon) {
            report.row("Layer view", "First exposure plane only", "");
        }
    }
    fn thumbnail(&self, file: &File, cancel: &AtomicBool) -> Result<Picture, String> {
        for &ptr in self.previews.iter().filter(|&&p| p > 0) {
            let preview = if self.encoding.workshop() {
                raster::workshop_preview(file, ptr)
            } else {
                raster::chitu_preview(file, ptr, cancel)
            };
            if let Ok(image) = preview {
                return Ok(image);
            }
        }
        Err("No readable printer thumbnail".into())
    }
    fn layer(
        &self,
        file: &File,
        index: u32,
        report: &mut Report,
        cancel: &AtomicBool,
    ) -> Result<Picture, String> {
        let (offset, size, info) = if self.encoding.workshop() {
            let r = Record::<32>::load(file, self.table + 32 * u64::from(index))?;
            (
                r.address(0),
                r.word(4),
                format!(
                    "{} mm thickness · {} s exposure · {} mm lift",
                    r.number(20),
                    r.number(16),
                    r.number(8)
                ),
            )
        } else {
            let r = Record::<36>::load(file, self.table + 36 * u64::from(index))?;
            (
                r.address(12),
                r.word(16),
                format!(
                    "Z {:.3} mm · {} s exposure · {} s off",
                    r.number(0),
                    r.number(4),
                    r.number(8)
                ),
            )
        };
        report.row("Job", report.summary.clone(), "");
        report.summary = format!("Layer {} / {} · {info}", index + 1, self.layers);
        let image = raster::mask(file, offset, size, self, cancel)?;
        report.summary.push_str(&format!(
            " · Mask preview {} × {} px",
            image.width, image.height
        ));
        Ok(image)
    }
}

pub(super) fn page(
    file: &File,
    ext: &str,
    page: usize,
    cancel: &AtomicBool,
) -> Result<Report, String> {
    let mut report = Report::new(format!("{} · Resin print", ext.to_ascii_uppercase()));
    let job = header(file, ext, &mut report)?;
    if page > job.layers as usize {
        return Err("Invalid resin layer".into());
    }
    job.describe(&mut report);
    let protected = matches!(job.encoding, Encoding::Protected);
    let image = if page == 0 {
        match job.thumbnail(file, cancel) {
            Ok(image) => image,
            Err(_) if protected => return Ok(report),
            Err(_) => {
                let image = job.layer(file, 0, &mut report, cancel)?;
                job.describe_summary(&mut report);
                report.summary.push_str(&format!(
                    " · first layer preview {} × {} px",
                    image.width, image.height
                ));
                image
            }
        }
    } else {
        job.layer(file, page as u32 - 1, &mut report, cancel)?
    };
    let count = job.layers as usize;
    if !protected {
        report.navigation = Some(Navigation::new(
            file,
            ext,
            Location {
                page,
                ..Default::default()
            },
            Vec::new(),
            page < count,
            0,
        )?);
    }
    report.visual = Visual::Frames(Frames {
        id: 0,
        width: image.width,
        height: image.height,
        pixels: image.rgba,
        fps: 0.,
        timestamps: Vec::new(),
        count: 1,
        pages: count + 1,
        first: 0,
        total: 1,
    });
    Ok(report)
}

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    let mut report = page(file, ext, 0, cancel)?;
    let image = match &report.visual {
        Visual::Frames(frame) => Some(ImageThumbnail {
            width: frame.width as u32,
            height: frame.height as u32,
            premultiplied_rgba: frame.pixels.clone(),
        }),
        _ => None,
    };
    if report.navigation.is_none() {
        report.visual = Visual::List;
    }
    Ok(Inspection { report, image })
}
