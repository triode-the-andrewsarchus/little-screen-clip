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
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const BLOCK: usize = 64 << 10;

#[derive(Default)]
struct Block<'a> {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    textures: usize,
    libraries: Vec<&'a str>,
    materials: Vec<(usize, &'a str)>,
    objects: Vec<usize>,
    faces: Vec<Face>,
    domains: Domains,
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
    let mut start = 0;
    for end in memchr::memchr_iter(b'\n', bytes) {
        out.push(&text[start..end])?;
        start = end + 1;
    }
    if start < bytes.len() {
        out.push(&text[start..])?;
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
            "f" if line.len() >= 7 => self.add_face(words)?,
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

    fn add_face(&mut self, mut words: std::str::SplitAsciiWhitespace<'_>) -> Option<()> {
        let a = self.domains.corner(words.next()?)?;
        let b = self.domains.corner(words.next()?)?;
        let c = self.domains.corner(words.next()?)?;
        self.faces.push([a, b, c]);
        if let Some(word) = words.next() {
            self.faces.push([a, c, self.domains.corner(word)?]);
        }
        words.next().is_none().then_some(())
    }
}

pub(super) struct Source<'a> {
    parts: Vec<Block<'a>>,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    faces: usize,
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
        // Charge triangulated quads as two faces while collecting so a
        // dense run of short lines cannot allocate a full oversized mesh.
        let used = AtomicUsize::new(0);
        let parts: Vec<Block<'_>> = (0..n)
            .into_par_iter()
            .map(|i| {
                let start = if i == 0 { 0 } else { end(bytes, i * BLOCK)? };
                let stop = end(bytes, (i + 1) * BLOCK)?;
                let part = block(&bytes[start..stop], token)?;
                let len = part.faces.len();
                (used.fetch_add(len, Ordering::Relaxed) + len <= MAX_FACETS).then_some(part)
            })
            .collect::<Option<_>>()?;
        Self::assemble(parts)
    }

    fn assemble(mut parts: Vec<Block<'a>>) -> Option<Self> {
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
            // Release the block storage before expanding the triangles.
            positions.extend(std::mem::take(&mut p.positions));
            normals.extend(std::mem::take(&mut p.normals));
            textures += p.textures;
            faces += p.faces.len();
        }
        if faces == 0
            || !parts
                .iter()
                .all(|p| p.domains.matches(count, textures, normal_count))
        {
            return None;
        }
        Some(Self {
            parts,
            positions,
            normals,
            faces,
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
        if token.load(Ordering::Relaxed) {
            return None;
        }
        if self.normals.is_empty() {
            return self.generated(resources, token);
        }

        // A validated, nonempty input has a contiguous span for every
        // output face. Indexed collect places triangles in their final
        // order without a second mesh-sized allocation and serial copy.
        let ranges = self.ranges(resources);
        let mesh = (0..self.faces)
            .into_par_iter()
            .with_min_len(2048)
            .map_init(
                || &ranges[0],
                |batch, i| {
                    if i < batch.start || i >= batch.start + batch.faces.len() {
                        *batch = &ranges[ranges.partition_point(|r| r.start <= i) - 1];
                    }
                    let face = batch.faces[i - batch.start];
                    let points = face.map(|v| self.positions[v.position as usize]);
                    let normals = face.map(|v| self.normals[v.attribute as usize]);
                    Triangle::oriented(points, Some(normals), batch.tint)
                },
            )
            .collect();
        (!token.load(Ordering::Relaxed)).then_some(mesh)
    }

    fn ranges(&self, resources: &Libraries) -> Vec<FaceRange<'_>> {
        let mut out = Vec::new();
        let mut base = 0;
        for block in &self.parts {
            let mut first = 0;
            let mut tint = None;
            for (i, name) in &block.materials {
                if *i > first {
                    out.push(FaceRange {
                        start: base + first,
                        faces: &block.faces[first..*i],
                        tint,
                    });
                }
                first = *i;
                tint = resources.colors.get(*name).copied();
            }
            if first < block.faces.len() {
                out.push(FaceRange {
                    start: base + first,
                    faces: &block.faces[first..],
                    tint,
                });
            }
            base += block.faces.len();
        }
        out
    }
}

struct FaceRange<'a> {
    start: usize,
    faces: &'a [Face],
    tint: Option<[f32; 4]>,
}

// Exactly one extra index matters per vertex. Explicit normals take
// precedence, otherwise the texture index distinguishes smoothing seams.
#[derive(Clone, Copy, Hash, Eq, PartialEq)]
struct Vertex {
    position: u32,
    attribute: u32,
}
type Face = [Vertex; 3];

#[derive(Default)]
struct Domains {
    max: [u32; 3],
    layout: Option<[bool; 2]>,
}

impl Domains {
    fn corner(&mut self, token: &str) -> Option<Vertex> {
        let position;
        let mut uv = 0;
        let mut normal = 0;
        if let Some((p, tail)) = token.split_once('/') {
            position = index(p)?;
            if let Some((t, n)) = tail.split_once('/') {
                if !t.is_empty() {
                    uv = index(t)?;
                }
                normal = index(n)?;
            } else {
                uv = index(tail)?;
            }
        } else {
            position = index(token)?;
        }
        let layout = [uv != 0, normal != 0];
        if *self.layout.get_or_insert(layout) != layout {
            return None;
        }
        self.max[0] = self.max[0].max(position);
        self.max[1] = self.max[1].max(uv);
        self.max[2] = self.max[2].max(normal);
        Some(Vertex {
            position: position - 1,
            attribute: if normal != 0 { normal - 1 } else { uv },
        })
    }

    // Check the largest positive index in each domain once, after
    // all declarations (including forward references) have been read.
    fn matches(&self, p: usize, t: usize, n: usize) -> bool {
        self.layout.is_none_or(|layout| layout == [t != 0, n != 0])
            && self.max[0] as usize <= p
            && self.max[1] as usize <= t
            && self.max[2] as usize <= n
    }
}

fn index(word: &str) -> Option<u32> {
    word.parse().ok().filter(|&v| v != 0)
}
