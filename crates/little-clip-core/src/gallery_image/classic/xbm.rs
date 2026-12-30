use super::{ColorType, Header, Layout};

fn number(text: &str) -> Option<u32> {
    let text = text.trim_end_matches(['U', 'u', 'L', 'l']);
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return u32::from_str_radix(hex, 16).ok();
    }
    u32::from_str_radix(text, if text.starts_with('0') { 8 } else { 10 }).ok()
}

pub(super) fn header(data: &[u8]) -> Option<Header> {
    if !data.starts_with(b"#") {
        return None;
    }
    let brace = data.iter().position(|&b| b == b'{')?;
    let declaration = std::str::from_utf8(&data[..brace]).ok()?;
    let mut width = None;
    let mut height = None;
    for line in declaration.lines() {
        let Some(line) = line.trim_start().strip_prefix('#') else {
            continue;
        };
        let mut words = line.split_ascii_whitespace();
        if words.next() != Some("define") {
            continue;
        }
        let key = words.next()?;
        if key.ends_with("_width") {
            width = number(words.next()?);
        }
        if key.ends_with("_height") {
            height = number(words.next()?);
        }
    }
    let (ty, _) = declaration.rsplit_once("_bits")?;
    let word = ty.split_ascii_whitespace().rev().nth(1)? == "short";
    Some(Header {
        width: width?,
        height: height?,
        color: ColorType::L8,
        layout: Layout::Bitmap { word },
    })
}

pub(super) fn decode(data: &[u8], width: usize, word: bool, buf: &mut [u8]) -> Option<()> {
    let brace = data.iter().position(|&b| b == b'{')?;
    let mut input = &data[brace + 1..];
    let bits = if word { 16 } else { 8 };
    for row in buf.chunks_exact_mut(width) {
        for chunk in row.chunks_mut(bits) {
            input = super::start(input);
            let n = input
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric())
                .count();
            let value = number(std::str::from_utf8(&input[..n]).ok()?)?;
            if value >= 1 << bits {
                return None;
            }
            for (shift, pixel) in chunk.iter_mut().enumerate() {
                *pixel = if value & (1 << shift) != 0 { 0 } else { 255 };
            }
            input = super::start(&input[n..]);
            if let Some(next) = input.strip_prefix(b",") {
                input = next;
            } else if !input.starts_with(b"}") {
                return None;
            }
        }
    }
    super::start(input).starts_with(b"}").then_some(())
}
