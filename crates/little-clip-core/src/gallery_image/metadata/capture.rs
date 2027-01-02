//! Only scalar capture settings are carried over from the RAW probe. Never put
//! preview data, source paths or arbitrary XML in the gallery metadata cache.
use exif::{In, Tag, Value};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Cursor};

#[derive(Serialize, Deserialize, Default)]
#[serde(transparent)]
pub struct Capture(BTreeMap<String, String>);

impl Capture {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        let value = self.get(name)?;
        let v = if let Some((n, d)) = value.split_once('/') {
            n.trim().parse::<f64>().ok()? / d.trim().parse::<f64>().ok()?
        } else {
            value.parse().ok()?
        };
        v.is_finite().then_some(v)
    }

    fn store(&mut self, tag: &str, raw: &str) {
        let s = raw.trim_matches(['\0', '"']).trim();
        if !s.is_empty() && s.len() <= 1024 {
            self.0.insert(tag.to_owned(), s.to_owned());
        }
    }

    pub(super) fn raw(v: &serde_json::Value) -> Self {
        let mut tags = Self::default();
        for arg in super::RAW_HEADER_ARGUMENTS
            .iter()
            .skip_while(|a| **a != "-Make")
        {
            let key = arg.rsplit(':').next().unwrap().trim_start_matches('-');
            match &v[key] {
                serde_json::Value::Number(n) => tags.store(key, &n.to_string()),
                serde_json::Value::String(s) => tags.store(key, s),
                _ => {}
            }
        }
        tags
    }

    /// Read capture fields and embedded XMP only. External resources, including
    /// sidecars and links in an XML packet, are never dereferenced.
    pub fn embedded(&mut self, bytes: &[u8]) {
        if bytes.starts_with(&[0x76, 0x2f, 0x31, 0x01]) {
            self.exr(bytes);
            return;
        }
        if bytes.starts_with(b"#?RADIANCE") || bytes.starts_with(b"#?RGBE") {
            for line in bytes
                .split(|&x| x == b'\n')
                .take(128)
                .take_while(|v| !v.is_empty())
            {
                if let Ok(s) = std::str::from_utf8(line)
                    && let Some((key, v)) = s.split_once('=')
                {
                    self.lighting(key, v)
                }
            }
            return;
        }
        if let Ok(data) = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)) {
            self.exif(&data);
        }
        if let Some(packet) = xmp_packet(bytes) {
            self.xmp(packet)
        }
    }

    fn exif(&mut self, data: &exif::Exif) {
        let field = |tag| data.get_field(tag, In::PRIMARY);
        for (key, tag) in [
            ("Make", Tag::Make),
            ("Model", Tag::Model),
            ("LensModel", Tag::LensModel),
            ("DateTimeOriginal", Tag::DateTimeOriginal),
            ("DateTime", Tag::DateTime),
            ("Copyright", Tag::Copyright),
            ("Artist", Tag::Artist),
            ("Software", Tag::Software),
            ("ExposureProgram", Tag::ExposureProgram),
            ("MeteringMode", Tag::MeteringMode),
            ("WhiteBalance", Tag::WhiteBalance),
            ("ColorSpace", Tag::ColorSpace),
        ] {
            if let Some(f) = field(tag)
                && match &f.value {
                    Value::Ascii(list) => list.len() == 1 && list[0].len() <= 1024,
                    Value::Short(v) => v.len() == 1,
                    _ => false,
                }
            {
                self.store(key, &f.display_value().to_string());
            }
        }
        let integer = |tag| field(tag)?.value.get_uint(0);
        for (key, tag) in [
            ("ISO", Tag::PhotographicSensitivity),
            ("FocalLengthIn35mmFormat", Tag::FocalLengthIn35mmFilm),
            ("Flash", Tag::Flash),
            ("BitsPerSample", Tag::BitsPerSample),
            ("SamplesPerPixel", Tag::SamplesPerPixel),
            ("ResolutionUnit", Tag::ResolutionUnit),
            ("Rating", Tag(exif::Context::Tiff, 0x4746)),
        ] {
            if let Some(n) = integer(tag) {
                self.store(key, &n.to_string())
            }
        }
        for (key, tag) in [
            ("FocalLength", Tag::FocalLength),
            ("FNumber", Tag::FNumber),
            ("ExposureTime", Tag::ExposureTime),
            ("ExposureCompensation", Tag::ExposureBiasValue),
            ("SubjectDistance", Tag::SubjectDistance),
            ("GPSAltitude", Tag::GPSAltitude),
            ("XResolution", Tag::XResolution),
            ("YResolution", Tag::YResolution),
        ] {
            let Some(mut n) = field(tag).and_then(|f| rational(&f.value)) else {
                continue;
            };
            if tag == Tag::GPSAltitude && integer(Tag::GPSAltitudeRef) == Some(1) {
                n = -n
            }
            self.store(key, &n.to_string());
        }
    }

    fn xmp(&mut self, xml: &str) {
        let Ok(doc) = roxmltree::Document::parse_with_options(
            xml,
            roxmltree::ParsingOptions {
                nodes_limit: 8192,
                ..Default::default()
            },
        ) else {
            return;
        };
        for node in doc.descendants().filter(|n| n.is_element()) {
            for a in node.attributes() {
                self.property(a.name(), a.value())
            }
            if let Some(value) = node.text() {
                self.property(node.tag_name().name(), value)
            }
        }
    }
    fn lighting(&mut self, key: &str, value: &str) {
        match key.trim().to_ascii_lowercase().as_str() {
            "colortemperature" | "temperature" => self.store("ColorTemperature", value),
            "maxluminance" | "peakluminance" => self.store("Luminance", value),
            "illuminance" | "averageilluminance" => self.store("Illuminance", value),
            "lightazimuth" | "sunazimuth" => self.store("LightAzimuth", value),
            "lightelevation" | "sunelevation" => self.store("LightElevation", value),
            "dynamicrange" => self.store("DynamicRange", value),
            "projection" | "projectiontype" => self.store("ProjectionType", value),
            _ => {}
        }
    }

    fn exr(&mut self, data: &[u8]) {
        use exr::meta::{
            MetaData,
            attribute::{AttributeValue as A, EnvironmentMap, SampleType},
        };
        let Ok(meta) = MetaData::read_from_buffered(data, false) else {
            return;
        };
        let Some(first) = meta.headers.first() else {
            return;
        };
        self.store("Parts", &meta.headers.len().to_string());
        self.store("Compression", &format!("{:?}", first.compression));
        let mut depth = 0;
        let mut count = 0;
        let mut names = Vec::new();
        let mut alpha = false;
        for h in &meta.headers {
            for c in &h.channels.list {
                count += 1;
                let name = c.name.to_string();
                alpha |= matches!(name.rsplit('.').next(), Some("A" | "Alpha"));
                if names.len() < 24 {
                    names.push(name)
                }
                depth = depth.max(if c.sample_type == SampleType::F16 {
                    16
                } else {
                    32
                });
            }
        }
        self.store("ChannelNames", &names.join(", "));
        self.store("SamplesPerPixel", &count.to_string());
        self.store("BitsPerSample", &depth.to_string());
        self.store("Alpha", if alpha { "Yes" } else { "No" });
        let attrs = &first.own_attributes;
        if let Some(map) = attrs.environment_map {
            self.store(
                "ProjectionType",
                match map {
                    EnvironmentMap::Cube => "Cube map",
                    EnvironmentMap::LatitudeLongitude => "Equirectangular",
                },
            )
        }
        if let Some(n) = attrs.white_luminance {
            self.store("WhiteLuminance", &n.to_string())
        }
        for (k, v) in attrs.other.iter().chain(&first.shared_attributes.other) {
            let value = match v {
                A::F32(n) => n.to_string(),
                A::F64(n) => n.to_string(),
                A::I32(n) => n.to_string(),
                A::Text(s) => s.to_string(),
                _ => continue,
            };
            self.property(&k.to_string(), &value)
        }
    }

    fn property(&mut self, key: &str, value: &str) {
        match key {
            "Rating" | "Label" | "City" | "State" | "Country" | "Copyright" | "Artist"
            | "LensModel" | "Make" | "Model" | "DateTimeOriginal" | "ExposureTime" | "FNumber"
            | "FocalLength" | "WhiteBalance" | "ISO" | "ColorTemperature" | "ColorSpace"
            | "SourceExposure" | "Luminance" | "LightDirection" | "WhiteLuminance"
            | "NormalMapFormat" | "Tileable" | "TextureType" | "ChannelPacking" => {
                self.store(key, value)
            }
            "ExposureBiasValue" => self.store("ExposureCompensation", value),
            "FocalLengthIn35mmFilm" => self.store("FocalLengthIn35mmFormat", value),
            _ => self.lighting(key, value),
        }
    }
}

