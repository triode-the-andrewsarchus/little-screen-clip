//! MS-WMF and MS-EMF filled outlines. Limit the supported device context to
//! solid RGB brushes, no stroke, no clipping and no transformed resources.
use super::{
    emf_rectangle, field_at,
    fills::{Picture, Rgb},
    le16_at, le32_at,
};
use resvg::tiny_skia::{FillRule, PathBuilder};

#[derive(Clone, Copy)]
enum Object {
    Brush(Option<Rgb>),
    Pen { invisible: bool },
}

struct Window {
    origin: [i32; 2],
    extent: [i32; 2],
    bounds: [i32; 4],
}

impl Window {
    fn new(data: &[u8]) -> Option<Self> {
        let [left, top] = short_point(data.get(6..10)?.try_into().ok()?);
        let [right, bottom] = short_point(data.get(10..14)?.try_into().ok()?);
        Some(Self {
            origin: [left, top],
            extent: [right - left, bottom - top],
            bounds: [left, top, right, bottom],
        })
    }

    fn polygon(
        &self,
        body: &[u8],
        picture: &mut Picture,
        rule: FillRule,
        color: Rgb,
    ) -> Option<()> {
        let [x, y] = self.origin;
        let [w, h] = self.extent;
        // The origin of an inverted axis lies at the *other* corner. Do
        // not apply the placeable offset a second time after this mapping.
        if [x.min(x + w), y.min(y + h), x.max(x + w), y.max(y + h)] != self.bounds {
            return None;
        }
        let n = le16_at(body, 0).ok()?;
        if body.len() != 2 + 4 * n {
            return None;
        }
        let points = body[2..].as_chunks::<4>().0.iter().map(|p| {
            let [a, b] = short_point(p);
            [((a - x) * w.signum()) as f32, ((b - y) * h.signum()) as f32]
        });
        picture.polygon(points, rule, color)
    }
}

fn short_point([a, b, c, d]: &[u8; 4]) -> [i32; 2] {
    [
        i16::from_le_bytes([*a, *b]).into(),
        i16::from_le_bytes([*c, *d]).into(),
    ]
}

pub(super) struct Fills {
    pub(super) picture: Picture,
    window: Option<Window>,
    objects: Vec<Option<Object>>,
    pen: Option<usize>,
    brush: Option<usize>,
    rule: FillRule,
    path: Option<PathBuilder>,
    ended: bool,
}

impl Fills {
    pub(super) fn new(raw: &[u8], offset: usize, edge: u32) -> Option<Self> {
        if edge == 0 || raw.len() > 1 << 20 {
            return None;
        }
        let (picture, window, slots) = match offset {
            0 => (emf_picture(raw, edge)?, None, le16_at(raw, 56).ok()?),
            40 => {
                let window = Window::new(raw)?;
                let [w, h] = window.extent;
                (
                    Picture::new(w as f32, h as f32, edge)?,
                    Some(window),
                    le16_at(raw, 32).ok()?,
                )
            }
            _ => return None,
        };
        if !(1..=512).contains(&slots) {
            return None;
        }
        Some(Self {
            picture,
            window,
            objects: vec![None; slots],
            pen: None,
            brush: None,
            rule: FillRule::EvenOdd,
            path: None,
            ended: false,
        })
    }

    pub(super) fn record(&mut self, code: u32, raw: &[u8]) -> Option<()> {
        if self.window.is_some() {
            self.wmf(code, raw.get(6..)?)
        } else {
            self.emf(code, raw.get(8..)?)
        }
    }

    fn wmf(&mut self, code: u32, body: &[u8]) -> Option<()> {
        match (code, le16_at(body, 0).ok()) {
            (0, _) | (0x102 | 0x12e | 0x209, Some(_)) => Some(()), // end, background or text
            (0x103, Some(1 | 8)) | (0x104, Some(13)) => Some(()),  // text/anisotropic, copy pen
            (0x106, Some(mode)) => self.fill_mode(mode),
            (0x20b | 0x20c, _) => self.set_window(code, body),
            (0x2fa, Some(style)) if body.len() >= 10 => self.allocate(Object::Pen {
                invisible: style == 5,
            }),
            (0x2fc, Some(style)) if body.len() >= 8 => self.allocate(brush(style, &body[2..6])?),
            (0x12d, Some(id)) => self.select(id),
            (0x1f0, Some(id)) => self.delete(id),
            (0x324, _) => self.wmf_polygon(body),
            (0x626, Some(0x17)) => Some(()), // miter limit cannot affect unoutlined fills
            _ => None,
        }
    }

    fn set_window(&mut self, code: u32, body: &[u8]) -> Option<()> {
        let w = self.window.as_mut()?;
        let [y, x] = short_point(body.try_into().ok()?);
        if code == 0x20b {
            w.origin = [x, y];
        } else {
            w.extent = [x, y];
        }
        Some(())
    }

    fn wmf_polygon(&mut self, body: &[u8]) -> Option<()> {
        if !matches!(self.objects[self.pen?]?, Object::Pen { invisible: true }) {
            return None;
        }
        let rgb = self.color()?;
        self.window
            .as_ref()?
            .polygon(body, &mut self.picture, self.rule, rgb)
    }

