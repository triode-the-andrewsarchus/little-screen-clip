//! FITS cards and XISF image properties, in comparable units.
use super::*;
use clip_file_formats::inspection::Report;
use std::collections::HashMap;

pub(super) fn fields(report: &Report, out: &mut Summary) {
    let mut values = HashMap::new();
    for r in &report.rows {
        let v = r.value.trim().trim_matches('\'').trim();
        if !v.is_empty() && v != "Binary data" {
            values.entry(r.name.as_str()).or_insert(v);
        }
    }
    let h = Header(values);
    for (field, keys) in [
        (Field::Target, ["Observation:Object:Name", "OBJECT"]),
        (Field::Filter, ["Instrument:Filter:Name", "FILTER"]),
        (Field::Instrument, ["Instrument:Camera:Name", "INSTRUME"]),
        (Field::Telescope, ["Instrument:Telescope:Name", "TELESCOP"]),
    ] {
        if let Some(v) = h.get(&keys) {
            out.text(field, v);
        }
    }
    if let Some(time) = h.get(&["Observation:Time:Start", "DATE-OBS"]) {
        out.recorded(Field::Captured, time);
    }
    h.sensor(out);
    h.position(out);
    h.optics(out);
}

struct Header<'a>(HashMap<&'a str, &'a str>);

