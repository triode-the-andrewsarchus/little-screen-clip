//! Color parsing and format conversion utilities.
//!
//! Shared optical color data, reference imagery and hex color parsing.

/// Reference photo used in palette experiments and LUT comparisons.
pub const SYNTH_PHOTO_JPEG: &[u8] = include_bytes!("../assets/synth.jpg");

/// CIE 1931 2° standard observer color-matching functions (380..=780 nm, 10 nm step).
pub const CIE_XYZ: [[f64; 3]; 41] = [
    [0.0014, 0.0000, 0.0065], // 380
    [0.0042, 0.0001, 0.0201], // 390
    [0.0143, 0.0004, 0.0679], // 400
    [0.0435, 0.0012, 0.2074], // 410
    [0.1344, 0.0040, 0.6456], // 420
    [0.2839, 0.0116, 1.3856], // 430
    [0.3483, 0.0230, 1.7471], // 440
    [0.3362, 0.0380, 1.7721], // 450
    [0.2908, 0.0600, 1.6692], // 460
    [0.1954, 0.0910, 1.2876], // 470
    [0.0956, 0.1390, 0.8130], // 480
    [0.0320, 0.2080, 0.4652], // 490
    [0.0049, 0.3230, 0.2720], // 500
    [0.0093, 0.5030, 0.1582], // 510
    [0.0633, 0.7100, 0.0782], // 520
    [0.1655, 0.8620, 0.0422], // 530
    [0.2904, 0.9540, 0.0203], // 540
    [0.4334, 0.9950, 0.0087], // 550
    [0.5945, 0.9950, 0.0039], // 560
    [0.7621, 0.9520, 0.0021], // 570
    [0.9163, 0.8700, 0.0017], // 580
    [1.0263, 0.7570, 0.0011], // 590
    [1.0622, 0.6310, 0.0008], // 600
    [1.0026, 0.5030, 0.0003], // 610
    [0.8544, 0.3810, 0.0002], // 620
    [0.6424, 0.2650, 0.0000], // 630
    [0.4479, 0.1750, 0.0000], // 640
    [0.2835, 0.1070, 0.0000], // 650
    [0.1649, 0.0610, 0.0000], // 660
    [0.0874, 0.0320, 0.0000], // 670
    [0.0468, 0.0170, 0.0000], // 680
    [0.0227, 0.0082, 0.0000], // 690
    [0.0114, 0.0041, 0.0000], // 700
    [0.0058, 0.0021, 0.0000], // 710
    [0.0029, 0.0010, 0.0000], // 720
    [0.0014, 0.0005, 0.0000], // 730
    [0.0007, 0.0002, 0.0000], // 740
    [0.0003, 0.0001, 0.0000], // 750
    [0.0002, 0.0001, 0.0000], // 760
    [0.0001, 0.0000, 0.0000], // 770
    [0.0000, 0.0000, 0.0000], // 780
];

/// Convert XYZ (D65) to unclipped, linear sRGB. Values may be outside 0..1.
#[inline]
pub fn xyz_to_raw_linear_rgb([x, y, z]: [f64; 3]) -> [f64; 3] {
    [
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.0570 * z,
    ]
}

/// Parses a hex color string (e.g. `#FFF`, `#1E293B`, `#1E293BFF`) into `(r, g, b, formatted_hex)`.
///
/// The returned hex value is uppercase and omits an input alpha component. Returns `None` when
/// the input does not begin with `#` or has an unsupported length or invalid digit.
///
/// ```
/// use little_clip_core::parse_hex_color;
///
/// assert_eq!(parse_hex_color("#1e293b"), Some((30, 41, 59, "#1E293B".into())));
/// assert_eq!(parse_hex_color("not a color"), None);
/// ```
pub fn parse_hex_color(s: &str) -> Option<(u8, u8, u8, String)> {
    let s = s.trim();
    let hex = s.strip_prefix('#')?;
    let (r, g, b, _) = parse_hex_color_rgba_strict(s)?;
    let rgb = &hex[..hex.len().min(6)];
    Some((r, g, b, format!("#{}", rgb.to_ascii_uppercase())))
}

/// Strictly parses `#RGB`, `#RRGGBB`, or `#RRGGBBAA` into `(r, g, b, a)`.
///
/// Unlike [`parse_hex_color_rgba_or_white`], this function reports malformed input as `None`.
pub fn parse_hex_color_rgba_strict(s: &str) -> Option<(u8, u8, u8, u8)> {
    let s = s.trim();
    let s = s.strip_prefix('#').unwrap_or(s);
    if !s.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    if s.len() == 6 {
        Some((
            u8::from_str_radix(&s[0..2], 16).ok()?,
            u8::from_str_radix(&s[2..4], 16).ok()?,
            u8::from_str_radix(&s[4..6], 16).ok()?,
            255,
        ))
    } else if s.len() == 8 {
        Some((
            u8::from_str_radix(&s[0..2], 16).ok()?,
            u8::from_str_radix(&s[2..4], 16).ok()?,
            u8::from_str_radix(&s[4..6], 16).ok()?,
            u8::from_str_radix(&s[6..8], 16).ok()?,
        ))
    } else if s.len() == 3 {
        Some((
            u8::from_str_radix(&s[0..1].repeat(2), 16).ok()?,
            u8::from_str_radix(&s[1..2].repeat(2), 16).ok()?,
            u8::from_str_radix(&s[2..3].repeat(2), 16).ok()?,
            255,
        ))
    } else {
        None
    }
}

/// Parses a hex color using opaque white when parsing fails.
///
/// Use this only at display-only fallback boundaries. Validation and configuration input should
/// prefer [`parse_hex_color_rgba_strict`] so invalid values remain observable.
pub fn parse_hex_color_rgba_or_white(s: &str) -> (u8, u8, u8, u8) {
    parse_hex_color_rgba_strict(s).unwrap_or((255, 255, 255, 255))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_parsers_require_hex_digits_before_slicing() {
        for input in ["#1é123", "#1é12345", "#1é", "#+a00cc", "##faf"] {
            assert_eq!(parse_hex_color(input), None);
            assert_eq!(parse_hex_color_rgba_strict(input), None);
        }
        assert_eq!(
            parse_hex_color("#ab12fe50"),
            Some((171, 18, 254, "#AB12FE".into()))
        );
        assert_eq!(
            parse_hex_color_rgba_strict("ab12fe50"),
            Some((171, 18, 254, 80))
        );
    }

    #[test]
    fn test_parse_hex_color() {
        assert_eq!(
            parse_hex_color("#ff0000"),
            Some((255, 0, 0, "#FF0000".to_string()))
        );
        assert_eq!(
            parse_hex_color("#0f0"),
            Some((0, 255, 0, "#0F0".to_string()))
        );
        assert_eq!(parse_hex_color("invalid"), None);
        assert_eq!(parse_hex_color("#12345"), None);
    }

    #[test]
    fn test_parse_hex_color_rgba() {
        assert_eq!(
            parse_hex_color_rgba_strict("#FF0000"),
            Some((255, 0, 0, 255))
        );
        assert_eq!(parse_hex_color_rgba_strict("invalid"), None);
        assert_eq!(
            parse_hex_color_rgba_or_white("invalid"),
            (255, 255, 255, 255)
        );
    }
}
