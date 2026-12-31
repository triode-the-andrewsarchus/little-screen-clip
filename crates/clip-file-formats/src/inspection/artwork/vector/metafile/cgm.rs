//! ISO 8632 binary elements. Recognize one version-1 picture with default
//! 16-bit integer coordinates, 8-bit direct color, solid fill and no edges.
use super::fills::{Picture, Rgb};
use resvg::tiny_skia::FillRule;

#[derive(Default)]
pub(super) struct Fills {
    version: bool,
    started: bool,
    direct: bool,
    solid: bool,
    color: Option<Rgb>,
    bounds: Option<[f32; 4]>,
    ended: bool,
    pub(super) picture: Option<Picture>,
}

fn pair([a, b, c, d]: &[u8; 4]) -> [f32; 2] {
    [
        i16::from_be_bytes([*a, *b]).into(),
        i16::from_be_bytes([*c, *d]).into(),
    ]
}

fn payload(record: &[u8]) -> Option<&[u8]> {
    // The enclosing framing pass validated padding and partitions. Send
    // continued elements to the general converter, never join fragments.
    let len = usize::from(record[1] & 31);
    if len == 31 {
        let n = u16::from_be_bytes([record[2], record[3]]);
        if n & 0x8000 != 0 {
            return None;
        }
        record.get(4..4 + usize::from(n))
    } else {
        record.get(2..2 + len)
    }
}

impl Fills {
    pub(super) fn record(&mut self, id: u16, record: &[u8], edge: u32) -> Option<()> {
        let data = payload(record)?;
        let code = (id >> 7, id & 127);
        if self.ended {
            return (code == (0, 2)).then_some(());
        }
        if self.picture.is_some() {
            return self.body(code, data);
        }
        match code {
            (1, 1) if !self.started => self.version = data == [0, 1],
            (0, 3) if self.version && !self.started => self.started = true,
            (2, 2) if self.started => self.direct = data == [0, 1],
            (2, 6) if self.started && data.len() == 8 => {
                let [a, b] = data.as_chunks::<4>().0 else {
                    return None;
                };
                let [x, y] = pair(a);
                let [right, top] = pair(b);
                self.bounds = Some([x, y, right, top]);
            }
            (0, 4) if self.direct => {
                let [x, y, right, top] = self.bounds?;
                self.picture = Some(Picture::new(right - x, top - y, edge)?);
            }
            _ => return None,
        }
        Some(())
    }

    fn body(&mut self, code: (u16, u16), data: &[u8]) -> Option<()> {
        match code {
            (5, 22) => self.solid = data == [0, 1],
            (5, 23) => self.color = Some(data.try_into().ok()?),
            (4, 7) if self.solid && data.len().is_multiple_of(4) => {
                let [left, _, _, top] = self.bounds?;
                let points = data.as_chunks::<4>().0.iter().map(|point| {
                    let [x, y] = pair(point);
                    [x - left, top - y]
                });
                self.picture
                    .as_mut()?
                    .polygon(points, FillRule::EvenOdd, self.color?)?;
            }
            (0, 5) => self.ended = true,
            _ => return None,
        }
        Some(())
    }
}