impl<'a> Header<'a> {
    fn get(&self, keys: &[&str]) -> Option<&'a str> {
        keys.iter().find_map(|k| self.0.get(k).copied())
    }
    fn number(&self, keys: &[&str]) -> Option<f64> {
        self.get(keys)?
            .replace(['d', 'D'], "E")
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
    }
    fn count(&self, keys: &[&str]) -> Option<u32> {
        self.get(keys)?.parse::<u32>().ok().filter(|n| *n > 0)
    }

    fn sensor(&self, out: &mut Summary) {
        for (key, v, unit) in [
            (
                Field::Exposure,
                self.number(&[
                    "EXPTIME",
                    "EXPOSURE",
                    "Instrument:ExposureTime",
                    "ExposureTime",
                ]),
                " s",
            ),
            (
                Field::Integration,
                self.number(&["TOTEXP", "TEXPTIME", "EXPTOT", "Instrument:ExposureTime"]),
                " s",
            ),
            (Field::CameraGain, self.number(&["GAIN"]), ""),
            (
                Field::ElectronGain,
                self.number(&["EGAIN", "Instrument:Camera:Gain"]),
                " e⁻/ADU",
            ),
            (Field::CameraOffset, self.number(&["OFFSET"]), ""),
            (
                Field::SensorTemp,
                self.number(&["Instrument:Sensor:Temperature", "CCD-TEMP", "SENSOR-T"]),
                " °C",
            ),
        ] {
            if let Some(value) = v {
                out.measurement(key, value, format!("{value}{unit}"));
            }
        }
        if let Some(n) = self.count(&["STACKCNT", "NCOMBINE", "NEXP"]) {
            out.number(Field::StackCount, n);
        }
        if let (Some(x), Some(y)) = (
            self.count(&["Instrument:Camera:XBinning", "XBINNING"]),
            self.count(&["Instrument:Camera:YBinning", "YBINNING"]),
        ) {
            out.amount(
                Field::Binning,
                u64::from(x) * u64::from(y),
                format!("{x} × {y}"),
            );
        }
    }

    fn optics(&self, out: &mut Summary) {
        let focal = self.number(&["FOCALLEN", "FOCALLNG"]).or_else(|| {
            self.number(&["Instrument:Telescope:FocalLength"])
                .map(|n| n * 1000.)
        });
        if let Some(mm) = focal.filter(|n| *n > 0.) {
            out.measurement(Field::Focal, mm, format!("{mm:.1} mm"));
        }
        let ratio = self
            .number(&["FOCRATIO", "F-RATIO", "FNUMBER"])
            .or_else(|| {
                let aperture = self.number(&["APTDIA"]).or_else(|| {
                    self.number(&["Instrument:Telescope:Aperture"])
                        .map(|n| n * 1000.)
                })?;
                (aperture > 0.).then_some(focal? / aperture)
            });
        if let Some(n) = ratio.filter(|n| *n > 0.) {
            out.measurement(Field::FNumber, n, format!("f/{n:.2}"));
        }
    }

    fn position(&self, out: &mut Summary) {
        let axes = self.axes();
        let ra = self.coordinate(true).or_else(|| axes?.0);
        let dec = self.coordinate(false).or_else(|| axes?.1);
        for (key, value) in [(Field::RightAscension, ra), (Field::Declination, dec)] {
            if let Some(d) = value.filter(|v| valid_angle(*v, key == Field::RightAscension)) {
                out.measurement(key, d, format!("{d:.6}°"));
            }
        }
        let scale = self.pixel_scale();
        let wcs = axes.is_some_and(|(x, y)| {
            x.is_some_and(|n| valid_angle(n, true)) && y.is_some_and(|n| valid_angle(n, false))
        }) && scale.is_some()
            && self.number(&["CRPIX1"]).is_some()
            && self.number(&["CRPIX2"]).is_some();
        out.flag(Field::Wcs, wcs);
        if let Some(n) = self
            .number(&["PIXSCALE", "SECPIX"])
            .or(scale)
            .filter(|n| *n > 0.)
        {
            out.measurement(Field::PixelScale, n, format!("{n:.4}″/px"));
        }
    }

    fn coordinate(&self, ra: bool) -> Option<f64> {
        let keys = if ra {
            [
                "Observation:Center:RA",
                "RA",
                "OBJCTRA",
                "Observation:Object:RA",
            ]
        } else {
            [
                "Observation:Center:Dec",
                "DEC",
                "OBJCTDEC",
                "Observation:Object:Dec",
            ]
        };
        let v = self.get(&keys)?;
        if v.parse::<f64>().is_ok() {
            return self.number(&keys);
        }
        sexagesimal(v, ra)
    }

    fn axes(&self) -> Option<(Option<f64>, Option<f64>)> {
        let x = self.get(&["CTYPE1"])?;
        let y = self.get(&["CTYPE2"])?;
        let coords = (self.number(&["CRVAL1"]), self.number(&["CRVAL2"]));
        if !self.degrees() {
            return None;
        }
        if x.starts_with("RA--") && y.starts_with("DEC-") {
            Some(coords)
        } else if y.starts_with("RA--") && x.starts_with("DEC-") {
            Some((coords.1, coords.0))
        } else {
            None
        }
    }
    fn degrees(&self) -> bool {
        ["CUNIT1", "CUNIT2"]
            .iter()
            .all(|k| self.get(&[k]).is_none_or(|s| s.eq_ignore_ascii_case("deg")))
    }

    /// Area-equivalent arcseconds per pixel at the reference point.
    fn pixel_scale(&self) -> Option<f64> {
        self.axes()?;
        let determinant = if ["CD1_1", "CD1_2", "CD2_1", "CD2_2"]
            .iter()
            .any(|k| self.0.contains_key(*k))
        {
            self.determinant("CD", 0.)
        } else {
            self.number(&["CDELT1"])? * self.number(&["CDELT2"])? * self.determinant("PC", 1.)
        };
        let value = determinant.abs().sqrt() * 3600.;
        (value > 0. && value.is_finite()).then_some(value)
    }

    fn determinant(&self, prefix: &str, identity: f64) -> f64 {
        let n =
            |k: &str, fallback: f64| self.number(&[&format!("{prefix}{k}")]).unwrap_or(fallback);
        n("1_1", identity) * n("2_2", identity) - n("1_2", 0.) * n("2_1", 0.)
    }
}

fn valid_angle(d: f64, ra: bool) -> bool {
    if ra {
        (0.0..=360.).contains(&d)
    } else {
        (-90.0..=90.).contains(&d)
    }
}

fn sexagesimal(v: &str, ra: bool) -> Option<f64> {
    let mut pieces = v.split([':', ' ']).filter(|s| !s.is_empty());
    let mut part = || pieces.next()?.parse::<f64>().ok();
    let first = part()?;
    let minutes = part()?;
    let seconds = part()?;
    if pieces.next().is_some() || !(0.0..60.).contains(&minutes) || !(0.0..60.).contains(&seconds) {
        return None;
    }
    let angle = (first.abs() + minutes / 60. + seconds / 3600.).copysign(first);
    Some(if ra { angle * 15. } else { angle })
}
