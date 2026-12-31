//! Common OBJ exporters emit positive indices, triangle/quad faces, and
//! optional normals. Read independent line blocks before resolving indices.
//! Leave relative indices, mixed corner formats and other syntax to tobj.
mod generated;
use super::super::{
    Triangle, Vec3,
    import::{MAX_FACETS, MAX_VERTICES},
};
use super::Libraries;
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

const BLOCK: usize = 256 << 10;

#[derive(Default)]
struct Block<'a> {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    textures: usize,
    libraries: Vec<&'a str>,
    materials: Vec<(usize, &'a str)>,
    objects: Vec<usize>,
    faces: Vec<&'a str>,
}

fn vector(mut words: std::str::SplitAsciiWhitespace<'_>) -> Option<Vec3> {
    let mut number = || words.next()?.parse::<f32>().ok().filter(|f| f.is_finite());
    Some(Vec3::new(number()?, number()?, number()?))
}

fn block<'a>(bytes: &'a [u8], token: &AtomicBool) -> Option<Block<'a>> {
    if token.load(Ordering::Relaxed) || !bytes.is_ascii() {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut out = Block::default();
    for line in text.lines() {
        out.push(line)?;
    }
    Some(out)
}

impl<'a> Block<'a> {
    fn push(&mut self, line: &'a str) -> Option<()> {
        let mut words = line.split_ascii_whitespace();
        let Some(tag) = words.next() else {
            return Some(());
        };
        match tag {
            "v" => self.positions.push(vector(words)?),
            "vn" => {
                let n = vector(words)?;
                let n = scenix_math::Vec3::new(n.x, n.y, n.z).normalize();
                self.normals.push(Vec3::new(n.x, n.y, n.z));
            }
            "vt" => {
                words.next()?.parse::<f32>().ok()?;
                words.next()?.parse::<f32>().ok()?;
                self.textures += 1;
            }
            // Retain slices into the input until all three index domains are known.
            "f" if line.len() >= 7 => self.faces.push(&line.trim_start()[1..]),
            "mtllib" if self.materials.is_empty() => {
                self.libraries.push(line.trim_start()[6..].trim())
            }
            "usemtl" => {
                let name = line.strip_prefix("usemtl ")?.trim();
                if name.is_empty() {
                    return None;
                }
                self.materials.push((self.faces.len(), name));
            }
            "g" | "o" => {
                if self.objects.last() != Some(&self.faces.len()) {
                    self.objects.push(self.faces.len());
                }
            }
            "s" => {}
            _ if tag.starts_with('#') => {}
            _ => return None,
        }
        Some(())
    }
}

pub(super) struct Source<'a> {
    parts: Vec<Block<'a>>,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    textures: usize,
}

// Both neighbours use the same newline. Bound the search for pathological
// long lines instead of rescanning the whole suffix from each cut.
fn end(bytes: &[u8], pos: usize) -> Option<usize> {
    if pos >= bytes.len() {
        return Some(bytes.len());
    }
    bytes[pos..]
        .iter()
        .take(BLOCK)
        .position(|&b| b == b'\n')
        .map(|n| pos + n + 1)
}

