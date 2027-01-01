//! Walk serialized objects in place. Do not interpret plug-in blobs, synthesize
//! music or follow object references back into the graph.
use super::super::Visual;
use super::*;

#[derive(Default)]
struct Object {
    name: String,
    start: Option<f64>,
    length: Option<f64>,
    value: Option<f64>,
}
#[derive(Clone, Copy, Default)]
struct Context {
    lane: Option<usize>,
    timeline: bool,
    depth: u8,
}

struct Walker<'a> {
    report: Option<&'a mut Report>,
    cancel: &'a AtomicBool,
    remaining: usize,
    tracks: usize,
    clips: usize,
    positioned: usize,
}

pub(super) fn counts(mut input: &[u8], cancel: &AtomicBool) -> Option<(usize, usize)> {
    let mut walker = Walker::new(None, cancel);
    walker.object(&mut input, Context::default()).ok()?;
    (walker.tracks > 0).then_some((walker.tracks, walker.clips))
}

pub(super) fn append(report: &mut Report, mut input: &[u8], cancel: &AtomicBool) {
    let mut walker = Walker::new(Some(report), cancel);
    let status = walker.object(&mut input, Context::default());
    let Walker {
        tracks,
        clips,
        positioned,
        ..
    } = walker;
    if tracks == 0 {
        report.limited = true;
        return;
    }
    if positioned > 0 {
        report.visual = Visual::Timeline {
            unit: "project time",
        };
    }
    report.summary =
        format!("{tracks} tracks · {clips} arrangement clips · {positioned} positioned");
    if let Err(reason) = status {
        report.limited = true;
        report.summary += &format!(" · Partial · {reason}");
    } else if positioned != clips {
        report.limited = true;
        report.summary += " · Some clip times unavailable";
    }
}

impl<'a> Walker<'a> {
    fn new(report: Option<&'a mut Report>, cancel: &'a AtomicBool) -> Self {
        Self {
            report,
            cancel,
            remaining: 1_000_000,
            tracks: 0,
            clips: 0,
            positioned: 0,
        }
    }
    fn charge(&mut self) -> ResultField<()> {
        if self.cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("Cancelled");
        }
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or("Object budget reached")?;
        Ok(())
    }

    fn object(&mut self, input: &mut &[u8], mut ctx: Context) -> ResultField<Object> {
        self.charge()?;
        if ctx.depth >= 64 {
            return Err("Nesting limit");
        }
        ctx.depth += 1;
        let class = word(input)?;
        let mut obj = Object::default();
        if class == 1 {
            word(input)?;
            return Ok(obj);
        }
        if class == 3 {
            return Err("Unexpected end of object list");
        }
        if class == 144 {
            ctx.lane = Some(self.tracks);
            self.tracks += 1;
            ctx.timeline = false;
        }
        let clip = ctx.timeline && matches!(class, 71 | 208 | 238 | 252);
        if clip {
            ctx.timeline = false;
        }
        loop {
            let field = word(input)?;
            if field == 0 {
                break;
            }
            self.charge()?;
            let mut child = ctx;
            if class == 144 {
                child.timeline = field == 349;
            }
            self.property(input, field, &mut obj, child)?;
        }
        self.record(class, ctx, clip, &obj);
        Ok(obj)
    }

    fn record(&mut self, class: u32, ctx: Context, clip: bool, obj: &Object) {
        if class == 144
            && let Some(report) = self.report.as_deref_mut()
        {
            report.row(
                format!("Track {}", ctx.lane.unwrap_or(0) + 1),
                &obj.name,
                "Arranger track",
            );
        } else if clip && let Some(lane) = ctx.lane {
            self.clip(obj, lane);
        }
    }
    fn clip(&mut self, obj: &Object, lane: usize) {
        self.clips += 1;
        let Some(report) = self.report.as_deref_mut() else {
            return;
        };
        let name = if obj.name.is_empty() {
            "Clip"
        } else {
            &obj.name
        };
        let timing = obj
            .start
            .zip(obj.length)
            .filter(|(s, d)| s.is_finite() && d.is_finite() && *d > 0.);
        let detail = timing.map_or_else(
            || "Time unavailable".into(),
            |(s, d)| format!("Start {s} · Length {d} · native project time"),
        );
        if report.row(name, format!("Track {}", lane + 1), detail)
            && let Some((s, d)) = timing
        {
            report.span(lane, s, s + d);
            self.positioned += usize::from(report.rows.last().is_some_and(|r| r.span.is_some()));
        }
    }

    fn property(
        &mut self,
        input: &mut &[u8],
        key: u32,
        obj: &mut Object,
        ctx: Context,
    ) -> ResultField<()> {
        let ty = take(input, 1)?[0];
        let n = match ty {
            0x08 => {
                let bytes = text(input)?;
                if bytes.len() <= 4096
                    && let Some(report) = self.report.as_deref_mut()
                {
                    let value = String::from_utf8_lossy(bytes);
                    match key {
                        68 | 347 | 374 | 646 | 651 | 656 => obj.name = value.into_owned(),
                        25 => {
                            report.media_reference(&value);
                            report.row("Media", &*value, "Local path");
                        }
                        _ => {}
                    }
                }
                return Ok(());
            }
            0x09 => {
                let child = self.object(input, ctx)?;
                if matches!(key, 380 | 381) {
                    obj.start = obj.start.or(child.start);
                    obj.length = obj.length.or(child.length);
                }
                child.value
            }
            0x03 => Some(word(input)? as i32 as f64),
            0x04 | 0x07 => {
                let bits =
                    u64::from_be_bytes(take(input, 8)?.try_into().map_err(|_| "Invalid number")?);
                Some(if ty == 4 {
                    bits as i64 as f64
                } else {
                    f64::from_bits(bits)
                })
            }
            0x06 => Some(f32::from_bits(word(input)?) as f64),
            _ => return self.other(input, ty, ctx),
        };
        match key {
            380 | 687 => obj.start = n.or(obj.start),
            38 | 149 | 381 => obj.length = n.or(obj.length),
            31..=34 | 36 | 39..=42 => obj.value = n,
            _ => {}
        }
        Ok(())
    }

    fn map(&mut self, input: &mut &[u8], ctx: Context) -> ResultField<()> {
        loop {
            match take(input, 1)?[0] {
                0 => break,
                1 => {
                    text(input)?;
                    self.object(input, ctx)?;
                }
                _ => return Err("Unsupported map entry"),
            }
        }
        Ok(())
    }
    fn other(&mut self, input: &mut &[u8], ty: u8, ctx: Context) -> ResultField<()> {
        match ty {
            0x12 => {
                while !input.starts_with(&3_u32.to_be_bytes()) {
                    self.object(input, ctx)?;
                }
                take(input, 4)?;
            }
            0x14 => self.map(input, ctx)?,
            0x1a => {
                self.object(input, ctx)?;
                text(input)?;
            }
            0x19 => {
                for _ in 0..word(input)? {
                    self.charge()?;
                    text(input)?;
                }
            }
            _ => skip_data(input, ty)?,
        }
        Ok(())
    }
}

