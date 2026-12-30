use super::*;
use std::io::BufRead;

// A COLMAP observation can contain millions of point pairs. Skip its bytes in
// bounded chunks. Retain only the corresponding image's pose and calibration.
pub(super) enum Row {
    Camera(Camera),
    Image(Image),
    Point(DVec3, [u16; 3], f64),
}

impl Reconstruction {
    pub(super) fn read(
        &mut self,
        file: &mut File,
        part: Part,
        binary: bool,
        sample: &mut Samples,
        token: &AtomicBool,
    ) -> Result<()> {
        let len = file.metadata().map_err(err)?.len();
        file.rewind().map_err(err)?;
        let mut stream = BufReader::new(Limited {
            source: file,
            remaining: if sample.cap <= 32_000 {
                32 << 20
            } else {
                96 << 20
            },
            token,
        });
        let cap = part.limit(sample);
        if binary {
            let n = u64::from_le_bytes(bytes(&mut stream)?);
            if n > (len - 8) / part.min_bytes() {
                return Err("Truncated COLMAP records".into());
            }
            for _ in 0..cap.min(n as usize) {
                if token.load(Ordering::Relaxed) {
                    return Err("COLMAP read cancelled".into());
                }
                self.add(binary_row(&mut stream, part, len)?, sample)?;
            }
            if part == Part::Points {
                sample.cloud.count = n;
            }
            self.limited |= n > cap as u64;
        } else {
            self.read_text(stream, part, cap, sample)?;
        }
        Ok(())
    }

    fn read_text(
        &mut self,
        mut stream: BufReader<Limited<'_, &mut File>>,
        part: Part,
        cap: usize,
        sample: &mut Samples,
    ) -> Result<()> {
        for _ in 0..cap {
            if stream.get_ref().token.load(Ordering::Relaxed) {
                return Err("COLMAP read cancelled".into());
            }
            if stream.get_ref().remaining < 65536 {
                break;
            }
            let Some(row) = text_row(&mut stream, part)? else {
                return Ok(());
            };
            self.add(row, sample)?;
        }
        if !stream.fill_buf().map_err(err)?.is_empty() {
            self.limited = true;
            sample.cloud.partial = part == Part::Points;
        }
        Ok(())
    }

    fn add(&mut self, row: Row, sample: &mut Samples) -> Result<()> {
        match row {
            Row::Image(image) => self.images.push(image),
            Row::Camera(camera) => {
                if self.cameras.insert(camera.id, camera).is_some() {
                    return Err("Duplicate COLMAP camera".into());
                }
            }
            Row::Point(p, rgb, error) => {
                let local = sample.local(p);
                sample.push_point(
                    local,
                    Attribute {
                        rgb: Some(rgb),
                        intensity: 0,
                        class: 0,
                    },
                )?;
                sample.cloud.count += 1;
                self.total_error += error;
            }
        }
        Ok(())
    }
}

impl Part {
    fn limit(self, sample: &Samples) -> usize {
        match self {
            Self::Cameras => 1024,
            Self::Images => 2048,
            Self::Points => sample.cap,
        }
    }
    fn min_bytes(self) -> u64 {
        match self {
            Self::Cameras => 40,
            Self::Images => 74,
            Self::Points => 51,
        }
    }
}
pub(super) fn binary_probe(data: &[u8], part: Part, len: u64) -> bool {
    if len < 8 || data.len() < 8 + part.min_bytes() as usize {
        return false;
    }
    let n = u64::from_le_bytes(field(data, 0));
    n > 0
        && n <= (len - 8) / part.min_bytes()
        && binary_row(&mut io::Cursor::new(&data[8..]), part, len - 8).is_ok()
}

fn camera(id: u32, model: usize, width: u64, height: u64, params: Vec<f64>) -> Result<Row> {
    let bounds = 1..=1_000_000;
    if !bounds.contains(&width)
        || !bounds.contains(&height)
        || params.iter().any(|x| !x.is_finite())
        || params[0] <= 0.
    {
        return Err("Invalid COLMAP calibration".into());
    }
    let cam = Camera {
        id,
        model,
        width,
        height,
        params,
    };
    let [l, r, t, b] = cam.bounds();
    if r <= l || b <= t || [l, r, t, b].iter().any(|v| v.abs() > 1e4) {
        return Err("Invalid COLMAP field of view".into());
    }
    Ok(Row::Camera(cam))
}
fn point(p: DVec3, rgb: [u8; 3], error: f64) -> Result<Row> {
    if !p.is_finite() || !error.is_finite() || error < 0. {
        return Err("Invalid COLMAP point".into());
    }
    Ok(Row::Point(p, rgb.map(u16::from), error))
}

