//! GeoPackage binary header and bounded standard WKB geometries.
use super::*;
use crate::geography::validate_ring;

struct Cursor<'a> {
    bytes: &'a [u8],
    le: bool,
}

impl Cursor<'_> {
    fn take<const N: usize>(&mut self) -> Import<[u8; N]> {
        let (head, rest) = self
            .bytes
            .split_first_chunk()
            .ok_or("Truncated GeoPackage geometry")?;
        self.bytes = rest;
        Ok(*head)
    }
    fn word(&mut self) -> Import<u32> {
        let b = self.take()?;
        Ok(if self.le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }
    fn count(&mut self, max: usize) -> Import<usize> {
        let n = self.word()? as usize;
        if n > max {
            return Err("GeoPackage geometry count exceeds preview limit".into());
        }
        Ok(n)
    }
    fn ordinate(&mut self) -> Import<f64> {
        let b = self.take()?;
        Ok(if self.le {
            f64::from_le_bytes(b)
        } else {
            f64::from_be_bytes(b)
        })
    }
    fn point(&mut self, projection: Projection, dim: u32) -> Import<Point> {
        let x = self.ordinate()?;
        let y = self.ordinate()?;
        let z = matches!(dim, 1 | 3).then(|| self.ordinate()).transpose()?;
        if dim >= 2 {
            self.ordinate()?;
        }
        projection.position(x, y, z)
    }
}

struct Geometry {
    kind: Kind,
    paths: Vec<Vec<Point>>,
    points: usize,
    projection: Projection,
}

impl Geometry {
    fn add_path(&mut self, cursor: &mut Cursor<'_>, dim: u32, count: usize) -> Import<()> {
        self.points += count;
        if self.points > MAX_POINTS || self.paths.len() >= MAX_PATHS {
            return Err("Geometry exceeds its drawing budget".into());
        }
        let mut path = Vec::new();
        for _ in 0..count {
            path.push(cursor.point(self.projection, dim)?)
        }
        if self.kind == Kind::Polygon {
            validate_ring(&path)?
        }
        if !path.is_empty() {
            self.paths.push(path)
        }
        Ok(())
    }

    fn read(&mut self, cursor: &mut Cursor<'_>, depth: usize, expected: u32) -> Import<()> {
        if depth > 8 {
            return Err("Excessive WKB collection depth".into());
        }
        cursor.le = match cursor.take()? {
            [0] => false,
            [1] => true,
            _ => return Err("Invalid WKB byte order".into()),
        };
        let code = cursor.word()?;
        let dim = code / 1000;
        let tag = code % 1000;
        if dim > 3 || (expected != 0 && expected != tag) {
            return Err("Invalid WKB geometry type".into());
        }
        if (4..=7).contains(&tag) {
            let count = cursor.count(MAX_PATHS)?;
            let child = if tag == 7 { 0 } else { tag - 3 };
            for _ in 0..count {
                self.read(cursor, depth + 1, child)?;
            }
            return Ok(());
        }
        self.simple(cursor, tag, dim)
    }
    fn simple(&mut self, cursor: &mut Cursor<'_>, tag: u32, dim: u32) -> Import<()> {
        let kind = match tag {
            1 => Kind::Point,
            2 => Kind::Line,
            3 => Kind::Polygon,
            _ => return Err("Unsupported WKB geometry".into()),
        };
        if self.kind != Kind::Empty && self.kind != kind {
            return Err("Mixed geometry collection".into());
        }
        self.kind = kind;
        let n = if tag == 3 {
            cursor.count(MAX_PATHS)?
        } else {
            1
        };
        for _ in 0..n {
            let count = if tag == 1 {
                1
            } else {
                cursor.count(MAX_POINTS)?
            };
            self.add_path(cursor, dim, count)?;
        }
        Ok(())
    }
}

pub(super) fn attach(
    bytes: &[u8],
    srs: i32,
    projection: Projection,
    item: &mut RawFeature,
) -> Import<()> {
    let Some(([b'G', b'P', 0, flags], body)) = bytes.split_first_chunk() else {
        return Err("Missing GeoPackage binary header".into());
    };
    if flags & 0xe0 != 0 {
        return Err("Extended GeoPackage geometry".into());
    }
    let mut cursor = Cursor {
        bytes: body,
        le: flags & 1 != 0,
    };
    if cursor.word()? as i32 != srs {
        return Err("Unexpected GeoPackage coordinate system".into());
    }
    if flags & 16 != 0 {
        return Ok(());
    }
    let doubles = match (flags >> 1) & 7 {
        0 => 0,
        1 => 4,
        2 | 3 => 6,
        4 => 8,
        _ => return Err("Invalid GeoPackage envelope".into()),
    };
    cursor.bytes = cursor
        .bytes
        .get(8 * doubles..)
        .ok_or("Truncated envelope")?;
    let mut geometry = Geometry {
        kind: Kind::Empty,
        paths: Vec::new(),
        points: 0,
        projection,
    };
    geometry.read(&mut cursor, 0, 0)?;
    if !cursor.bytes.is_empty() {
        return Err("Trailing geometry bytes".into());
    }
    item.kind = geometry.kind;
    item.paths = geometry.paths;
    Ok(())
}
