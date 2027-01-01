use super::*;

/// Saved motion dimensions before reading keyframes. End sites are excluded.
pub struct MotionHeader {
    pub joints: usize,
    pub frames: usize,
    pub channels: usize,
    pub fps: f32,
}

/// Parse a BVH hierarchy and motion header from a bounded prefix.
/// The declared frame count is independent of the sampled pose data.
///
/// # Errors
/// Returns an error if the prefix ends inside the header or the rig is invalid.
pub fn motion_header(bytes: &[u8]) -> Result<MotionHeader> {
    let (rig, input) = hierarchy(bytes)?;
    Ok(MotionHeader {
        joints: input.joints,
        frames: rig.frames,
        channels: rig.width,
        fps: rig.fps,
    })
}

fn hierarchy(bytes: &[u8]) -> Result<(Rig, Tokens<'_>)> {
    if bytes.len() > MAX_BYTES {
        return Err("BVH source exceeds 32 MiB".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "BVH requires UTF-8 text")?;
    let mut input = Tokens {
        parts: text.trim_start_matches('\u{feff}').split_ascii_whitespace(),
        joints: 0,
    };
    input.expect("HIERARCHY")?;
    let mut rig = Rig::default();
    while input.parts.clone().next() == Some("ROOT") {
        input.expect("ROOT")?;
        input.joint(&mut rig, None, 0, false)?;
    }
    input.header(&mut rig)?;
    Ok((rig, input))
}

pub(in super::super) fn motion(bytes: &[u8], token: &AtomicBool) -> Result<Geometry> {
    let (mut rig, mut input) = hierarchy(bytes)?;
    input.frames(&mut rig, token)?;
    let mut geometry = Geometry::default();
    geometry.details.add(
        "Motion",
        format!(
            "{} frames · {:.3} fps · {:.2} s",
            rig.frames,
            rig.fps,
            rig.frames as f32 / rig.fps
        ),
    );
    geometry.details.add(
        "Hierarchy",
        format!(
            "{} joints and end sites · {} channels",
            rig.joints.len(),
            rig.width
        ),
    );
    rig.geometry(geometry)
}

struct Tokens<'a> {
    parts: std::str::SplitAsciiWhitespace<'a>,
    joints: usize,
}
impl<'a> Tokens<'a> {
    fn next(&mut self) -> Result<&'a str> {
        self.parts
            .next()
            .ok_or_else(|| "Unexpected end of BVH".to_string())
    }
    fn expect(&mut self, label: &str) -> Result<()> {
        if self.next()? != label {
            return Err(format!("Expected {label} in BVH data"));
        }
        Ok(())
    }
    fn count(&mut self) -> Result<usize> {
        self.next()?
            .parse()
            .map_err(|_| "Expected unsigned BVH count".into())
    }
    fn value(&mut self) -> Result<f32> {
        number(self.next()?)
    }

    fn header(&mut self, rig: &mut Rig) -> Result<()> {
        self.expect("MOTION")?;
        self.expect("Frames:")?;
        rig.frames = self.count()?;
        self.expect("Frame")?;
        self.expect("Time:")?;
        let dt = self.value()?;
        let count = rig
            .width
            .checked_mul(rig.frames)
            .ok_or("Invalid BVH dimensions")?;
        if !(1..=4_000_000).contains(&count) || !(0.00001..=3600.).contains(&dt) {
            return Err("Invalid or excessive BVH motion stream".into());
        }
        rig.fps = 1. / dt;
        Ok(())
    }

    fn frames(&mut self, rig: &mut Rig, token: &AtomicBool) -> Result<()> {
        let count = rig.frames * rig.width;
        rig.values.reserve(count);
        for i in 0..count {
            if i % 4096 == 0 && token.load(Ordering::Relaxed) {
                return Err("BVH cancelled".into());
            }
            rig.values.push(self.value()?);
        }
        if self.parts.next().is_some() {
            return Err("Unexpected extra BVH motion values".into());
        }
        Ok(())
    }
    fn offset(&mut self, parent: Option<usize>, depth: usize, end: bool) -> Result<Joint> {
        let name = if end {
            self.expect("Site")?;
            "End site".to_owned()
        } else {
            let mut name = self.next()?.to_owned();
            while self.parts.clone().next() != Some("{") && name.len() < 160 {
                name.push(' ');
                name.push_str(self.next()?);
            }
            name
        };
        self.expect("{")?;
        self.expect("OFFSET")?;
        let offset = Vec3::new(self.value()?, self.value()?, self.value()?);
        Ok(Joint::new(&name, parent, depth, translation(offset)))
    }
    fn joint(
        &mut self,
        rig: &mut Rig,
        parent: Option<usize>,
        depth: usize,
        end: bool,
    ) -> Result<()> {
        if depth > 128 || rig.joints.len() >= MAX_JOINTS {
            return Err("Excessive BVH hierarchy".into());
        }
        let mut joint = self.offset(parent, depth, end)?;
        if !end {
            self.channels(rig, &mut joint)?;
            self.joints += 1;
        }
        let index = rig.joints.len();
        rig.joints.push(joint);
        loop {
            match self.next()? {
                "}" => return Ok(()),
                "JOINT" if !end => self.joint(rig, Some(index), depth + 1, false)?,
                "End" if !end => self.joint(rig, Some(index), depth + 1, true)?,
                _ => return Err("Expected a BVH joint or end site".into()),
            }
        }
    }
    fn channels(&mut self, rig: &mut Rig, j: &mut Joint) -> Result<()> {
        self.expect("CHANNELS")?;
        let n = self.count()?;
        if n > 6 {
            return Err("Unsupported BVH channel count".into());
        }
        for _ in 0..n {
            let label = self.next()?;
            let axis = match label.as_bytes().first() {
                Some(b'X') => X,
                Some(b'Y') => Y,
                Some(b'Z') => Z,
                _ => return Err("Invalid BVH channel axis".into()),
            };
            let linear = match &label[1..] {
                "position" => true,
                "rotation" => false,
                _ => return Err("Unknown BVH channel type".into()),
            };
            j.channels.push(Channel {
                axis,
                linear,
                index: rig.width,
                label: label.into(),
            });
            rig.width += 1;
        }
        Ok(())
    }
}
