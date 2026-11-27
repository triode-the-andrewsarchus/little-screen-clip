use std::io::{Read, Seek};

pub(super) fn validated(lat: f64, lon: f64) -> Option<[f64; 2]> {
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some([lat, lon])
}

fn signed_degrees(
    [degrees, minutes, seconds]: [f64; 3],
    reference: &[u8],
    positive: u8,
    negative: u8,
) -> Option<f64> {
    if !degrees.is_finite() || !(0.0..60.0).contains(&minutes) || !(0.0..60.0).contains(&seconds) {
        return None;
    }
    let value = degrees + minutes / 60.0 + seconds / 3600.0;
    match reference {
        [direction] if *direction == positive => Some(value),
        [direction] if *direction == negative => Some(-value),
        _ => None,
    }
}

pub(super) fn exif_bytes(bytes: Vec<u8>) -> Option<[f64; 2]> {
    exif(&exif::Reader::new().read_raw(bytes).ok()?)
}

pub(super) fn exif(data: &exif::Exif) -> Option<[f64; 2]> {
    use exif::{In, Tag, Value};
    let axis = |tag, reference_tag, positive, negative| {
        let Value::Rational(parts) = &data.get_field(tag, In::PRIMARY)?.value else {
            return None;
        };
        let &[deg, min, sec] = parts.as_slice() else {
            return None;
        };
        let Value::Ascii(reference) = &data.get_field(reference_tag, In::PRIMARY)?.value else {
            return None;
        };
        signed_degrees(
            [deg, min, sec].map(|part| part.to_f64()),
            reference.first()?,
            positive,
            negative,
        )
    };
    validated(
        axis(Tag::GPSLatitude, Tag::GPSLatitudeRef, b'N', b'S')?,
        axis(Tag::GPSLongitude, Tag::GPSLongitudeRef, b'E', b'W')?,
    )
}

pub(super) fn tiff<R: Read + Seek>(decoder: &mut tiff::decoder::Decoder<R>) -> Option<[f64; 2]> {
    use tiff::{decoder::ifd::Value, tags::Tag};
    let pointer = decoder
        .find_tag(Tag::GpsDirectory)
        .ok()??
        .into_ifd_pointer()
        .ok()?;
    let directory = decoder.read_directory(pointer).ok()?;
    let mut tags = decoder.read_directory_tags(&directory);
    let mut axis = |tag, reference_tag, positive, negative| {
        let Value::List(parts) = tags.find_tag(Tag::Unknown(tag)).ok()?? else {
            return None;
        };
        let parts = <[Value; 3]>::try_from(parts).ok()?;
        let [
            Value::Rational(dn, dd),
            Value::Rational(mn, md),
            Value::Rational(sn, sd),
        ] = parts
        else {
            return None;
        };
        let reference = tags
            .find_tag(Tag::Unknown(reference_tag))
            .ok()??
            .into_string()
            .ok()?;
        let ratio = |n, d| f64::from(n) / f64::from(d);
        signed_degrees(
            [ratio(dn, dd), ratio(mn, md), ratio(sn, sd)],
            reference.as_bytes(),
            positive,
            negative,
        )
    };
    validated(axis(2, 1, b'N', b'S')?, axis(4, 3, b'E', b'W')?)
}

pub(super) fn heif(handle: &libheif_rs::ImageHandle) -> Option<[f64; 2]> {
    let mut ids = [0; 1];
    if handle.metadata_block_ids(&mut ids, b"Exif") == 0
        || handle.metadata_size(ids[0]) > 256 * 1024
    {
        return None;
    }
    let mut bytes = handle.metadata(ids[0]).ok()?;
    // HEIF stores an offset to the TIFF header, relative to the end of the offset field.
    let offset = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let header = 4usize.checked_add(offset)?;
    if header >= bytes.len() {
        return None;
    }
    bytes.drain(..header);
    exif_bytes(bytes)
}