impl<'a> Source<'a> {
    pub(super) fn read(bytes: &'a [u8], token: &AtomicBool) -> Option<Self> {
        let n = bytes.len().div_ceil(BLOCK);
        let mut parts: Vec<Block<'_>> = (0..n)
            .into_par_iter()
            .map(|i| {
                let start = if i == 0 { 0 } else { end(bytes, i * BLOCK)? };
                let stop = end(bytes, (i + 1) * BLOCK)?;
                block(&bytes[start..stop], token)
            })
            .collect::<Option<_>>()?;
        let count = parts.iter().map(|p| p.positions.len()).sum();
        if count > MAX_VERTICES {
            return None;
        }
        let mut positions = Vec::with_capacity(count);
        let normal_count = parts.iter().map(|p| p.normals.len()).sum();
        if normal_count > MAX_VERTICES {
            return None;
        }
        let mut normals = Vec::with_capacity(normal_count);
        let mut textures = 0;
        let mut last = None;
        let mut faces = 0;
        for p in &mut parts {
            if !p.libraries.is_empty() && (last.is_some() || faces != 0) {
                return None;
            }
            // A material stays active across block and object boundaries.
            if let Some(name) = last {
                p.materials.insert(0, (0, name));
            }
            last = p.materials.last().map(|&(_, name)| name);
            positions.append(&mut p.positions);
            normals.append(&mut p.normals);
            textures += p.textures;
            faces += p.faces.len();
        }
        if faces == 0 || faces > MAX_FACETS {
            return None;
        }
        Some(Self {
            parts,
            positions,
            normals,
            textures,
        })
    }

    pub(super) fn libraries(&self) -> Result<Vec<std::path::PathBuf>, String> {
        let mut names = Vec::new();
        for name in self.parts.iter().flat_map(|p| &p.libraries) {
            super::add_library(&mut names, name)?;
        }
        Ok(names)
    }

    pub(super) fn triangles(
        &self,
        resources: &Libraries,
        token: &AtomicBool,
    ) -> Option<Vec<Triangle>> {
        if self.normals.is_empty() {
            return self.generated(resources, token);
        }
        let mut lists: Vec<_> = self
            .parts
            .par_iter()
            .map(|part| {
                if token.load(Ordering::Relaxed) {
                    return None;
                }
                let mut out = Vec::with_capacity(part.faces.len() * 2);
                let mut changes = part.materials.iter().peekable();
                let mut color = None;
                for (i, line) in part.faces.iter().enumerate() {
                    while let Some((_, name)) = changes.next_if(|(first, _)| *first == i) {
                        color = resources.colors.get(*name).copied();
                    }
                    self.face(line, color, &mut out)?;
                }
                Some(out)
            })
            .collect::<Option<_>>()?;
        let count = lists.iter().map(Vec::len).sum();
        if count > MAX_FACETS {
            return None;
        }
        let mut all = Vec::with_capacity(count);
        for list in &mut lists {
            all.append(list);
        }
        Some(all)
    }

    fn corner(&self, word: &str) -> Option<(Vec3, Vec3)> {
        let (position, rest) = word.split_once('/')?;
        let (texture, normal) = rest.split_once('/')?;
        if self.textures == 0 {
            if !texture.is_empty() {
                return None;
            }
        } else if index(texture)? >= self.textures {
            return None;
        }
        Some((
            *self.positions.get(index(position)?)?,
            *self.normals.get(index(normal)?)?,
        ))
    }

    fn face(
        &self,
        line: &str,
        color: Option<[f32; 4]>,
        triangles: &mut Vec<Triangle>,
    ) -> Option<()> {
        let ([a, b, c], fourth) = polygon(line, |word| self.corner(word))?;
        triangles.push(Triangle::oriented(
            [a.0, b.0, c.0],
            Some([a.1, b.1, c.1]),
            color,
        ));
        if let Some(d) = fourth {
            triangles.push(Triangle::oriented(
                [a.0, c.0, d.0],
                Some([a.1, c.1, d.1]),
                color,
            ));
        }
        Some(())
    }
}

fn index(s: &str) -> Option<usize> {
    s.parse::<u32>().ok()?.checked_sub(1).map(|i| i as usize)
}

fn polygon<T>(line: &str, corner: impl Fn(&str) -> Option<T>) -> Option<([T; 3], Option<T>)> {
    let mut words = line.split_ascii_whitespace();
    let a = corner(words.next()?)?;
    let b = corner(words.next()?)?;
    let c = corner(words.next()?)?;
    let d = match words.next() {
        Some(word) => Some(corner(word)?),
        None => None,
    };
    words.next().is_none().then_some(([a, b, c], d))
}
