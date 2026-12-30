//! Optional, worker-only RAW metadata. Never use sidecar values as camera facts.
use super::{ImageMetadataSummary, MetadataGroup};
use little_clip_core::{
    file_source::{FileSource, open_regular_file},
    gallery_image::metadata::{RAW_HEADER_ARGUMENTS, RawHeaderQuery},
    kernel_interface::pin_content_directory,
    process::CommandRequest,
    raw_image::DEVELOP_MAX_BYTES,
};
use serde_json::Value;
use std::{
    collections::VecDeque,
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const XMP_LIMIT: u64 = 2 * 1024 * 1024;
type Input = (FileSource, File);
type Revision = Vec<(PathBuf, Vec<u8>)>;
// Key by all participating revisions, without retaining temporary workspaces.
static CACHE: Mutex<VecDeque<(Revision, Arc<[Value]>)>> = Mutex::new(VecDeque::new());

/// Adds embedded EXIF, IPTC and XMP and adjacent XMP to a validated RAW snapshot.
/// Call on a worker. Missing tools and unrecognized metadata leave decoder data intact.
///
/// # Errors
/// Returns an error for cancellation or failure to validate the RAW source.
pub fn enrich_raw_metadata(
    path: &Path,
    source: &FileSource,
    cancel: Option<&AtomicBool>,
    summary: &mut ImageMetadataSummary,
) -> Result<(), String> {
    enrich(path, source, cancel, summary, true)
}

/// Like [enrich_raw_metadata], but ignores all adjacent files for detached assets.
///
/// # Errors
/// Returns an error for cancellation or failure to validate the RAW source.
pub fn enrich_embedded_raw_metadata(
    path: &Path,
    source: &FileSource,
    cancel: Option<&AtomicBool>,
    summary: &mut ImageMetadataSummary,
) -> Result<(), String> {
    enrich(path, source, cancel, summary, false)
}

fn enrich(
    path: &Path,
    source: &FileSource,
    cancel: Option<&AtomicBool>,
    summary: &mut ImageMetadataSummary,
    include_sidecars: bool,
) -> Result<(), String> {
    if !little_clip_core::raw_image::is_raw_image_path(path) {
        return Ok(());
    }
    let never = AtomicBool::new(false);
    let cancel = cancel.unwrap_or(&never);
    if cancel.load(Ordering::Relaxed) {
        return Err("Photo metadata cancelled".into());
    }
    let file = open_regular_file(path, true).map_err(|e| e.to_string())?;
    source.check_file(&file)?;
    if source.observed_size() > DEVELOP_MAX_BYTES as u64 {
        return Ok(());
    }
    let mut inputs = vec![(source.clone(), file)];
    if include_sidecars {
        inputs.extend(sidecars(source));
    }
    let records = read_records(&inputs, cancel);
    if cancel.load(Ordering::Relaxed) {
        return Err("Photo metadata cancelled".into());
    }
    source.check_file(&inputs[0].1)?;
    if FileSource::capture(path)? != *source {
        return Err("Photo changed while loading metadata".into());
    }
    if let Some(records) = records {
        apply_records(&records, &inputs, summary);
    }
    Ok(())
}

// Derive only single-component names, relative to the retained, resolved RAW parent.
// No directory scan, lossy pathname conversion, XML references or symlink targets.
fn sidecars(source: &FileSource) -> Vec<Input> {
    let path = source.path();
    let Some(parent) = path.parent() else {
        return vec![];
    };
    let Ok(dir) = pin_content_directory(parent) else {
        return vec![];
    };
    let mut found = Vec::new();
    for base in [path.file_name(), path.file_stem()].into_iter().flatten() {
        for extension in [".xmp", ".XMP"] {
            let mut name = base.to_owned();
            name.push(extension);
            let Ok(file) = open_regular_file(&dir.anchor().join(&name), false) else {
                continue;
            };
            let Ok(sidecar) = FileSource::capture_file(&file) else {
                continue;
            };
            if sidecar.path() == parent.join(name)
                && (1..=XMP_LIMIT).contains(&sidecar.observed_size())
            {
                found.push((sidecar, file));
            }
        }
    }
    found
}

fn read_records(inputs: &[Input], cancel: &AtomicBool) -> Option<Arc<[Value]>> {
    let key: Revision = inputs
        .iter()
        .map(|(s, _)| (s.path().to_owned(), s.revision_key()))
        .collect();
    if let Some((_, records)) = CACHE.lock().ok()?.iter().find(|(k, _)| *k == key) {
        return Some(records.clone());
    }
    let (primary, file) = inputs.first()?;
    let header = RawHeaderQuery::missing(primary);
    let command = metadata_request(inputs, header.is_some())?;
    let output = command.run_cancellable(cancel).ok()?;
    if output.stdout_truncated || cancel.load(Ordering::Relaxed) {
        return None;
    }
    let (records, raw) = parse_replies(&output.stdout, inputs.len(), header.is_some())?;
    if let (Some(header), Some(value)) = (header, raw)
        && primary.check_file(file).is_ok()
    {
        header.accept(&value, cancel);
    }
    let records: Arc<[Value]> = records.into();
    if output.status.success()
        && inputs
            .iter()
            .all(|(source, file)| source.check_file(file).is_ok())
    {
        let mut cache = CACHE.lock().ok()?;
        cache.push_front((key, records.clone()));
        cache.truncate(32);
    }
    Some(records)
}

fn metadata_request(inputs: &[Input], with_header: bool) -> Option<CommandRequest> {
    // A single process per uncached photograph, including all sidecars. Disable
    // local Perl configuration and request only the tags used in the inspector.
    let mut command = CommandRequest::new("exiftool")
        .preview_worker()
        .die_with_parent()
        .args([
            "-config",
            "",
            "-j",
            "-G0",
            "-n",
            "-a",
            "-FileType",
            "-Make",
            "-Model",
            "-LensModel",
            "-DateTimeOriginal",
            "-CreateDate",
            "-ISO",
            "-FNumber",
            "-ExposureTime",
            "-FocalLength",
            "-Software",
            "-Composite:GPSLatitude",
            "-Composite:GPSLongitude",
            "-Composite:GPSAltitude",
        ])
        .timeout(Duration::from_secs(5))
        .max_output_bytes(128 * 1024);
    for (tag, _) in FIELDS {
        command = command.arg(format!("-{tag}"));
    }
    // The grouped and primary queries both open the same pinned photograph.
    let ((source, file), sidecars) = inputs.split_first()?;
    source.check_file(file).ok()?;
    let (request, descriptor) = command.inherit_handle(file).ok()?;
    let primary = format!("/proc/self/fd/{descriptor}");
    command = request.arg(&primary);
    for (_, file) in sidecars {
        command = command
            .arg_owned_content_file(file.try_clone().ok()?)
            .ok()?;
    }
    // The grouped inspector tags do not have the gallery's primary-dimension
    // semantics. Run its ungrouped query on the RAW alone in this process.
    if with_header {
        command = command
            .arg("-execute")
            .args(RAW_HEADER_ARGUMENTS)
            .arg(primary);
    }
    Some(command)
}

// A damaged sidecar may have its own error object. Accept complete grouped
// replies only, followed by exactly one primary record when requested.
fn parse_replies(
    data: &[u8],
    count: usize,
    with_header: bool,
) -> Option<(Vec<Value>, Option<Value>)> {
    let mut replies = serde_json::Deserializer::from_slice(data).into_iter::<Vec<Value>>();
    let records = replies.next()?.ok()?;
    if records.len() != count || !records.iter().all(Value::is_object) {
        return None;
    }
    let header = if with_header {
        let [record]: [Value; 1] = replies.next()?.ok()?.try_into().ok()?;
        if !record.is_object() {
            return None;
        }
        Some(record)
    } else {
        None
    };
    replies.next().is_none().then_some((records, header))
}

const FIELDS: &[(&str, &str)] = &[
    ("Artist", "Artist"),
    ("Copyright", "Copyright"),
    ("ImageDescription", "Description"),
    ("Orientation", "Orientation"),
    ("ExposureProgram", "Exposure program"),
    ("ObjectName", "Object name"),
    ("Title", "Title"),
    ("Headline", "Headline"),
    ("Caption-Abstract", "Caption"),
    ("Description", "Description"),
    ("By-line", "Byline"),
    ("Creator", "Creator"),
    ("Credit", "Credit"),
    ("Source", "Source"),
    ("CopyrightNotice", "Copyright"),
    ("Rights", "Rights"),
    ("UsageTerms", "Usage terms"),
    ("Keywords", "Keywords"),
    ("Subject", "Subjects"),
    ("HierarchicalSubject", "Keyword paths"),
    ("City", "City"),
    ("Province-State", "Province"),
    ("State", "State"),
    ("Country-PrimaryLocationName", "Country"),
    ("Country", "Country"),
    ("DateCreated", "Date created"),
    ("Rating", "Rating"),
    ("Label", "Label"),
    ("CreatorTool", "Creator tool"),
    ("ModifyDate", "Modified"),
    ("CameraProfile", "Camera profile"),
    ("WhiteBalance", "White balance"),
    ("Temperature", "Temperature"),
    ("Tint", "Tint"),
    ("Exposure2012", "Exposure adjustment"),
];

fn display_value(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Array(a) => a
            .iter()
            .take(48)
            .filter_map(display_value)
            .collect::<Vec<_>>()
            .join(", "),
        _ => return None,
    };
    let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((limit, _)) = text.char_indices().nth(512) {
        text.truncate(limit);
        text.push('…');
    }
    (!text.is_empty()).then_some(text)
}

