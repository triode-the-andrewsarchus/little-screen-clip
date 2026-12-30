//! Binary and text DXF share their group codes. Normalize the wire values once
//! so insertion transforms, unsupported entities and drawing limits stay identical.
const SIGNATURE: &[u8] = b"AutoCAD Binary DXF\r\n\x1a\0";

pub(super) fn decode(bytes: &[u8]) -> Result<String, String> {
    let mut data = bytes
        .strip_prefix(SIGNATURE)
        .ok_or("Bad binary DXF signature")?;
    // A DXF starts with group zero (SECTION). Before R13, group codes
    // were single bytes with 0xff escaping a following 16-bit code.
    let legacy = match data {
        [0, 0, ..] => false,
        [0, ..] => true,
        _ => return Err("Expected a binary DXF section".into()),
    };
    let mut text = String::new();
    loop {
        let code = if legacy && data.first() != Some(&255) {
            u16::from(take::<1>(&mut data)?[0])
        } else {
            if legacy {
                take::<1>(&mut data)?;
            }
            u16::from_le_bytes(take(&mut data)?)
        };
        let value = value(code, &mut data)?;
        if text.len() + value.len() + 8 > super::MAX_INPUT {
            return Err("Expanded DXF exceeds 32 MiB".into());
        }
        text.push_str(&code.to_string());
        text.push('\n');
        text.push_str(&value);
        text.push('\n');
        if code == 0 && value == "EOF" {
            return Ok(text);
        }
    }
}

fn take<const N: usize>(data: &mut &[u8]) -> Result<[u8; N], String> {
    let (head, tail) = data.split_first_chunk().ok_or("Truncated binary DXF")?;
    *data = tail;
    Ok(*head)
}

fn value(code: u16, data: &mut &[u8]) -> Result<String, String> {
    Ok(match code {
        10..=59 | 110..=149 | 210..=239 | 460..=469 | 1010..=1059 => {
            format!("{:e}", f64::from_le_bytes(take(data)?))
        }
        60..=79 | 170..=179 | 270..=289 | 370..=389 | 400..=409 | 1060..=1070 => {
            i16::from_le_bytes(take(data)?).to_string()
        }
        90..=99 | 420..=429 | 440..=459 | 1071 => i32::from_le_bytes(take(data)?).to_string(),
        160..=169 => i64::from_le_bytes(take(data)?).to_string(),
        290..=299 => take::<1>(data)?[0].to_string(),
        310..=319 | 1004 => {
            // Opaque preview and application chunks are never displayed.
            let length = usize::from(take::<1>(data)?[0]);
            *data = data.get(length..).ok_or("Truncated DXF chunk")?;
            String::new()
        }
        0..=1071 => {
            let end = data
                .iter()
                .take(1 << 20)
                .position(|&b| b == 0)
                .ok_or("Bad DXF string")?;
            let field = String::from_utf8_lossy(&data[..end]).replace(['\n', '\r'], " ");
            *data = &data[end + 1..];
            field
        }
        _ => return Err("Unknown binary DXF group code".into()),
    })
}
