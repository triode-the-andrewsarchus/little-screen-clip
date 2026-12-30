use super::*;

pub(in super::super) fn motion(bytes: &[u8], token: &AtomicBool) -> Result<Geometry> {
    if bytes.len() > MAX_BYTES {
        return Err("BVH source exceeds 32 MiB".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "BVH requires UTF-8 text")?;
    let mut input = Tokens(text.trim_start_matches('\u{feff}').split_ascii_whitespace());
    input.expect("HIERARCHY")?;
    let mut rig = Rig::default();
    while input.0.clone().next() == Some("ROOT") {
        input.expect("ROOT")?;
        input.joint(&mut rig, None, 0, false)?;
    }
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

struct Tokens<'a>(std::str::SplitAsciiWhitespace<'a>);
impl<'a> Tokens<'a> {
    fn next(&mut self) -> Result<&'a str> {
        self.0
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

    fn frames(&mut self, rig: &mut Rig, token: &AtomicBool) -> Result<()> {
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
        rig.values.reserve(count);
        for i in 0..count {
            if i % 4096 == 0 && token.load(Ordering::Relaxed) {
                return Err("BVH cancelled".into());
            }
            rig.values.push(self.value()?);
        }
        if self.0.next().is_some() {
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
            while self.0.clone().next() != Some("{") && name.len() < 160 {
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
