//! A segmentation is an optional layer on the local Files viewer. Only
//! explicitly named sibling files with the same voxel geometry can overlay.
use super::{AtomicBool, DocumentResources, File, Volume, check, grid::Grid, nifti, nrrd};
use little_clip_core::file_source::FileSource;

pub struct Mask {
    pub name: String,
    pub regions: Vec<u16>,
    grid: Grid,
    samples: Vec<u16>,
}

impl Mask {
    pub fn at(&self, point: [usize; 3]) -> Option<u16> {
        self.samples
            .get(self.grid.index(point, 0)?)
            .copied()
            .filter(|v| *v != 0)
    }

    pub(super) fn heap_bytes(&self) -> usize {
        self.name.capacity() + 2 * (self.samples.capacity() + self.regions.capacity())
    }

    pub(super) fn build(
        name: String,
        mask: Volume,
        grid: &Grid,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        if !grid.aligned(&mask.grid) || mask.original_frames != 1 || !mask.scalar {
            return Err("The segmentation and image grids differ".into());
        }
        let mut samples = Vec::with_capacity(mask.values.len());
        let mut seen = vec![false; 65536];
        let mut regions = Vec::new();
        for row in mask.values.chunks(4096) {
            check(cancel)?;
            for &value in row {
                let id = value as u16;
                if value != f32::from(id) {
                    return Err("Region labels must be non-negative integers".into());
                }
                if id != 0 && !seen[usize::from(id)] {
                    if regions.len() == 256 {
                        return Err("Too many distinct region labels".into());
                    }
                    seen[usize::from(id)] = true;
                    regions.push(id);
                }
                samples.push(id);
            }
        }
        if regions.is_empty() {
            return Err("Empty segmentation".into());
        }
        regions.sort_unstable();
        Ok(Self {
            name,
            grid: mask.grid,
            samples,
            regions,
        })
    }
}

pub(super) fn attach(
    volume: &mut Volume,
    file: &File,
    ext: &str,
    root: &DocumentResources,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if volume.labels || !volume.grid.anatomical {
        return Ok(());
    }
    let source = FileSource::capture_file(file)?;
    let Some(name) = source.path().file_name().and_then(|s| s.to_str()) else {
        return Ok(());
    };
    let Some(stem) = name
        .len()
        .checked_sub(ext.len() + 1)
        .and_then(|n| name.get(..n))
    else {
        return Ok(());
    };
    if !name[stem.len()..].eq_ignore_ascii_case(&format!(".{ext}"))
        || ["_seg", "_dseg", ".seg"]
            .iter()
            .any(|end| stem.ends_with(end))
    {
        return Ok(());
    }
    let Ok(original) = root.open_reference_no_links(name) else {
        return Ok(());
    };
    if source.check_file(&original).is_err() {
        return Ok(());
    }
    // No directory scan and no paths taken from inside the volume.
    let candidates = [
        ".seg.nrrd",
        "_seg.nii.gz",
        "_dseg.nii.gz",
        "_seg.nii",
        "_dseg.nii",
    ];
    let mut found = candidates.into_iter().filter_map(|suffix| {
        let name = format!("{stem}{suffix}");
        root.open_reference_no_links(&name)
            .ok()
            .map(|file| (name, file))
    });
    let Some((name, mut mask)) = found.next() else {
        return Ok(());
    };
    if found.next().is_some() {
        volume.notice = Some("Multiple matching masks · overlay skipped");
        return Ok(());
    }
    let layer = load(name, &mut mask, &volume.grid, cancel);
    check(cancel)?;
    match layer {
        Ok(mask) => volume.mask = Some(mask),
        Err(_) => volume.notice = Some("Incompatible segmentation · overlay skipped"),
    }
    Ok(())
}

fn load(name: String, file: &mut File, grid: &Grid, cancel: &AtomicBool) -> Result<Mask, String> {
    let source = FileSource::capture_file(file)?;
    if source.observed_size() > 128 << 20 {
        return Err("Oversized segmentation".into());
    }
    let volume = if name.ends_with(".nrrd") {
        nrrd::read(file, false, cancel)?
    } else {
        nifti::read(file, false, cancel)?
    };
    let mask = Mask::build(name, volume, grid, cancel)?;
    source.check_file(file)?;
    Ok(mask)
}
