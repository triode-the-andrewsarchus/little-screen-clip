//! Only request optional columns this user enabled, especially for free text
//! and patient data. Don't derive an age or identifier from other fields.
use super::*;
use clip_file_formats::inspection::medical::{DicomColumn as Tag, Geometry, dicom_inventory};

const FIELDS: &[(Field, Tag)] = &[
    (Field::Modality, Tag::MODALITY),
    (Field::Thickness, Tag::THICKNESS),
    (Field::ScannerMaker, Tag::MAKER),
    (Field::ScannerModel, Tag::MODEL),
    (Field::MagnetStrength, Tag::FIELD_STRENGTH),
    (Field::Kvp, Tag::KVP),
    (Field::TubeCurrent, Tag::TUBE_CURRENT),
    (Field::PatientId, Tag::PATIENT_ID),
    (Field::PatientSex, Tag::SEX),
    (Field::PatientAge, Tag::AGE),
    (Field::StudyDate, Tag::STUDY_DATE),
    (Field::StudyTime, Tag::STUDY_TIME),
    (Field::StudyDescription, Tag::STUDY),
    (Field::SeriesDescription, Tag::SERIES),
    (Field::BodyPart, Tag::BODY_PART),
    (Field::Contrast, Tag::CONTRAST),
];

pub(super) fn read(
    file: &File,
    root: Option<&DocumentResources>,
    token: &AtomicBool,
    choices: &Choices,
    out: &mut Summary,
) -> Result<Geometry, String> {
    let tags: Vec<_> = FIELDS
        .iter()
        .filter_map(|&(field, tag)| {
            (!field.opt_in() || choices.enabled(Category::Medical, field)).then_some(tag)
        })
        .collect();
    let info = dicom_inventory(file, root, token, &tags)?;
    for &(field, tag) in FIELDS {
        if let Some(v) = info.get(tag) {
            cell(out, field, v);
        }
    }
    Ok(info.geometry)
}

fn cell(out: &mut Summary, field: Field, v: &str) {
    let units = match field {
        Field::Thickness => "mm",
        Field::MagnetStrength => "T",
        Field::Kvp => "kV",
        Field::TubeCurrent => "mA",
        _ => return descriptive(out, field, v),
    };
    if let Ok(n) = v.parse::<f64>()
        && n >= 0.0
    {
        out.measurement(field, n, format!("{n} {units}"));
    }
}

fn descriptive(out: &mut Summary, field: Field, v: &str) {
    match field {
        Field::PatientAge => age(out, v),
        Field::StudyDate => {
            if let Ok(date) = chrono::NaiveDate::parse_from_str(v, "%Y%m%d") {
                out.recorded(field, &date.to_string());
            }
        }
        Field::StudyTime => {
            if let Some(time) = time(v) {
                out.text(field, time);
            }
        }
        Field::Contrast => match v.to_ascii_uppercase().as_str() {
            "NO" | "NONE" => out.flag(field, false),
            "UNKNOWN" | "N/A" => {}
            _ => out.flag(field, true),
        },
        _ => out.text(field, v),
    }
}

// DICOM AS stores a count plus its precision. Use mean Gregorian lengths
// only for ordering unlike units. Keep the original unit on screen.
fn age(out: &mut Summary, v: &str) {
    if v.len() != 4 || !v.is_ascii() {
        return;
    }
    let (count, unit) = v.split_at(3);
    if !count.bytes().all(|c| c.is_ascii_digit()) {
        return;
    }
    let Ok(n) = count.parse::<u16>() else {
        return;
    };
    let (days, label) = match unit {
        "D" => (1.0, "d"),
        "W" => (7.0, "wk"),
        "M" => (365.2425 / 12.0, "mo"),
        "Y" => (365.2425, "yr"),
        _ => return,
    };
    out.measurement(
        Field::PatientAge,
        days * f64::from(n),
        format!("{n} {label}"),
    );
}

// TM permits omitted minutes/seconds and a fractional part only after
// seconds. Padded components sort lexically without inventing a zone.
fn time(v: &str) -> Option<String> {
    let (clock, frac) = v.split_once('.').unwrap_or((v, ""));
    if !matches!(clock.len(), 2 | 4 | 6) || !clock.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if v.contains('.')
        && (clock.len() != 6
            || !(1..=6).contains(&frac.len())
            || !frac.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    let mut text = String::new();
    for (pair, max) in clock.as_bytes().as_chunks::<2>().0.iter().zip([23, 59, 60]) {
        let component = std::str::from_utf8(pair).ok()?;
        if component.parse::<u8>().ok()? > max {
            return None;
        }
        if !text.is_empty() {
            text.push(':');
        }
        text.push_str(component);
    }
    text.push_str(&v[clock.len()..]);
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_age_units_and_time_precision() {
        let mut a = Summary::default();
        let mut b = Summary::default();
        age(&mut a, "018M");
        age(&mut b, "002Y");
        assert_eq!(a.cell(Field::PatientAge), "18 mo");
        assert_eq!(b.cell(Field::PatientAge), "2 yr");
        assert!(a.value(Field::PatientAge) < b.value(Field::PatientAge));
        assert_eq!(time("03").as_deref(), Some("03"));
        assert_eq!(time("0305").as_deref(), Some("03:05"));
        assert_eq!(time("030506.001").as_deref(), Some("03:05:06.001"));
        for bad in ["2400", "0461", "11.3", "032045.", "190318.1234567", "01é"] {
            assert_eq!(time(bad), None);
        }
    }
}
