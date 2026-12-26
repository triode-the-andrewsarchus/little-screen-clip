//! Camera calibration hints from an already guarded image snapshot.

use std::io::Cursor;

/// Read the recorded 35 mm equivalent focal length when the camera supplied it.
pub fn focal_length_35mm(bytes: &[u8], raw: bool) -> Option<f64> {
    if raw {
        return super::open_sensor(bytes)
            .ok()?
            .metadata()
            .exposure
            .focal_length_35mm
            .map(f64::from)
            .filter(|v| (5. ..=2000.).contains(v));
    }
    let metadata = exif::Reader::new()
        .read_from_container(&mut Cursor::new(bytes))
        .ok()?;
    metadata
        .get_field(exif::Tag::FocalLengthIn35mmFilm, exif::In::PRIMARY)?
        .value
        .get_uint(0)
        .map(f64::from)
        .filter(|v| (5. ..=2000.).contains(v))
}
