//! Photo adjustments are metadata. Never interpret a saved resource path as
//! permission to open a file or apply an editing recipe to the original.
mod apple;
mod companions;
#[cfg(test)]
mod tests;

use super::{AtomicBool, File, FileSource, Inspection, Report, Row, Visual};
use little_clip_core::kernel_interface::DocumentResources;
use std::{collections::BTreeMap, path::Path};

pub struct Photo {
    pub original: String,
    /// Normalized, upright bounds when the saved coordinate system is understood.
    pub crop: Option<[f32; 4]>,
    pub columns: Vec<String>,
    pub comparison: BTreeMap<String, Vec<String>>,
}

impl Photo {
    pub(super) fn heap_bytes(&self) -> usize {
        self.original.capacity()
            + self
                .columns
                .iter()
                .map(|s| size_of::<String>() + s.capacity())
                .sum::<usize>()
            + self
                .comparison
                .iter()
                .map(|(k, row)| {
                    96 + k.capacity()
                        + row
                            .iter()
                            .map(|s| size_of::<String>() + s.capacity())
                            .sum::<usize>()
                })
                .sum::<usize>()
    }

    fn compare(&mut self, label: String, record: &Record) {
        let column = self.columns.len();
        self.columns.push(label);
        for row in &record.rows {
            let Some(name) = comparable(&row.name) else {
                continue;
            };
            let values = self.comparison.entry(name.into()).or_default();
            values.resize_with(column + 1, String::new);
            let value = &mut values[column];
            if value.is_empty() {
                value.clone_from(&row.value);
            } else if value != &row.value {
                if name == "Keywords" && value.len() + row.value.len() < 512 {
                    value.push_str(", ");
                    value.push_str(&row.value)
                } else {
                    *value = "Multiple values".to_owned();
                }
            }
        }
    }
}

fn comparable(key: &str) -> Option<&'static str> {
    Some(match key {
        "Rating" | "StarRating" => "Rating",
        "Label" | "ColorTag" | "ColorClass" => "Color label",
        "subject" | "Keywords" | "Content_Keywords" | "hierarchicalSubject" => "Keywords",
        "Lens" | "LensModel" | "LensName" => "Lens",
        "CameraModelName" | "Model" => "Camera",
        "FocalLength" => "Focal length",
        "ExposureTime" => "Exposure time",
        "FNumber" | "aperture" => "Aperture",
        "ISOSpeedRatings" | "ISO" => "ISO",
        "Exposure" | "Exposure2012" | "ExposureAdjustment" | "inputExposure" => {
            "Exposure adjustment"
        }
        "Saturation" | "inputSaturation" => "Saturation",
        "Contrast" | "Contrast2012" | "inputContrast" => "Contrast",
        "WhiteBalance" | "WhiteBalanceMode" => "White balance",
        "Temperature" | "WhiteBalanceKelvin" | "inputTemperature" => "Temperature",
        "Tint" | "WhiteBalanceTint" => "Tint",
        "Crop" | "CropRect" | "Crop bounds" => "Crop",
        "CropAngle" | "straightenAngle" | "Rotation" => "Rotation",
        "DateTimeOriginal" | "CreateDate" => "Captured",
        _ => return None,
    })
}

#[derive(Default)]
struct Record {
    rows: Vec<Row>,
    bytes: usize,
    limited: bool,
    crop: Option<[f32; 4]>,
}

impl Record {
    fn push(&mut self, key: &str, value: &str, source: &str) {
        let value = value.trim();
        if value.is_empty() {
            return;
        }
        if self.rows.len() >= 2048
            || self.bytes >= 1 << 20
            || key.len() > 256
            || source.len() > 1024
        {
            self.limited = true;
            return;
        }
        let value = if value.len() > 4096 {
            self.limited = true;
            format!(
                "{}… ({} bytes)",
                &value[..value.floor_char_boundary(200)],
                value.len()
            )
        } else {
            value.to_owned()
        };
        self.bytes += key.len() + value.len() + source.len();
        self.rows.push(Row {
            name: key.to_owned(),
            value,
            detail: source.to_owned(),
            span: None,
        });
    }

    fn number(&self, key: &str) -> Option<f32> {
        let mut values = self.rows.iter().filter(|r| {
            r.name == key && r.detail == "http://ns.adobe.com/camera-raw-settings/1.0/"
        });
        let value = values.next()?.value.parse().ok()?;
        values.next().is_none().then_some(value)
    }

    fn set_crop(&mut self, edges: [f32; 4], source: &str) {
        let [x, y, right, bottom] = edges;
        if x < right && y < bottom && edges.iter().all(|v| (0.0..=1.0).contains(v)) {
            self.crop = Some(edges);
            self.push(
                "Crop bounds",
                &format!(
                    "{:.1}%, {:.1}% to {:.1}%, {:.1}%",
                    x * 100.,
                    y * 100.,
                    right * 100.,
                    bottom * 100.
                ),
                source,
            );
        }
    }

