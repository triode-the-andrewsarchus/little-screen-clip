//! Bounded volume previews for visual inspection. Pixels and geometry stay
//! local to the recording. Previews never retain patient or free-form tags.
//! Only the explicit DICOM inventory can request individual descriptive fields.
mod data;
mod dicom;
pub use dicom::{DicomColumn, DicomInfo, inventory as dicom_inventory};
mod grid;
mod mask;
pub use mask::Mask;
mod nifti;
mod nrrd;
mod render;
#[cfg(test)]
mod tests;

use super::{AtomicBool, File, ImageThumbnail, Inspection, Ordering, Report, Visual, arrays::Kind};
use grid::{Plan, Space};
use little_clip_core::kernel_interface::DocumentResources;
pub use render::{Display, Plane, Projection, Window};
use std::{io::Read, sync::Arc};

/// Calibrated source dimensions in the viewer's spatial axis order. No
/// pixel frames, segmentation data or descriptive patient tags are loaded.
pub struct Geometry {
    pub size: [usize; 3],
    pub frames: usize,
    pub spacing_mm: Option<[f32; 3]>,
}

impl Geometry {
    fn new(dimensions: [usize; 3], frames: usize, space: Space) -> Result<Self, String> {
        let plan = Plan::new(dimensions, frames, true, 768 << 10)?;
        let grid = space.orient(&plan);
        Ok(Self {
            size: grid.original,
            frames,
            spacing_mm: grid.mm.then_some(grid.spacing),
        })
    }
}

pub fn geometry(
    file: &mut File,
    ext: &str,
    root: Option<&DocumentResources>,
    token: &AtomicBool,
) -> Result<Geometry, String> {
    check(token)?;
    let layout = match ext {
        "dcm" => return Ok(dicom_inventory(file, root, token, &[])?.geometry),
        "nrrd" => nrrd::layout(file)?,
        "nii" | "nii.gz" => nifti::layout(file)?,
        _ => return Err("Unsupported volume".into()),
    };
    Geometry::new(layout.dimensions, layout.frames, layout.space)
}

pub struct Study {
    pub volumes: Vec<Volume>,
    pub partial: bool,
}

pub struct Volume {
    pub label: String,
    /// Display axes are right, anterior, superior where a spatial frame is
    /// known. Oblique inputs stay on the original voxel planes.
    pub grid: grid::Grid,
    pub frames: usize,
    pub original_frames: usize,
    pub range: [f32; 2],
    pub window: Window,
    pub inverted: bool,
    pub labels: bool,
    pub mask: Option<Mask>,
    scalar: bool,
    pub start: [usize; 3],
    pub notice: Option<&'static str>,
    values: Vec<f32>,
    rgb: Option<Vec<[u8; 3]>>,
}

impl Volume {
    pub fn color(&self) -> bool {
        self.rgb.is_some()
    }

    pub fn value(&self, point: [usize; 3], frame: usize) -> Option<f32> {
        self.values
            .get(self.grid.index(point, frame)?)
            .copied()
            .filter(|n| n.is_finite())
    }

    pub fn color_at(&self, point: [usize; 3], frame: usize) -> Option<[u8; 3]> {
        self.rgb
            .as_ref()?
            .get(self.grid.index(point, frame)?)
            .copied()
    }

    pub fn dimensions(&self) -> String {
        let [x, y, z] = self.grid.original;
        let mut description = format!("{x} × {y} × {z}");
        if self.original_frames > 1 {
            description.push_str(&format!(" · {} frames", self.original_frames));
        }
        description
    }

    pub fn spacing(&self) -> String {
        let [x, y, z] = self.grid.spacing;
        let unit = if self.grid.mm { "mm" } else { "units" };
        format!("{x:.3} × {y:.3} × {z:.3} {unit}")
    }

    pub fn source_frame(&self, frame: usize) -> usize {
        if self.frames <= 1 {
            0
        } else {
            grid::sample(frame, self.frames, self.original_frames)
        }
    }

    fn new(label: String, plan: Plan, space: Space, values: Vec<f32>) -> Result<Self, String> {
        if values.len() != plan.len() {
            return Err("Incomplete volume".into());
        }
        let (range, window) = Window::auto(&values)?;
        Ok(Self {
            label,
            grid: space.orient(&plan),
            start: space.order().map(|i| plan.size[i] / 2),
            notice: None,
            frames: plan.frames,
            original_frames: plan.original_frames,
            range,
            window,
            inverted: false,
            labels: false,
            mask: None,
            scalar: true,
            values,
            rgb: None,
        })
    }

    fn reduced(&self) -> bool {
        self.frames < self.original_frames || self.grid.original != self.grid.size
    }
}

impl Study {
    pub(super) fn heap_bytes(&self) -> usize {
        self.volumes.capacity() * size_of::<Volume>()
            + self
                .volumes
                .iter()
                .map(|v| {
                    v.label.capacity()
                        + v.mask.as_ref().map_or(0, Mask::heap_bytes)
                        + 4 * v.values.capacity()
                        + v.rgb.as_ref().map_or(0, |rgb| 3 * rgb.capacity())
                })
                .sum::<usize>()
    }

    fn inspect(self, title: &str, strip: bool, cancel: &AtomicBool) -> Result<Inspection, String> {
        let first = self.volumes.first().ok_or("No image volumes to show")?;
        let mut report = Report::new(title);
        report.limited = self.partial || self.volumes.iter().any(Volume::reduced);
        report.summary = format!("{} · {}", first.label, first.dimensions());
        if self.volumes.len() > 1 {
            report
                .summary
                .push_str(&format!(" · {} series", self.volumes.len()));
        }
        if report.limited {
            report.summary.push_str(" · sampled");
        }
        report.row("Spacing", first.spacing(), "Voxel centers");
        if !first.color() {
            let [lo, hi] = first.range;
            report.row(
                "Preview range",
                format!("{lo} to {hi}"),
                "Rescaled intensity",
            );
        }
        if let Some(notice) = first.notice {
            report.row("Series", notice, "");
        }
        let image = Some(first.poster(cancel)?);
        // Strips, tile cards and the device need only the already rendered
        // poster. The interactive host asks for a full document separately.
        report.visual = Visual::Volume((!strip).then(|| Arc::new(self)));
        Ok(Inspection { report, image })
    }
}

pub(super) fn read(
    file: &mut File,
    ext: &str,
    root: Option<&DocumentResources>,
    strip: bool,
    cancel: &AtomicBool,
) -> Result<Inspection, String> {
    if ext == "dcm" {
        return dicom::read(file, root, strip, cancel)?.inspect("DICOM", strip, cancel);
    }
    let (title, mut volume) = match ext {
        "nii" | "nii.gz" => ("NIfTI", nifti::read(file, strip, cancel)?),
        "nrrd" => ("NRRD", nrrd::read(file, strip, cancel)?),
        _ => return Err("Unsupported volume".into()),
    };
    if !strip && let Some(root) = root {
        mask::attach(&mut volume, file, ext, root, cancel)?;
    }
    Study {
        volumes: vec![volume],
        partial: false,
    }
    .inspect(title, strip, cancel)
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Preview cancelled".into())
    } else {
        Ok(())
    }
}

pub fn directory(
    root: &DocumentResources,
    strip: bool,
    token: &AtomicBool,
) -> Result<Inspection, String> {
    dicom::series::directory(root, strip, token)?.inspect("DICOM series", strip, token)
}
