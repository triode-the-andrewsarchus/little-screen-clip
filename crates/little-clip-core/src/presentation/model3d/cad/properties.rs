//! Opt-in mass properties. Use DRAW's analytic integration on the shape itself,
//! never the preview mesh. The input occupies a private, read-only data mount.
use super::{
    AtomicBool, Details, Duration, File, ModelFormat, Path, draw_command, draw_request, unpack,
};
use crate::file_source::read_held_snapshot;

#[derive(Debug, Default)]
pub struct MassProperties {
    pub solids: Option<u64>,
    pub faces: Option<u64>,
    pub edges: Option<u64>,
    pub spans: Option<[f64; 3]>,
    pub area: Option<f64>,
    pub volume: Option<f64>,
    /// Volume centroid for uniform density.
    pub centroid: Option<[f64; 3]>,
    /// Principal moments divided by density, in descending order.
    pub moments: Option<[f64; 3]>,
}

/// Inspect STEP, IGES or BREP geometry under the CAD worker limits. Closed
/// shells contribute volume. Open surfaces can still have an area and bounds.
/// STEP and IGES are imported as millimetres, BREP retains model units.
pub fn mass_properties(
    path: &Path,
    input: &mut File,
    cancel: &AtomicBool,
) -> Option<MassProperties> {
    const LIMIT: usize = 16 << 20;
    crate::preview_cache::check_cancelled(cancel).ok()?;
    let format = ModelFormat::from_path(path)?;
    if !matches!(
        format,
        ModelFormat::Step | ModelFormat::StepZip | ModelFormat::Iges | ModelFormat::Brep
    ) {
        return None;
    }
    let request = draw_request(Duration::from_secs(5)).ok()?;
    let (mut bytes, _) = read_held_snapshot(input, LIMIT).ok()?;
    if format == ModelFormat::StepZip {
        bytes = unpack(&bytes, &["step", "stp", "p21"], LIMIT).ok()?;
    }
    let read = draw_command(format, &bytes, &mut Details::default()).ok()?;
    // Only fixed commands are interpolated. Put labels after the importer to
    // keep diagnostics out of the report. A failure cannot publish half a row.
    let script = format!(
        "pload MODELING XDE; {read}; puts @@COUNTS; puts [nbshapes part]; puts @@BOUNDS; puts [bounding part -nodraw -optimal -print]; puts @@AREA; puts [sprops part -full]; puts @@VOLUME; puts [vprops part c -full]; puts @@END"
    );
    let reply = request
        .args([
            "--ro-bind-data",
            "0",
            "/input",
            "--",
            "/draw",
            "-b",
            "-c",
            &script,
        ])
        .max_output_bytes(64 << 10)
        .stdin_bytes(bytes)
        .run_cancellable(cancel)
        .ok()?;
    if reply.stdout_truncated || !reply.status.success() {
        return None;
    }
    report(std::str::from_utf8(&reply.stdout).ok()?)
}

fn report(output: &str) -> Option<MassProperties> {
    let (_, report) = output.rsplit_once("@@COUNTS\n")?;
    let (counts, rest) = report.split_once("@@BOUNDS\n")?;
    let (bounds, rest) = rest.split_once("@@AREA\n")?;
    let (area, rest) = rest.split_once("@@VOLUME\n")?;
    let body = rest.trim_end().strip_suffix("@@END")?;
    let count = |tag| field(counts, tag, ':')?.parse::<u64>().ok();
    let mut data = MassProperties {
        solids: count("SOLID"),
        faces: count("FACE"),
        edges: count("EDGE"),
        spans: spans(bounds),
        area: finite(field(area, "Mass", ':')?).filter(|n| *n > 0.),
        ..Default::default()
    };
    if let Some(volume) = field(body, "Mass", ':')
        .and_then(finite)
        .filter(|n| *n > 0.)
    {
        data.volume = Some(volume);
        data.centroid = triple(["X", "Y", "Z"], |key| finite(field(body, key, '=')?));
        data.moments = triple(["IX", "IY", "IZ"], |key| {
            finite(field(body, key, '=')?).filter(|n| *n >= 0.)
        })
        .map(|mut m| {
            m.sort_by(|a, b| b.total_cmp(a));
            m
        });
    }
    Some(data)
}

fn spans(bounds: &str) -> Option<[f64; 3]> {
    triple(["X-range", "Y-range", "Z-range"], |key| {
        let mut pair = field(bounds, key, ':')?.split_ascii_whitespace();
        let (lo, hi) = (finite(pair.next()?)?, finite(pair.next()?)?);
        (hi >= lo && (hi - lo).is_finite()).then_some(hi - lo)
    })
}

fn finite(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn triple(keys: [&str; 3], read: impl Fn(&str) -> Option<f64>) -> Option<[f64; 3]> {
    let [a, b, c] = keys.map(read);
    Some([a?, b?, c?])
}

fn field<'a>(s: &'a str, key: &str, separator: char) -> Option<&'a str> {
    s.lines()
        .filter_map(|line| line.split_once(separator))
        .find_map(|(k, v)| (k.trim() == key).then(|| v.trim()))
}

#[test]
fn surface_moments_are_never_substituted_for_volume() {
    let reply = "ignored\n@@COUNTS\n FACE : 3\n SOLID : 0\n@@BOUNDS\nX-range: -4 0\nY-range: 0 1\nZ-range: 0 0\n@@AREA\nMass : 4\nX = 1\nY = 1\nZ = 0\n@@VOLUME\nMass : 0\n@@END\n";
    let info = report(reply).unwrap();
    assert_eq!(info.area, Some(4.));
    assert_eq!(info.spans, Some([4., 1., 0.]));
    assert!(info.centroid.is_none() && info.volume.is_none() && info.moments.is_none());
    assert!(report(reply.trim_end_matches("@@END\n")).is_none());
}