    fn adobe_crop(&mut self) -> Option<()> {
        if self
            .rows
            .iter()
            .any(|r| r.name == "HasCrop" && matches!(r.value.as_str(), "False" | "false" | "0"))
            || self
                .rows
                .iter()
                .any(|r| r.name == "CropAngle" && r.value.parse::<f32>() != Ok(0.))
        {
            return None;
        }
        let edges = [
            self.number("CropLeft")?,
            self.number("CropTop")?,
            self.number("CropRight")?,
            self.number("CropBottom")?,
        ];
        self.set_crop(edges, "Camera Raw · normalized");
        Some(())
    }
}

fn xml(data: &[u8], ext: &str) -> Result<Record, String> {
    // Camera software can leave a legacy control character in the xpacket
    // encoding marker. It is outside the RDF document, never metadata.
    let utf8;
    let data = if let Some((encoding, n)) = encoding_rs::Encoding::for_bom(data) {
        utf8 = encoding
            .decode_without_bom_handling_and_without_replacement(&data[n..])
            .ok_or("Invalid sidecar text encoding")?;
        utf8.as_bytes()
    } else {
        data
    };
    let mut content = data.trim_ascii_start();
    if ext == "xmp"
        && content.starts_with(b"<?xpacket ")
        && let Some(n) = content[..content.len().min(1024)]
            .windows(2)
            .position(|p| p == b"?>")
    {
        content = &content[n + 2..];
    }
    let doc = crate::xml(content)?;
    let mut record = Record::default();
    if ext == "xmp" {
        xmp(&doc, &mut record)?;
        record.adobe_crop();
    } else {
        for n in doc.descendants().filter(|n| n.has_tag_name("E")) {
            if let (Some(k), Some(v)) = (n.attribute("K"), n.attribute("V")) {
                let parent = n.parent_element().map_or("", |p| p.tag_name().name());
                record.push(k, v, parent);
            }
        }
    }
    Ok(record)
}

fn xmp(doc: &roxmltree::Document<'_>, record: &mut Record) -> Result<(), String> {
    const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
    if !doc.descendants().any(|n| n.has_tag_name((RDF, "RDF"))) {
        return Err("Expected an XMP RDF packet".into());
    }
    for node in doc.descendants().filter(|n| n.is_element()) {
        for attr in node.attributes() {
            if let Some(ns) = attr
                .namespace()
                .filter(|ns| *ns != RDF && !ns.contains("XML/1998"))
            {
                record.push(attr.name(), attr.value(), ns);
            }
        }
        if let Some(text) = node.text().filter(|v| !v.trim().is_empty())
            && let Some(property) = node
                .ancestors()
                .find(|n| n.is_element() && n.tag_name().namespace() != Some(RDF))
        {
            let tag = property.tag_name();
            record.push(tag.name(), text, tag.namespace().unwrap_or_default());
        }
    }
    Ok(())
}

fn parse(data: &[u8], ext: &str) -> Result<Record, String> {
    let mut record = if ext == "aae" {
        apple::parse(data)?
    } else {
        xml(data, ext)?
    };
    if record.rows.is_empty() {
        return Err("No readable photo settings".into());
    }
    record.rows.sort_by_key(|r| match comparable(&r.name) {
        Some("Rating" | "Color label" | "Exposure adjustment" | "Crop") => 0,
        Some(_) => 1,
        None => 2,
    });
    Ok(record)
}

pub fn resource_directory<'a>(path: &'a Path, ext: &str) -> Option<&'a Path> {
    let dir = path.parent()?;
    if ext == "cos"
        && dir
            .file_name()?
            .to_str()?
            .strip_prefix("Settings")
            .is_some_and(|v| v.bytes().all(|b| b.is_ascii_digit()))
        && let Some(capture) = dir.parent().filter(|d| d.ends_with("CaptureOne"))
    {
        return capture.parent();
    }
    Some(dir)
}

pub(super) fn read(
    file: &mut File,
    ext: &str,
    source: &FileSource,
    root: Option<&DocumentResources>,
    cancel: &AtomicBool,
) -> Result<Inspection, String> {
    let record = parse(&super::bytes(file, 8 << 20)?, ext)?;
    let mut report = Report::new(match ext {
        "aae" => "Apple Photos",
        "cos" => "Capture One",
        _ => "XMP",
    });
    report.limited = record.limited;
    let mut photo = Photo {
        original: "Standalone sidecar".into(),
        crop: record.crop,
        columns: vec![],
        comparison: BTreeMap::new(),
    };
    photo.compare(report.title.clone(), &record);
    let image = if let Some(root) = root {
        companions::associate(source, ext, root, &mut photo, cancel)?
    } else {
        None
    };
    report.summary = format!(
        "{} · {} · {}",
        report.title,
        super::counted(record.rows.len() as u64, "field"),
        photo.original
    );
    report.rows = record.rows;
    report.text_bytes = record.bytes;
    report.visual = Visual::Photo(Box::new(photo));
    Ok(Inspection { report, image })
}
