//! Shared source limits, typed replies and bounded transport for diagram workers.
pub mod strip;
use little_clip_core::{
    CommandRequest,
    diagram::{Format, MAX_DRAWING_SOURCE_BYTES as MAX_DRAWING_SOURCE},
    process::bundled_worker,
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
pub const MAX_SOURCE: usize = 256 * 1024;
pub const MAX_OUTPUT: usize = 8 * 1024 * 1024;
pub const MAX_SVG: usize = 2 * 1024 * 1024;
pub const WIDTH: u32 = 1536;
pub const HEIGHT: u32 = 1024;
pub const WORKER_FLAG: &str = "--internal-diagram-worker";
pub const MEMORY_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
pub const CPU_LIMIT: u64 = 6;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Request {
    pub format: Format,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreground: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart_frame: Option<ChartFrame>,
    /// Only passive rows opt in to layout shortcuts. Omitted by older hosts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strip: bool,
    /// Request a packed premultiplied surface. Legacy workers ignore it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strip_pixels: bool,
}

/// One reproducible point on the chart's private timer. Older workers
/// omit this optional field and continue to supply a static preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChartFrame {
    pub epoch_ms: u64,
    pub interval_ms: u32,
    pub index: u8,
}

impl ChartFrame {
    pub const MAX_INDEX: u8 = 60;

    pub fn valid(self, format: Format) -> bool {
        matches!(format, Format::Vega | Format::VegaLite)
            && self.epoch_ms < 253_402_300_800_000
            && (100..=60_000).contains(&self.interval_ms)
            && self.index <= Self::MAX_INDEX
    }
}

/// Natural equation dimensions relative to the surrounding text's font size.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MathLayout {
    pub width_em: f32,
    pub height_em: f32,
    /// Distance from the top edge to the text baseline, in em.
    pub baseline_em: f32,
}
impl MathLayout {
    pub fn valid(self) -> bool {
        [self.width_em, self.height_em, self.baseline_em]
            .iter()
            .all(|value| value.is_finite() && *value >= 0.0 && *value <= 512.0)
            && self.baseline_em <= self.height_em
    }
}

/// Source-space viewport for a drawing's normalized, outlined preview.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DrawingLayout {
    pub origin: [f64; 2],
    pub size: [f64; 2],
}
impl DrawingLayout {
    pub fn valid(self) -> bool {
        self.origin
            .iter()
            .all(|value| value.is_finite() && value.abs() <= 1e12)
            && self
                .size
                .iter()
                .all(|value| value.is_finite() && *value > 0.0 && *value <= 16384.0)
    }
}

/// An immutable rendered diagram, retaining vectors for export and source inspection.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Rendered {
    pub svg: String,
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Non-fatal renderer limitations, retained alongside the image.
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub math: Option<MathLayout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<DrawingLayout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart_frame: Option<ChartFrame>,
}

impl Rendered {
    pub fn validate(&self, format: Format) -> Result<(), String> {
        if self.chart_frame.is_some_and(|f| !f.valid(format)) {
            return Err("Invalid chart frame in worker response".into());
        }
        let expects_math = matches!(format, Format::Math | Format::MathInline);
        if self.math.is_some() != expects_math || self.math.is_some_and(|layout| !layout.valid()) {
            return Err("Invalid equation layout in worker response".into());
        }
        if self.drawing.is_some() != (format == Format::Excalidraw)
            || self.drawing.is_some_and(|layout| !layout.valid())
        {
            return Err("Invalid drawing viewport in worker response".into());
        }
        if self.width == 0
            || self.height == 0
            || self.width > WIDTH
            || self.height > HEIGHT
            || self.svg.len() > MAX_SVG
            || self.png.len() > MAX_OUTPUT / 2
            || self.warnings.len() > 16
            || self
                .warnings
                .iter()
                .any(|warning| warning.chars().count() > 1024)
        {
            return Err("Diagram worker exceeded output limits".into());
        }
        Ok(())
    }
}

/// Renders diagram text in a bounded, owned copy of the current host executable.
///
/// Call this from a preview worker, never a UI callback. Cancellation kills/reaps
/// the process group; no diagram source can choose a command or resolve resources.
/// The host must dispatch the diagram worker flag before ordinary startup
/// for installations without a separate diagram executable.
///
/// # Errors
/// Returns source-budget, admission/spawn, cancellation, parse/render or protocol errors.
pub fn render(format: Format, source: &str, cancelled: &AtomicBool) -> Result<Rendered, String> {
    render_request(format, source, None, cancelled)
}

/// Renders a transparent equation with native text metrics and the requested ink.
///
/// Run on a preview worker, like [`render`]. Explicit LaTeX colors are preserved.
///
/// # Errors
/// Returns the same bounded worker and source errors as [`render`].
pub fn render_math(
    source: &str,
    display: bool,
    foreground: [u8; 3],
    cancelled: &AtomicBool,
) -> Result<Rendered, String> {
    render_request(
        if display {
            Format::Math
        } else {
            Format::MathInline
        },
        source,
        Some(foreground),
        cancelled,
    )
}

pub fn render_request(
    format: Format,
    source: &str,
    foreground: Option<[u8; 3]>,
    cancelled: &AtomicBool,
) -> Result<Rendered, String> {
    request_frame(format, source, foreground, None, false, cancelled)
}

/// Render a passive file preview. Editors and exports use [`render`] for
/// canonical layout even when a positioned preview can skip an external tool.
///
/// # Errors
/// Returns the same validation, cancellation and worker errors as [`render`].
pub fn render_strip(
    format: Format,
    source: &str,
    cancelled: &AtomicBool,
) -> Result<Rendered, String> {
    request_frame(format, source, None, None, true, cancelled)
}

