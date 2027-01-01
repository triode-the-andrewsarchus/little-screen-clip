//! Skip compressed cels. Bound both the number of seeks and bytes per read.
use std::{
    fs::File,
    os::unix::fs::FileExt,
    sync::atomic::{AtomicBool, Ordering},
};

pub struct Inventory {
    pub width: u32,
    pub height: u32,
    pub frames: u16,
    pub duration_ms: Option<u64>,
    pub layers: Option<u32>,
}

fn word(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

pub fn inventory(file: &File, cancel: &AtomicBool) -> Result<Inventory, String> {
    let mut header = [0; 128];
    file.read_exact_at(&mut header, 0)
        .map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let frames = word(&header, 6);
    if !super::recognizes(&header) || frames == 0 {
        return Err("Invalid Aseprite header".into());
    }
    let mut info = Inventory {
        width: word(&header, 8).into(),
        height: word(&header, 10).into(),
        frames,
        duration_ms: None,
        layers: None,
    };
    let mut at = 128;
    let mut total = 0;
    for i in 0..frames.min(4096) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Sprite inventory cancelled".into());
        }
        let mut frame = [0; 16];
        file.read_exact_at(&mut frame, at)
            .map_err(|e| e.to_string())?;
        let len = u32::from_le_bytes(frame[..4].try_into().unwrap());
        let end = at + u64::from(len);
        if len < 16 || end > size || word(&frame, 4) != 0xf1fa {
            return Err("Invalid Aseprite frame".into());
        }
        if i == 0 {
            info.layers = layers(file, at + 16, end, cancel)
        }
        total += u64::from(word(&frame, 8));
        at = end;
    }
    info.duration_ms = (frames <= 4096).then_some(total);
    Ok(info)
}

fn layers(file: &File, mut at: u64, end: u64, cancel: &AtomicBool) -> Option<u32> {
    let mut layers = 0;
    for _ in 0..8192 {
        if at == end {
            return Some(layers);
        }
        if at + 6 > end || cancel.load(Ordering::Relaxed) {
            return None;
        }
        let mut h = [0; 6];
        file.read_exact_at(&mut h, at).ok()?;
        let n = u32::from_le_bytes(h[..4].try_into().ok()?);
        if n < 6 {
            return None;
        }
        if word(&h, 4) == 0x2004 {
            layers += 1
        }
        at += u64::from(n)
    }
    None
}

#[test]
fn skip_cels_but_require_complete_frame_headers() {
    use std::io::Write;
    let mut file = tempfile::tempfile().unwrap();
    let mut header = [0; 128];
    header[4..12].copy_from_slice(&[0xe0, 0xa5, 8, 0, 48, 0, 32, 0]);
    file.write_all(&header).unwrap();
    for _ in 0..8 {
        file.write_all(&[
            22, 0, 0, 0, 0xfa, 0xf1, 1, 0, 110, 0, 0, 0, 1, 0, 0, 0, 6, 0, 0, 0, 4, 0x20,
        ])
        .unwrap()
    }
    let info = inventory(&file, &false.into()).unwrap();
    assert_eq!(
        (info.width, info.height, info.layers, info.duration_ms),
        (48, 32, Some(1), Some(880))
    );
    file.set_len(128 + 22 * 8 - 1).unwrap();
    assert!(inventory(&file, &false.into()).is_err());
}