fn xmp_packet(bytes: &[u8]) -> Option<&str> {
    let start = memchr::memmem::find(bytes, b"<x:xmpmeta")?;
    let end = b"</x:xmpmeta>";
    let len = memchr::memmem::find(&bytes[start..], end)? + end.len();
    std::str::from_utf8(&bytes[start..start + len]).ok()
}

fn rational(value: &Value) -> Option<f64> {
    let v = match value {
        Value::Rational(rs) => rs.first()?.to_f64(),
        Value::SRational(rs) => rs.first()?.to_f64(),
        _ => return None,
    };
    v.is_finite().then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_capture_fields_survive_the_primary_query() {
        let mut t = Capture::raw(
            &serde_json::json!({"SourceFile":"untrusted","ISO":160,"GPSAltitude":-42.3,"PreviewImage":"binary","GPSLatitude":0}),
        );
        assert!(t.get("SourceFile").is_none() && t.get("PreviewImage").is_none());
        assert_eq!(t.number("GPSAltitude"), Some(-42.3));
        t.embedded(br#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:ex="urn:test"><ex:a ex:Label="Blue" ex:Rating="3" ex:ExposureTime="1/500" ex:FNumber="1/0"/></x:xmpmeta>"#);
        assert_eq!(t.get("Label"), Some("Blue"));
        assert_eq!(t.number("ExposureTime"), Some(0.002));
        assert_eq!(t.number("ISO"), Some(160.));
        assert_eq!(t.number("FNumber"), None);
    }

    #[test]
    fn exr_channel_information_is_available_without_a_pixel_payload() {
        let rgba = image::DynamicImage::new_rgba32f(4, 4);
        let mut buffer = Cursor::new(Vec::new());
        rgba.write_to(&mut buffer, image::ImageFormat::OpenExr)
            .unwrap();
        let mut capture = Capture::default();
        let bytes = buffer.into_inner();
        capture.embedded(&bytes[..bytes.len() - 8]);
        assert_eq!(capture.number("Parts"), Some(1.));
        assert_eq!(capture.number("SamplesPerPixel"), Some(4.));
        assert_eq!(capture.get("Alpha"), Some("Yes"));
        assert!(capture.get("ChannelNames").unwrap().contains('R'));
    }

    #[test]
    fn custom_exr_attributes_share_the_embedded_property_allowlist() {
        use exr::prelude::*;
        let mut attrs = LayerAttributes::named("Lighting");
        for (key, value) in [
            ("Tileable", "Yes"),
            ("NormalMapFormat", "OpenGL"),
            ("State", "Region"),
            ("Country", "Country"),
            ("PrivateAttachment", "discard"),
        ] {
            attrs
                .other
                .insert(Text::from(key), AttributeValue::Text(Text::from(value)));
        }
        attrs
            .other
            .insert(Text::from("Luminance"), AttributeValue::F32(255.5));
        attrs
            .other
            .insert(Text::from("SunElevation"), AttributeValue::F32(45.));
        attrs.white_luminance = Some(210.);
        let layer = Layer::new(
            (2, 2),
            attrs,
            Encoding::SMALL_FAST_LOSSLESS,
            SpecificChannels::rgb(|_| (0_f32, 0_f32, 0_f32)),
        );
        let mut data = Cursor::new(Vec::new());
        Image::from_layer(layer)
            .write()
            .to_buffered(&mut data)
            .unwrap();
        let mut capture = Capture::default();
        capture.embedded(data.get_ref());
        assert_eq!(capture.get("Tileable"), Some("Yes"));
        assert_eq!(capture.get("NormalMapFormat"), Some("OpenGL"));
        assert_eq!(capture.number("Luminance"), Some(255.5));
        assert_eq!(capture.number("WhiteLuminance"), Some(210.));
        assert_eq!(capture.number("LightElevation"), Some(45.));
        assert_eq!(capture.get("State"), Some("Region"));
        assert_eq!(capture.get("Country"), Some("Country"));
        assert_eq!(capture.get("PrivateAttachment"), None);
    }

    #[test]
    fn scene_units_are_never_assumed_from_an_exposure_multiplier() {
        let mut t = Capture::default();
        t.embedded(b"#?RADIANCE\nEXPOSURE=2\nSUNAZIMUTH=-45\nILLUMINANCE=300\n\n");
        assert_eq!(t.number("LightAzimuth"), Some(-45.));
        assert_eq!(t.number("Illuminance"), Some(300.));
        assert_eq!(t.number("DynamicRange"), None);
    }
}
