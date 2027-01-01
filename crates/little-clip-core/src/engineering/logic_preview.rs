//! Retained sources and bounded summaries for saved logic captures.

use super::logic::{Capture, CaptureUse, Envelope, Lane, Trace};
use crate::{
    file_source::{FileSource, ReadCheck},
    preview_cache::Cache,
};
use std::{
    ffi::OsString,
    fs::File,
    ops::Range,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const PREVIEW_LANES: usize = 8;
const PREVIEW_COLUMNS: usize = 192;
const PREVIEW_SAMPLES: u64 = 4096;
const PREVIEW_EDGES: usize = 256;

const LANE_COLORS: [[u8; 3]; 8] = [
    [182, 191, 202],
    [238, 128, 73],
    [235, 94, 110],
    [239, 173, 68],
    [229, 211, 72],
    [96, 208, 136],
    [86, 165, 245],
    [185, 125, 230],
];

/// Stable preview ink for a logic channel in source order.
pub fn lane_rgb(index: usize) -> [u8; 3] {
    let tint = (index / LANE_COLORS.len()).min(4) as u16 * 22;
    LANE_COLORS[index % LANE_COLORS.len()]
        .map(|value| (u16::from(value) + u16::from(255 - value) * tint / 100) as u8)
}

pub struct Overview {
    pub label: &'static str,
    pub lanes: Vec<Lane>,
    pub span: Range<f64>,
    pub lanes_previewed: Vec<Envelope>,
    /// Complete sparse traces for file strips, indexed by preview lane.
    pub preview_edges: Vec<Option<Trace>>,
    pub note: Option<String>,
}

impl Overview {
    fn retained_bytes(&self) -> usize {
        use super::logic::{Bin, Edge};
        self.lanes.capacity() * size_of::<Lane>()
            + self
                .lanes
                .iter()
                .map(|lane| lane.name.capacity())
                .sum::<usize>()
            + self.lanes_previewed.capacity() * size_of::<Envelope>()
            + self
                .lanes_previewed
                .iter()
                .map(|lane| lane.bins.capacity() * size_of::<Bin>())
                .sum::<usize>()
            + self.preview_edges.capacity() * size_of::<Option<Trace>>()
            + self
                .preview_edges
                .iter()
                .flatten()
                .map(|trace| trace.edges.capacity() * size_of::<Edge>())
                .sum::<usize>()
            + self.note.as_ref().map_or(0, String::capacity)
    }

    pub fn sampled(&self) -> bool {
        self.lanes_previewed.iter().any(Envelope::sampled)
    }
}

pub struct Recording {
    file: File,
    source: FileSource,
    capture: Capture,
    check: ReadCheck,
}

impl Recording {
    pub fn open(path: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        let (file, source) = ReadCheck::default().open(path, None, cancel)?;
        Self::from_file(path, file, source, CaptureUse::Interactive)
    }

    fn from_file(
        path: &Path,
        file: File,
        source: FileSource,
        usage: CaptureUse,
    ) -> Result<Self, String> {
        let capture = Capture::open_for(
            file.try_clone().map_err(|error| error.to_string())?,
            path,
            usage,
        )?;
        source.check_file(&file)?;
        Ok(Self {
            file,
            source,
            capture,
            check: ReadCheck::default(),
        })
    }

    /// Returns the measured strip overview without retaining the capture,
    /// its decoder or the temporary backing file. Alias names affect both
    /// format detection and the single-channel Saleae export label.
    ///
    /// # Errors
    /// Propagates guarded input, format, sampling and cancellation failures.
    pub fn preview_file(path: &Path, cancel: &AtomicBool) -> Result<Arc<Overview>, String> {
        static STRIPS: Cache<OsString, Overview> = Cache::new(8 << 20);
        let (file, source) = ReadCheck::default().open(path, None, cancel)?;
        let name = path.file_name().unwrap_or_default().to_owned();
        STRIPS.load(&source, name, cancel, || {
            let capture = Self::from_file(path, file, source.clone(), CaptureUse::Strip)?;
            let preview = capture.preview(cancel)?;
            let bytes = preview.retained_bytes();
            Ok((preview, bytes))
        })
    }

    pub fn with_check(&mut self, check: ReadCheck) {
        self.check = check;
    }

    pub fn source(&self) -> &FileSource {
        &self.source
    }

    pub fn domain(&self) -> Range<f64> {
        let mut start = f64::INFINITY;
        let mut end = f64::NEG_INFINITY;
        for bounds in
            (0..self.capture.lanes().len()).filter_map(|lane| self.capture.time_bounds(lane))
        {
            start = start.min(bounds.start);
            end = end.max(bounds.end);
        }
        start..end.max(start + f64::EPSILON)
    }

    pub fn overview(&self, cancel: &AtomicBool) -> Result<Overview, String> {
        self.overview_with_edges(0, cancel)
    }

    /// Preserves measured transitions for sparse file-strip lanes.
    pub fn preview(&self, cancel: &AtomicBool) -> Result<Overview, String> {
        self.overview_with_edges(PREVIEW_EDGES, cancel)
    }

    fn overview_with_edges(
        &self,
        edge_limit: usize,
        cancel: &AtomicBool,
    ) -> Result<Overview, String> {
        self.checked(cancel, |capture| {
            let span = self.domain();
            let lanes_previewed = (0..capture.lanes().len().min(PREVIEW_LANES))
                .map(|index| {
                    let time = capture.time_bounds(index).unwrap_or_else(|| span.clone());
                    if time.is_empty() {
                        return Ok(Envelope {
                            time,
                            bins: Vec::new(),
                        });
                    }
                    capture.summarize(index, time, PREVIEW_COLUMNS, PREVIEW_SAMPLES, cancel)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let preview_edges = lanes_previewed
                .iter()
                .enumerate()
                .map(|(index, envelope)| {
                    if edge_limit == 0
                        || envelope.bins.is_empty()
                        || envelope.sampled()
                        || envelope.bins.iter().map(|bin| bin.transitions).sum::<u64>()
                            > edge_limit as u64
                    {
                        return None;
                    }
                    capture
                        .read_edges(index, envelope.time.clone(), edge_limit, cancel)
                        .ok()
                        .filter(|trace| trace.inspected_until >= envelope.time.end)
                })
                .collect();
            Ok(Overview {
                label: label(self.source.path()),
                lanes: capture.lanes().to_vec(),
                span,
                lanes_previewed,
                preview_edges,
                note: capture.note().map(str::to_owned),
            })
        })
    }

    pub fn refine(
        &self,
        previous: Range<f64>,
        cancel: &AtomicBool,
    ) -> Result<(bool, Option<Overview>), String> {
        let complete = self.checked(cancel, |capture| capture.refine(cancel))?;
        let updated = (self.domain() != previous)
            .then(|| self.overview(cancel))
            .transpose()?;
        Ok((complete, updated))
    }

    pub fn checked<T>(
        &self,
        cancel: &AtomicBool,
        read: impl FnOnce(&Capture) -> Result<T, String>,
    ) -> Result<T, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Logic read cancelled".into());
        }
        self.check.validate(cancel)?;
        self.source.check_file(&self.file)?;
        let value = read(&self.capture)?;
        self.source.check_file(&self.file)?;
        self.check.validate(cancel)?;
        Ok(value)
    }
}

/// Short display name of a supported logic capture path.
pub fn label(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    if extension.eq_ignore_ascii_case("sr") {
        "Sigrok"
    } else if extension.eq_ignore_ascii_case("dsl") {
        "DSView"
    } else if extension.eq_ignore_ascii_case("vcd") {
        "VCD"
    } else {
        "Saleae Logic"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_strip_preserves_narrow_pulse_at_its_measured_time() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("pulse.vcd");
        std::fs::write(
            &path,
            "$timescale 1 ns $end\n$scope module top $end\n$var wire 1 ! pulse $end\n\
             $upscope $end\n$enddefinitions $end\n#0\n0!\n#17\n1!\n#18\n0!\n#10000\n",
        )
        .unwrap();
        let cancel = AtomicBool::new(false);
        let recording = Recording::open(&path, &cancel).unwrap();
        let preview = recording.preview(&cancel).unwrap();
        let first = Recording::preview_file(&path, &cancel).unwrap();
        let next = Recording::preview_file(&path, &cancel).unwrap();
        assert!(Arc::ptr_eq(&first, &next));
        assert_eq!(
            first.preview_edges[0].as_ref().unwrap().edges,
            preview.preview_edges[0].as_ref().unwrap().edges
        );
        assert!(Recording::preview_file(&path, &AtomicBool::new(true)).is_err());
        std::fs::write(&path, b"broken capture").unwrap();
        assert!(Recording::preview_file(&path, &cancel).is_err());
        let trace = preview.preview_edges[0].as_ref().unwrap();
        assert_eq!(trace.edges.len(), 2);
        for (edge, time) in trace.edges.iter().zip([17e-9, 18e-9]) {
            assert!((edge.time_seconds - time).abs() < 1e-15);
        }
    }
}
