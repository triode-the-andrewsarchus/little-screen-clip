//! Time one pass, independent of loop policy. No frames are rendered.
use super::*;
use serde_json::Value;

pub(super) fn timing(out: &mut Summary, frames: u64, seconds: f64) {
    if frames == 0 {
        return;
    }
    out.number(Field::Frames, frames);
    if seconds > 0. && seconds.is_finite() && seconds < 1e12 {
        out.number(Field::Duration, (seconds * 1000.).round() as u64);
        let fps = frames as f64 / seconds;
        out.measurement(Field::Fps, fps, format!("{fps:.2} fps"));
    }
}

pub(super) fn plays(out: &mut Summary, n: u32) {
    if n == 0 {
        out.amount(Field::LoopCount, u64::MAX, "Infinite".into())
    } else {
        out.number(Field::LoopCount, n)
    }
}

pub(super) fn gif(bytes: &[u8], out: &mut Summary) {
    let mut opts = gif::DecodeOptions::new();
    opts.skip_frame_decoding(true);
    let Ok(mut reader) = opts.read_info(bytes) else {
        return;
    };
    let mut delay = 0u64;
    let mut alpha = false;
    for n in 0..=16384 {
        match reader.next_frame_info() {
            Ok(Some(frame)) => {
                delay += u64::from(frame.delay);
                alpha |= frame.transparent.is_some();
            }
            Ok(None) => {
                out.flag(Field::Alpha, alpha);
                timing(out, n, delay as f64 / 100.);
                if n > 1 {
                    plays(
                        out,
                        match reader.repeat() {
                            gif::Repeat::Infinite => 0,
                            gif::Repeat::Finite(n) => u32::from(n) + 1,
                        },
                    )
                }
                break;
            }
            Err(_) => break,
        }
    }
}

pub(super) fn lottie(file: &File, out: &mut Summary) -> Result<(u32, u32), String> {
    use little_clip_core::animation::lottie;
    let (_, raw) = lottie::section(file.try_clone().map_err(|e| e.to_string())?, 0)?;
    // Avoid materializing the full tree for large compositions.
    #[derive(serde::Deserialize)]
    struct Timeline {
        w: u32,
        h: u32,
        ip: Option<f64>,
        op: Option<f64>,
        fr: Option<f64>,
    }
    let t: Timeline = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    if let (Some(start), Some(end), Some(rate)) = (t.ip, t.op, t.fr)
        && rate > 0.
        && end > start
    {
        timing(out, (end - start).ceil() as u64, (end - start) / rate);
    }
    if raw.len() <= 2 << 20
        && let Ok(tree) = serde_json::from_slice::<Value>(&raw)
    {
        if let Some(layers) = tree["layers"].as_array() {
            out.number(Field::Layers, layers.len())
        }
        out.number(Field::Keyframes, keyframes(&tree));
    }
    Ok((t.w, t.h))
}

fn keyframes(value: &Value) -> usize {
    match value {
        Value::Array(a) => a.iter().map(keyframes).sum(),
        Value::Object(o) => {
            let count = o.get("k").and_then(Value::as_array).map_or(0, |a| {
                a.iter()
                    .filter(|v| v.get("t").is_some_and(Value::is_number))
                    .count()
            });
            count + o.values().map(keyframes).sum::<usize>()
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gif_counts_frames_and_finite_repeats_without_decoding_pixels() {
        let mut data = Vec::new();
        {
            let mut encoder =
                gif::Encoder::new(&mut data, 1, 1, &[0, 0, 0, 255, 255, 255]).unwrap();
            encoder.set_repeat(gif::Repeat::Finite(2)).unwrap();
            for delay in [10, 30] {
                encoder
                    .write_frame(&gif::Frame {
                        delay,
                        width: 1,
                        height: 1,
                        transparent: Some(0),
                        buffer: vec![0].into(),
                        ..Default::default()
                    })
                    .unwrap();
            }
        }
        let mut out = Summary::default();
        gif(&data, &mut out);
        assert_eq!(out.cell(Field::Frames), "2");
        assert_eq!(out.cell(Field::LoopCount), "3");
        assert_eq!(out.cell(Field::Duration), "400 ms");
        assert_eq!(out.cell(Field::Fps), "5.00 fps");
        assert_eq!(out.cell(Field::Alpha), "Yes");
    }
    #[test]
    fn counts_keyframe_records_not_coordinates() {
        let tree = serde_json::json!({"layers":[{"ks":{"p":{"k":[{"t":1,"s":[5,2]},{"t":2}]},"s":{"k":[1,2,3]}}}]});
        assert_eq!(keyframes(&tree), 2);
    }
}