fn text_row(stream: &mut impl BufRead, p: Part) -> Result<Option<Row>> {
    let mut line = String::new();
    loop {
        line.clear();
        let n = stream
            .by_ref()
            .take(65537)
            .read_line(&mut line)
            .map_err(err)?;
        if n == 0 {
            return Ok(None);
        }
        if n > 65536 {
            return Err("Oversize COLMAP record".into());
        }
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let row = parse_line(p, line)?;
        if p == Part::Images {
            stream.skip_until(b'\n').map_err(err)?;
        }
        return Ok(Some(row));
    }
}

struct Fields<'a>(std::str::SplitAsciiWhitespace<'a>);
impl Fields<'_> {
    fn value<T: std::str::FromStr>(&mut self) -> Result<T> {
        self.0
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| "Invalid COLMAP number".into())
    }
    fn array<T: Copy + Default + std::str::FromStr, const N: usize>(&mut self) -> Result<[T; N]> {
        let mut values = [T::default(); N];
        for v in &mut values {
            *v = self.value()?;
        }
        Ok(values)
    }
    fn read_camera(&mut self, id: u32) -> Result<Row> {
        let name = self.0.next().ok_or("Missing camera kind")?;
        let model = LENSES
            .iter()
            .position(|(n, _)| *n == name)
            .ok_or("Unknown COLMAP projection")?;
        let [width, height] = self.array()?;
        let params = (0..LENSES[model].1)
            .map(|_| self.value())
            .collect::<Result<_>>()?;
        camera(id, model, width, height, params)
    }
}
pub(super) fn parse_line(p: Part, line: &str) -> Result<Row> {
    let mut fields = Fields(line.split_ascii_whitespace());
    match p {
        Part::Cameras => {
            let id = fields.value()?;
            fields.read_camera(id)
        }
        Part::Images => {
            let id = fields.value()?;
            let q = fields.array()?;
            let t = DVec3::from_array(fields.array()?);
            let camera = fields.value()?;
            let name = fields.0.collect::<Vec<_>>().join(" ");
            Image::parse(id, q, t, camera, &name).map(Row::Image)
        }
        Part::Points => {
            let _: u64 = fields.value()?;
            point(
                DVec3::from_array(fields.array()?),
                fields.array()?,
                fields.value()?,
            )
        }
    }
}

fn bytes<const N: usize>(r: &mut impl Read) -> Result<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b).map_err(err)?;
    Ok(b)
}
fn double(r: &mut impl Read) -> Result<f64> {
    Ok(f64::from_le_bytes(bytes(r)?))
}
fn vector(r: &mut impl Read) -> Result<DVec3> {
    Ok(DVec3::new(double(r)?, double(r)?, double(r)?))
}

fn binary_row(r: &mut (impl BufRead + Seek), p: Part, len: u64) -> Result<Row> {
    let id = u32::from_le_bytes(bytes(r)?);
    match p {
        Part::Cameras => binary_camera(r, id),
        Part::Images => binary_image(r, id, len),
        Part::Points => {
            // The point identifier is 64 bits, unlike image and camera IDs.
            let _ = bytes::<4>(r)?;
            let pos = vector(r)?;
            let rgb = bytes(r)?;
            let error = double(r)?;
            skip(r, len, 8)?;
            point(pos, rgb, error)
        }
    }
}
fn binary_camera(r: &mut impl Read, id: u32) -> Result<Row> {
    let model = u32::from_le_bytes(bytes(r)?) as usize;
    let count = LENSES
        .get(model)
        .ok_or("Unsupported binary COLMAP projection")?
        .1;
    let width = u64::from_le_bytes(bytes(r)?);
    let height = u64::from_le_bytes(bytes(r)?);
    let params = (0..count).map(|_| double(r)).collect::<Result<_>>()?;
    camera(id, model, width, height, params)
}
fn binary_image(r: &mut (impl BufRead + Seek), id: u32, len: u64) -> Result<Row> {
    let q = [double(r)?, double(r)?, double(r)?, double(r)?];
    let t = vector(r)?;
    let camera = u32::from_le_bytes(bytes(r)?);
    let mut name = Vec::new();
    r.by_ref()
        .take(4097)
        .read_until(0, &mut name)
        .map_err(err)?;
    if name.pop() != Some(0) {
        return Err("Missing COLMAP image name".into());
    }
    skip(r, len, 24)?;
    Image::parse(id, q, t, camera, &String::from_utf8_lossy(&name)).map(Row::Image)
}
fn skip(r: &mut (impl Read + Seek), len: u64, stride: u64) -> Result<()> {
    let n = u64::from_le_bytes(bytes(r)?);
    let start = r.stream_position().map_err(err)?;
    if n > len.saturating_sub(start) / stride {
        return Err("Invalid COLMAP observation count".into());
    }
    if n > 0 {
        r.seek_relative((n * stride) as i64).map_err(err)?;
    }
    Ok(())
}