    fn emf(&mut self, code: u32, body: &[u8]) -> Option<()> {
        let arg = le32_at(body, 0).ok().map(|v| v as usize);
        match (code, arg) {
            (1 | 18 | 22 | 24 | 25, Some(_)) => Some(()), // header, background or text
            (14, _) if self.path.is_none() => Some(()),
            (17, Some(1)) | (20, Some(13)) => Some(()),
            (19, Some(mode)) => self.fill_mode(mode),
            (36, _) if identity(body) => Some(()),
            (37, Some(id)) => self.select(id),
            (39, _) => self.create_brush(body),
            (40, Some(id)) => self.delete(id),
            (70, _) if plain_comment(body) => Some(()),
            _ => self.emf_path(code, body),
        }
    }

    fn fill_mode(&mut self, mode: usize) -> Option<()> {
        self.rule = match mode {
            1 => FillRule::EvenOdd,
            2 => FillRule::Winding,
            _ => return None,
        };
        Some(())
    }

    fn emf_path(&mut self, code: u32, body: &[u8]) -> Option<()> {
        match code {
            59 if self.path.is_none() => self.path = Some(PathBuilder::new()),
            27 | 54 if !self.ended => self.point(code, body)?,
            61 if !self.ended => self.path.as_mut()?.close(),
            60 if self.path.is_some() => self.ended = true,
            62 if self.ended => {
                self.picture
                    .fill(self.path.take()?, self.rule, self.color()?)?;
                self.ended = false;
            }
            _ => return None,
        }
        Some(())
    }

    fn point(&mut self, code: u32, body: &[u8]) -> Option<()> {
        let pen = self.path.as_mut()?;
        if pen.len() >= 1024 {
            return None;
        }
        let x = i32::from_le_bytes(field_at(body, 0).ok()?) as f32;
        let y = i32::from_le_bytes(field_at(body, 4).ok()?) as f32;
        if code == 27 {
            pen.move_to(x, y);
        } else if !pen.is_empty() {
            pen.line_to(x, y);
        } else {
            return None;
        }
        Some(())
    }

    fn create_brush(&mut self, body: &[u8]) -> Option<()> {
        let id = le32_at(body, 0).ok()? as usize;
        let style = le32_at(body, 4).ok()? as usize;
        let slot = self.objects.get_mut(id)?;
        if id == 0 || slot.is_some() {
            return None;
        }
        *slot = Some(brush(style, body.get(8..12)?)?);
        Some(())
    }

    fn allocate(&mut self, object: Object) -> Option<()> {
        *self.objects.iter_mut().find(|slot| slot.is_none())? = Some(object);
        Some(())
    }

    fn delete(&mut self, id: usize) -> Option<()> {
        self.objects.get_mut(id)?.take()?;
        if self.brush == Some(id) {
            self.brush = None;
        }
        if self.pen == Some(id) {
            self.pen = None;
        }
        Some(())
    }

    fn select(&mut self, id: usize) -> Option<()> {
        if id == 0x8000_0005 {
            // Stock NULL_BRUSH. A later fill must select a new solid brush.
            self.brush = None;
            return Some(());
        }
        match self.objects.get(id).copied()?? {
            Object::Brush(_) => self.brush = Some(id),
            Object::Pen { .. } => self.pen = Some(id),
        }
        Some(())
    }

    fn color(&self) -> Option<Rgb> {
        let Object::Brush(color) = self.objects[self.brush?]? else {
            return None;
        };
        color
    }
}

fn brush(style: usize, color: &[u8]) -> Option<Object> {
    match (style, color) {
        (0, &[r, g, b, 0]) => Some(Object::Brush(Some([r, g, b]))),
        (1, _) => Some(Object::Brush(None)),
        _ => None,
    }
}

fn identity(body: &[u8]) -> bool {
    body.len() == 28
        && body[..24]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| f32::from_le_bytes(*word))
            .eq([1., 0., 0., 1., 0., 0.])
        && matches!(le32_at(body, 24), Ok(1..=4))
}

// Leave EMF+, spool records, public comments and nested drawings to Inkscape.
fn plain_comment(body: &[u8]) -> bool {
    let Ok(n) = le32_at(body, 0) else {
        return false;
    };
    body.get(4..4 + n as usize).is_some_and(|bytes| {
        !bytes.starts_with(b"EMF+")
            && !bytes.starts_with(b"GDIC")
            && bytes
                .iter()
                .all(|b| b.is_ascii_graphic() || matches!(b, b' ' | 0))
    })
}

fn emf_picture(raw: &[u8], edge: u32) -> Option<Picture> {
    let [0, 0, x, y] = emf_rectangle(raw, 8).ok()? else {
        return None;
    };
    let [0, 0, w, h] = emf_rectangle(raw, 24).ok()? else {
        return None;
    };
    // Handle only origin-aligned MM_TEXT drawings with square device pixels
    // and a frame matching the inclusive pixel bounds.
    if w <= 0
        || h <= 0
        || ((x + 1) as f64 / (y + 1) as f64 - (w + 1) as f64 / (h + 1) as f64).abs() > 0.001
    {
        return None;
    }
    Picture::new((x + 1) as f32, (y + 1) as f32, edge)
}