/// Render a selected timer step on an existing chart preview worker.
/// The clock is supplied by an earlier render of the same source revision.
pub fn render_chart_frame(
    format: Format,
    source: &str,
    frame: ChartFrame,
    cancelled: &AtomicBool,
) -> Result<Rendered, String> {
    if !frame.valid(format) {
        return Err("Invalid chart playback request".into());
    }
    request_frame(format, source, None, Some(frame), false, cancelled)
}

fn request_frame(
    format: Format,
    source: &str,
    foreground: Option<[u8; 3]>,
    chart_frame: Option<ChartFrame>,
    strip: bool,
    cancelled: &AtomicBool,
) -> Result<Rendered, String> {
    let mode = if strip { Mode::Strip } else { Mode::Full };
    let bytes = invoke(format, source, foreground, chart_frame, mode, cancelled)?;
    read_response(&bytes, format, chart_frame)
}

enum Mode {
    Full,
    Strip,
    Pixels,
}

fn invoke(
    format: Format,
    source: &str,
    foreground: Option<[u8; 3]>,
    chart_frame: Option<ChartFrame>,
    mode: Mode,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>, String> {
    validate_source(format, source)?;
    if cancelled.load(Ordering::Relaxed) {
        return Err("Diagram preview cancelled".into());
    }
    let request = serde_json::to_vec(&Request {
        format,
        source: source.to_owned(),
        foreground,
        chart_frame,
        strip: !matches!(mode, Mode::Full),
        strip_pixels: matches!(mode, Mode::Pixels),
    })
    .map_err(|error| error.to_string())?;
    let worker = std::env::current_exe()
        .ok()
        .and_then(|host| bundled_worker(&host, "clip-diagram-worker"))
        .unwrap_or_else(|| PathBuf::from("/proc/self/exe"));
    let output = CommandRequest::new(worker)
        .preview_worker()
        .arg(WORKER_FLAG)
        .stdin_bytes(request)
        .timeout(Duration::from_secs(8))
        .resource_limit(rustix::process::Resource::As, MEMORY_LIMIT)
        .resource_limit(rustix::process::Resource::Cpu, CPU_LIMIT)
        .resource_limit(rustix::process::Resource::Fsize, MAX_OUTPUT as u64)
        .max_output_bytes(MAX_OUTPUT)
        .own_process_group()
        .die_with_parent()
        .run_cancellable(cancelled)
        .map_err(|error| error.to_string())?;
    if !output.status.success() || output.stdout_truncated {
        return Err(format!(
            "Diagram worker failed: {}",
            output.stderr_lossy().chars().take(512).collect::<String>()
        ));
    }
    Ok(output.stdout)
}

fn read_response(
    bytes: &[u8],
    format: Format,
    chart_frame: Option<ChartFrame>,
) -> Result<Rendered, String> {
    let result: Result<Rendered, String> = serde_json::from_slice(bytes)
        .map_err(|error| format!("Invalid diagram worker response: {error}"))?;
    let rendered = result.map_err(|error| error.chars().take(4096).collect::<String>())?;
    rendered.validate(format)?;
    if chart_frame.is_some() && rendered.chart_frame != chart_frame {
        return Err("The diagram worker did not return the requested chart frame".into());
    }
    Ok(rendered)
}

pub fn validate_source(format: Format, source: &str) -> Result<(), String> {
    let limit = if format == Format::Excalidraw {
        MAX_DRAWING_SOURCE
    } else {
        MAX_SOURCE
    };
    if source.len() > limit || source.contains('\0') {
        return Err(format!(
            "Diagram source exceeds {} KiB or contains a NUL byte",
            limit / 1024
        ));
    }
    Ok(())
}

#[cfg(feature = "test-support")]
pub mod test_support;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bundled_executable_in_the_host_directory_is_selected() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let host = dir.path().join("desktop");
        let worker = dir.path().join("clip-diagram-worker");
        std::fs::write(&host, b"").unwrap();
        assert!(bundled_worker(&host, "clip-diagram-worker").is_none());
        symlink(&host, &worker).unwrap();
        assert!(bundled_worker(&host, "clip-diagram-worker").is_none());
        std::fs::remove_file(&worker).unwrap();
        std::fs::write(&worker, b"").unwrap();
        for (folder, file, selected) in [
            (0o755, 0o644, false),
            (0o755, 0o755, true),
            (0o755, 0o777, false),
            (0o777, 0o755, false),
        ] {
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(folder)).unwrap();
            std::fs::set_permissions(&worker, std::fs::Permissions::from_mode(file)).unwrap();
            assert_eq!(
                bundled_worker(&host, "clip-diagram-worker").is_some(),
                selected
            );
        }
    }

    #[test]
    fn chart_time_is_optional_bounded_and_format_specific() {
        let frame = ChartFrame {
            epoch_ms: 123,
            interval_ms: 1000,
            index: 60,
        };
        assert!(frame.valid(Format::Vega));
        assert!(!frame.valid(Format::Graphviz));
        assert!(!ChartFrame { index: 61, ..frame }.valid(Format::Vega));
        assert!(
            !ChartFrame {
                interval_ms: 0,
                ..frame
            }
            .valid(Format::Vega)
        );
        let old = Request {
            format: Format::Vega,
            source: "{}".into(),
            foreground: None,
            chart_frame: None,
            strip: false,
            strip_pixels: false,
        };
        let text = serde_json::to_string(&old).unwrap();
        assert!(!text.contains("strip"));
        assert!(!serde_json::from_str::<Request>(&text).unwrap().strip);
        assert!(!text.contains("chart_frame"));
        assert!(
            serde_json::from_str::<Request>(&text)
                .unwrap()
                .chart_frame
                .is_none()
        );
    }
}