fn skip_data(input: &mut &[u8], ty: u8) -> ResultField<()> {
    let width: usize = match ty {
        0x0d | 0x11 => 1,
        0x0e => 2,
        0x0f | 0x17 => 4,
        0x10 | 0x18 => 8,
        _ => {
            take(input, fixed_width(ty)?)?;
            return Ok(());
        }
    };
    let len = width
        .checked_mul(word(input)? as usize)
        .ok_or("Array too long")?;
    take(input, len)?;
    Ok(())
}

#[test]
fn object_stream_distinguishes_arrangement_from_launcher_slots() {
    let mut data = Vec::new();
    let word = |dst: &mut Vec<u8>, v: u32| dst.extend(v.to_be_bytes());
    word(&mut data, 144);
    word(&mut data, 347);
    data.push(8);
    word(&mut data, 5);
    data.extend(b"Voice");
    for id in [350, 349] {
        word(&mut data, id);
        data.push(18);
        word(&mut data, 252);
        for (key, value) in [(380, 2_f64), (381, 4.)] {
            word(&mut data, key);
            if key == 380 {
                data.push(9); // Nested position object, without a scalar fallback.
                word(&mut data, 42);
                word(&mut data, 687);
            }
            data.push(7);
            data.extend(value.to_be_bytes());
            if key == 380 {
                word(&mut data, 0);
            }
        }
        word(&mut data, 0);
        word(&mut data, 3);
    }
    word(&mut data, 0);
    assert_eq!(counts(&data, &false.into()), Some((1, 1)));
    let mut report = Report::default();
    append(&mut report, &data, &AtomicBool::new(false));
    assert_eq!(report.rows.len(), 2);
    let span = report.rows[0].span.unwrap();
    assert_eq!((span.start, span.end), (2., 6.));
    assert_eq!(report.rows[1].value, "Voice");
    assert!(!report.limited);
    data.pop();
    append(&mut report, &data, &AtomicBool::new(false));
    assert!(report.limited);
}
