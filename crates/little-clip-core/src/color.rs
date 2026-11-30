//! Color parsing and format conversion utilities.
//!
//! Provides consolidated `#RGB`, `#RRGGBB`, and `#RRGGBBAA` hex color parsing.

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