fn apply_records(records: &[Value], inputs: &[Input], summary: &mut ImageMetadataSummary) {
    let embedded = &records[0];
    apply_camera(embedded, summary);
    let mut groups = Vec::new();
    for namespace in ["EXIF", "IPTC", "XMP"] {
        let fields: Vec<_> = fields(embedded, namespace);
        if !fields.is_empty() {
            groups.push(MetadataGroup {
                title: format!("Embedded {namespace}"),
                fields,
            });
        }
    }
    for ((source, file), record) in inputs.iter().zip(records).skip(1) {
        if record["File:FileType"] != "XMP" || source.check_file(file).is_err() {
            continue;
        }
        let name = source
            .path()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        groups.push(MetadataGroup {
            title: format!("XMP sidecar · {name}"),
            fields: fields(record, "XMP"),
        });
    }
    summary.groups = groups.into();
}

fn fields(record: &Value, namespace: &str) -> Vec<(&'static str, String)> {
    FIELDS
        .iter()
        .filter_map(|&(tag, label)| {
            display_value(&record[format!("{namespace}:{tag}")]).map(|s| (label, s))
        })
        .collect()
}

fn apply_camera(raw: &Value, summary: &mut ImageMetadataSummary) {
    summary.has_exif |= raw
        .as_object()
        .is_some_and(|tags| tags.keys().any(|k| k.starts_with("EXIF:")));
    for (field, key) in [
        (&mut summary.make, "EXIF:Make"),
        (&mut summary.model, "EXIF:Model"),
        (&mut summary.lens_model, "EXIF:LensModel"),
        (&mut summary.date_time, "EXIF:DateTimeOriginal"),
        (&mut summary.software, "EXIF:Software"),
    ] {
        if field.is_none() {
            *field = display_value(&raw[key]);
        }
    }
    summary.date_time = summary
        .date_time
        .take()
        .or_else(|| display_value(&raw["EXIF:CreateDate"]));
    summary.iso = summary
        .iso
        .or_else(|| u32::try_from(raw["EXIF:ISO"].as_u64()?).ok());
    summary.f_number = summary
        .f_number
        .or_else(|| raw["EXIF:FNumber"].as_f64().map(|v| v as f32));
    summary.focal_length = summary
        .focal_length
        .or_else(|| raw["EXIF:FocalLength"].as_f64().map(|v| v as f32));
    if let Some(seconds) = raw["EXIF:ExposureTime"].as_f64().filter(|s| *s > 0.0) {
        summary.exposure_time.get_or_insert_with(|| {
            if seconds <= 0.5 {
                format!("1/{:.0} s", seconds.recip())
            } else {
                format!("{seconds:.2} s")
            }
        });
    }
    summary.gps_latitude = summary.gps_latitude.or_else(|| {
        raw["Composite:GPSLatitude"]
            .as_f64()
            .filter(|v| v.abs() <= 90.)
    });
    summary.gps_longitude = summary.gps_longitude.or_else(|| {
        raw["Composite:GPSLongitude"]
            .as_f64()
            .filter(|v| v.abs() <= 180.)
    });
    summary.gps_altitude = summary
        .gps_altitude
        .or_else(|| raw["Composite:GPSAltitude"].as_f64());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn combined_reply_never_assigns_a_sidecar_record_to_the_raw_header() {
        let good = br#"[{"EXIF:Make":"camera"},{"Error":"bad XMP"}] [{"ImageWidth":100}]"#;
        let (grouped, header) = parse_replies(good, 2, true).unwrap();
        assert_eq!(grouped[1]["Error"], "bad XMP");
        assert_eq!(header.unwrap()["ImageWidth"], 100);
        assert!(parse_replies(good, 2, false).is_none());
        assert!(parse_replies(good, 1, true).is_none());
        assert!(parse_replies(b"[{}]", 1, false).is_some());
        for data in [
            "[{}]",
            "[{}][",
            "[{}][]",
            "[{}][null]",
            "[{}][{},{}]",
            "[{}][{}][]",
            "[{}][{}]junk",
            "[0][{}]",
        ] {
            assert!(parse_replies(data.as_bytes(), 1, true).is_none(), "{data}");
        }
    }

    #[test]
    fn embedded_groups_do_not_overwrite_camera_data_or_each_other() {
        let tags = json!({
            "EXIF:Make":"Lensworks", "EXIF:Model":"Embedded", "EXIF:ExposureTime":0.004,
            "EXIF:ISO":100, "EXIF:Artist":"Photographer", "IPTC:Caption-Abstract":"Original",
            "XMP:Description":"Edited", "XMP:Subject":["Harbor","Blue sky"],
            "Composite:GPSLatitude":-35.12, "Composite:GPSLongitude":139.7
        });
        let mut summary = ImageMetadataSummary {
            model: Some("Decoder".to_owned()),
            ..Default::default()
        };
        apply_records(&[tags], &[], &mut summary);
        assert_eq!(summary.model.as_deref(), Some("Decoder"));
        assert_eq!(summary.exposure_time.as_deref(), Some("1/250 s"));
        assert!(summary.has_gps());
        assert_eq!(summary.groups.len(), 3);
        assert_eq!(summary.groups[1].fields[0].1, "Original");
        assert_eq!(summary.groups[2].fields[0].1, "Edited");
        assert_eq!(summary.groups[2].fields[1].1, "Harbor, Blue sky");
    }

    #[test]
    fn raw_neighbors_reject_links_and_oversized_files_and_check_cancellation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.b.NEF");
        fs::write(&path, b"camera").unwrap();
        let source = FileSource::capture(&path).unwrap();
        symlink(&path, dir.path().join("a.b.xmp")).unwrap();
        File::create(dir.path().join("a.b.NEF.xmp"))
            .unwrap()
            .set_len(XMP_LIMIT + 1)
            .unwrap();
        fs::write(dir.path().join("a.xmp"), b"unrelated").unwrap();
        assert!(sidecars(&source).is_empty());
        let mut summary = ImageMetadataSummary::default();
        assert!(
            enrich_raw_metadata(&path, &source, Some(&AtomicBool::new(true)), &mut summary)
                .is_err()
        );
        fs::write(&path, b"changed camera").unwrap();
        assert!(enrich_raw_metadata(&path, &source, None, &mut summary).is_err());
        assert_eq!(summary, ImageMetadataSummary::default());
    }

    #[test]
    fn sidecar_associations_are_revision_scoped_and_optional() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.DNG");
        fs::write(
            &path,
            include_bytes!("../../../little-clip-core/tests/fixtures/raw/oriented-preview.dng"),
        )
        .unwrap();
        let source = FileSource::capture(&path).unwrap();
        let xml = |rating| {
            format!(
                r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="{rating}"/></rdf:RDF></x:xmpmeta>"#
            )
        };
        let stem = dir.path().join("shot.XMP");
        fs::write(&stem, xml(4)).unwrap();
        fs::write(dir.path().join("shot.DNG.xmp"), xml(2)).unwrap();
        assert_eq!(sidecars(&source).len(), 2);
        if CommandRequest::new("exiftool")
            .args(["-config", "", "-ver"])
            .timeout(Duration::from_secs(3))
            .run()
            .is_err()
        {
            return;
        }
        let mut summary = ImageMetadataSummary::default();
        enrich_raw_metadata(&path, &source, None, &mut summary).unwrap();
        assert_eq!(summary.model.as_deref(), Some("Synthetic DNG"));
        assert!(RawHeaderQuery::missing(&source).is_none());
        let header = little_clip_core::gallery_image::metadata::probe_current(&path).unwrap();
        assert_eq!(header.orientation, 6);
        let ratings = |summary: &ImageMetadataSummary| {
            summary
                .groups
                .iter()
                .flat_map(|g| g.fields.iter())
                .filter(|(key, _)| *key == "Rating")
                .map(|(_, value)| value.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ratings(&summary), ["2", "4"]);
        fs::write(stem, xml(-1)).unwrap();
        enrich_raw_metadata(&path, &source, None, &mut summary).unwrap();
        assert_eq!(ratings(&summary), ["2", "-1"]);
        enrich_embedded_raw_metadata(&path, &source, None, &mut summary).unwrap();
        assert!(ratings(&summary).is_empty());
    }
}
