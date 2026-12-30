use super::{ColorType, Header, Layout, XPM, XPM2};
use std::{borrow::Cow, collections::HashMap};

struct Rows<'a> {
    data: &'a [u8],
    plain: bool,
}

impl<'a> Rows<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        if data.starts_with(XPM2) {
            let line = data.iter().position(|&ch| ch == b'\n')?;
            Some(Self {
                data: &data[line + 1..],
                plain: true,
            })
        } else {
            data.strip_prefix(XPM)?;
            let brace = data.iter().position(|&ch| ch == b'{')?;
            Some(Self {
                data: &data[brace + 1..],
                plain: false,
            })
        }
    }

    fn next(&mut self, limit: usize) -> Option<Cow<'a, [u8]>> {
        if self.plain {
            let mut lines = self.data.splitn(2, |&ch| ch == b'\n');
            let line = lines.next()?;
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            self.data = lines.next().unwrap_or_default();
            return (line.len() <= limit).then_some(Cow::Borrowed(line));
        }
        let mut data = super::start(self.data).strip_prefix(b"\"")?;
        let mut value = Cow::Borrowed(&data[..0]);
        loop {
            let n = data.iter().position(|ch| matches!(ch, b'"' | b'\\'))?;
            if value.len() + n > limit {
                return None;
            }
            if value.is_empty() {
                value = Cow::Borrowed(&data[..n]);
            } else {
                value.to_mut().extend_from_slice(&data[..n]);
            }
            if data[n] == b'"' {
                let rest = super::start(&data[n + 1..]);
                self.data = rest.strip_prefix(b",").unwrap_or(rest);
                return Some(value);
            }
            value.to_mut().push(*data.get(n + 1)?);
            data = &data[n + 2..];
        }
    }
}

pub(super) fn header(data: &[u8]) -> Option<Header> {
    let line = Rows::new(data)?.next(4096)?;
    let mut words = std::str::from_utf8(&line).ok()?.split_ascii_whitespace();
    let width = words.next()?.parse().ok()?;
    let height = words.next()?.parse().ok()?;
    let colors = words.next()?.parse().ok()?;
    let cpp = words.next()?.parse().ok()?;
    if !(1..=65536).contains(&colors) || !(1..=32).contains(&cpp) {
        return None;
    }
    Some(Header {
        width,
        height,
        color: ColorType::Rgba8,
        layout: Layout::Pixmap { colors, cpp },
    })
}

fn channel(hex: &str) -> Option<u8> {
    if !(1..=4).contains(&hex.len()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    let max = (1u32 << (4 * hex.len())) - 1;
    Some(((value * 255 + max / 2) / max) as u8)
}

fn rgb([r, g, b]: [&str; 3]) -> Option<[u8; 4]> {
    Some([channel(r)?, channel(g)?, channel(b)?, 255])
}

fn color(spec: &str) -> Option<[u8; 4]> {
    if spec.eq_ignore_ascii_case("none") {
        return Some([0; 4]);
    }
    if let Some(hex) = spec.strip_prefix('#') {
        if !hex.is_ascii() || !hex.len().is_multiple_of(3) {
            return None;
        }
        let n = hex.len() / 3;
        return rgb([&hex[..n], &hex[n..2 * n], &hex[2 * n..]]);
    }
    if let Some(raw) = spec.strip_prefix("rgb:") {
        let mut c = raw.split('/');
        let channels = [c.next()?, c.next()?, c.next()?];
        return if c.next().is_none() {
            rgb(channels)
        } else {
            None
        };
    }
    if !spec.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let c = graphviz_pure_core::resolve_color(spec)?;
    Some([c.r, c.g, c.b, c.a])
}

// Entries can specify several alternatives and a symbolic label. Prefer full
// color, then grayscale, then monochrome. Spaces in X11 names are optional.
fn palette_value(data: &[u8]) -> Option<[u8; 4]> {
    let mut choices: [String; 4] = Default::default();
    let mut key: Option<usize> = None;
    for word in std::str::from_utf8(data).ok()?.split_ascii_whitespace() {
        key = match word {
            "c" => Some(0),
            "g" => Some(1),
            "g4" => Some(2),
            "m" => Some(3),
            "s" => None,
            _ => {
                if let Some(index) = key {
                    choices[index].push_str(word);
                }
                continue;
            }
        };
    }
    choices.iter().find_map(|s| color(s))
}

pub(super) fn decode(
    data: &[u8],
    width: usize,
    colors: usize,
    cpp: usize,
    buf: &mut [u8],
) -> Option<()> {
    let mut rows = Rows::new(data)?;
    rows.next(4096)?;
    let mut palette = HashMap::with_capacity(colors);
    for _ in 0..colors {
        let row = rows.next(4096)?;
        let (key, spec) = row.split_at_checked(cpp)?;
        let value = palette_value(spec)?;
        if palette.insert(key.to_vec(), value).is_some() {
            return None;
        }
    }
    for row in buf.chunks_exact_mut(width * 4) {
        let source = rows.next(width * cpp)?;
        if source.len() != width * cpp {
            return None;
        }
        for (pixel, key) in row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(source.chunks_exact(cpp))
        {
            pixel.copy_from_slice(palette.get(key)?);
        }
    }
    Some(())
}
