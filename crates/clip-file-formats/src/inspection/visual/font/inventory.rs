//! Face metadata for sorting without an atlas, outline conversion or a font installation.
use super::*;

#[derive(Default)]
pub struct FontInfo {
    pub family: String,
    pub style: String,
    pub post_script: String,
    pub foundry: String,
    pub version: String,
    pub weight: Option<usize>,
    pub glyphs: Option<usize>,
    pub faces: Option<usize>,
    pub height: Option<usize>,
}

pub fn font_info(data: &[u8], ext: &str, token: &AtomicBool) -> Result<FontInfo> {
    check(token)?;
    let (data, ext) = expanded(data, ext, token)?;
    match ext {
        "fnt" | "fon" | "pfm" => windows::info(&data, ext),
        "psf" | "psfu" => psf::info(&data),
        "pcf" => pcf::info(&data),
        "bdf" | "sfd" | "pfa" | "pfb" | "afm" => Ok(text_header(&data)),
        _ => Err("Unknown font header".into()),
    }
}

// Only read the cleartext declarations. PostScript bodies and glyph programs
// are never interpreted. SFD and AFM have analogous key/value headers.
fn text_header(data: &[u8]) -> FontInfo {
    let mut info = FontInfo::default();
    for raw in data.split(|&b| b == b'\n').take(4096) {
        let line = String::from_utf8_lossy(raw.trim_ascii());
        if matches!(&*line, "currentfile eexec" | "eexec") {
            break;
        }
        let Some((key, rest)) = line.trim_start_matches('/').split_once(char::is_whitespace) else {
            continue;
        };
        let value = rest.trim_start();
        let value = if let Some(field) = value.strip_prefix('(') {
            field.split(')').next().unwrap_or_default()
        } else {
            value
                .trim_matches('"')
                .trim_start_matches('/')
                .trim_end_matches(" def")
        };
        info.property(key.trim_end_matches(':'), value);
        if info.glyphs.is_some() {
            break;
        }
    }
    info
}

impl FontInfo {
    pub(super) fn property(&mut self, key: &str, value: &str) {
        match key {
            "FAMILY_NAME" | "FamilyName" => self.family = value.to_owned(),
            "FontName" => {
                if self.family.is_empty() {
                    self.family = value.to_owned()
                }
                self.post_script = value.to_owned();
            }
            "FONT" if self.family.is_empty() => self.family = value.to_owned(),
            "FOUNDRY" | "Foundry" => self.foundry = value.to_owned(),
            "Version" | "version" | "FONT_VERSION" => self.version = value.to_owned(),
            "WEIGHT_NAME" | "Weight" => self.weight = weight(value),
            "SLANT" => {
                self.style = match value {
                    "R" => "Regular",
                    "I" => "Italic",
                    "O" => "Oblique",
                    _ => value,
                }
                .into()
            }
            "ItalicAngle" => {
                if let Ok(angle) = value.parse::<f64>() {
                    self.style = if angle == 0. { "Regular" } else { "Italic" }.into()
                }
            }
            "PIXEL_SIZE" | "FONTBOUNDINGBOX" => {
                self.height = value
                    .split_whitespace()
                    .nth(usize::from(key == "FONTBOUNDINGBOX"))
                    .and_then(|n| n.parse().ok())
            }
            "CHARS" | "StartCharMetrics" | "BeginChars" => {
                self.glyphs = value.split_whitespace().last().and_then(|s| s.parse().ok())
            }
            _ => {}
        }
    }
}

fn weight(value: &str) -> Option<usize> {
    // Put named weights in the same sort order as the numeric OpenType ones.
    Some(match value.to_ascii_lowercase().as_str() {
        "thin" => 100,
        "extralight" | "ultralight" => 200,
        "light" => 300,
        "regular" | "normal" | "book" | "roman" => 400,
        "medium" => 500,
        "demi" | "semibold" | "demibold" => 600,
        "bold" => 700,
        "extrabold" | "ultrabold" => 800,
        "black" | "heavy" => 900,
        _ => value.parse().ok()?,
    })
}
