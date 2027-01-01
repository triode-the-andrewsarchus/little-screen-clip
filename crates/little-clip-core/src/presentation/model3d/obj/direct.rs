//! Read OBJ line blocks in parallel. Index domains are separate, and a
//! negative index counts back from the declarations preceding that face.
//! Leave mixed corner formats and uncommon syntax to tobj.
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
    libraries: Vec<&'a str>,
    materials: Vec<(usize, &'a str)>,
    objects: Vec<usize>,
    faces: Vec<Face>,
    domains: Domains,
    pending: Option<&'a str>,
}

fn vector(mut words: std::str::SplitAsciiWhitespace<'_>) -> Option<Vec3> {
    let mut number = || words.next()?.parse::<f32>().ok().filter(|f| f.is_finite());
    Some(Vec3::new(number()?, number()?, number()?))
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut start = 0;
    memchr::memchr_iter(b'\n', text.as_bytes())
        .chain(std::iter::once(text.len()))
        .map(move |end| {
            let line = &text[start..end];
            start = end + 1;
            line
        })
}

fn declarations(text: &str) -> [u32; 3] {
    let mut counts = [0; 3];
    for line in lines(text) {
        let tag = line.trim_ascii_start();
        if !tag.starts_with('v') {
            continue;
        }
        match tag.split_ascii_whitespace().next() {
            Some("v") => counts[0] += 1,
            Some("vt") => counts[1] += 1,
            Some("vn") => counts[2] += 1,
            _ => {}
        }
    }
    counts
}

impl<'a> Block<'a> {
    fn parse(
        text: &'a str,
        prior: Option<[u32; 3]>,
        used: &AtomicUsize,
        token: &AtomicBool,
    ) -> Option<Self> {
        if token.load(Ordering::Relaxed) {
            return None;
        }
        let mut part = Block::default();
        part.domains.declared = prior.unwrap_or_default();
        for line in lines(text) {
            // Absolute indices do not depend on the preceding blocks.
            // Only defer a block if a face actually counts backwards.
            if prior.is_none()
                && line.trim_ascii_start().starts_with('f')
                && line.as_bytes().contains(&b'-')
            {
                return Some(Block {
                    pending: Some(text),
                    domains: Domains {
                        declared: declarations(text),
                        ..Default::default()
                    },
                    ..Block::default()
                });
            }
            part.push(line)?;
        }
        let len = part.faces.len();
        (used.fetch_add(len, Ordering::Relaxed) + len <= MAX_FACETS).then_some(part)
    }

    fn push(&mut self, line: &'a str) -> Option<()> {
        let mut words = line.split_ascii_whitespace();
        let Some(tag) = words.next() else {
            return Some(());
        };
        match tag {
            "v" => {
                self.positions.push(vector(words)?);
                self.domains.declared[0] += 1;
            }
            "vn" => {
                let n = vector(words)?;
                let n = scenix_math::Vec3::new(n.x, n.y, n.z).normalize();
                self.normals.push(Vec3::new(n.x, n.y, n.z));
                self.domains.declared[2] += 1;
            }
            "vt" => {
                words.next()?.parse::<f32>().ok()?;
                words.next()?.parse::<f32>().ok()?;
                self.domains.declared[1] += 1;
            }
            "f" => self.add_face(words)?,
            _ => self.directive(tag, line)?,
        }
        Some(())
    }

    // These directives are relative to the number of triangles already
    // emitted in this block. The active material carries into the next.
    fn directive(&mut self, tag: &str, line: &'a str) -> Option<()> {
        match tag {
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
        let mut last = self.domains.corner(words.next()?)?;
        self.faces.push([a, b, last]);
        // Match tobj's fan order, including for non-triangular faces.
        for word in words {
            let next = self.domains.corner(word)?;
            self.faces.push([a, last, next]);
            last = next;
        }
        Some(())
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

fn block_text(bytes: &[u8], i: usize) -> Option<&str> {
    let start = if i == 0 { 0 } else { end(bytes, i * BLOCK)? };
    let stop = end(bytes, (i + 1) * BLOCK)?;
    let chunk = &bytes[start..stop];
    if !chunk.is_ascii() {
        return None;
    }
    std::str::from_utf8(chunk).ok()
}

impl<'a> Source<'a> {
    pub(super) fn read(bytes: &'a [u8], token: &AtomicBool) -> Option<Self> {
        let n = bytes.len().div_ceil(BLOCK);
        // Charge each block's triangulated faces before joining the mesh.
        let used = AtomicUsize::new(0);
        let mut parts: Vec<_> = (0..n)
            .into_par_iter()
            .map(|i| Block::parse(block_text(bytes, i)?, None, &used, token))
            .collect::<Option<_>>()?;
        // Only blocks with relative indices need to be revisited. The
        // 96 MiB input bound puts declaration totals well within u32.
        let mut counts = [0u32; 3];
        let mut pending = vec![];
        for part in &mut parts {
            let prior = counts;
            counts = std::array::from_fn(|i| counts[i] + part.domains.declared[i]);
            if let Some(text) = part.pending.take() {
                pending.push((part, text, prior));
            }
        }
        if counts[0] as usize > MAX_VERTICES || counts[2] as usize > MAX_VERTICES {
            return None;
        }
        if !pending.is_empty() {
            pending
                .into_par_iter()
                .try_for_each(|(block, text, prior)| {
                    *block = Block::parse(text, Some(prior), &used, token)?;
                    Some(())
                })?;
        }
        if !parts.iter().all(|part| part.domains.matches(counts)) {
            return None;
        }
        Self::assemble(parts, counts)
    }

    fn assemble(mut parts: Vec<Block<'a>>, counts: [u32; 3]) -> Option<Self> {
        let mut positions = Vec::with_capacity(counts[0] as usize);
        let mut normals = Vec::with_capacity(counts[2] as usize);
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
            faces += p.faces.len();
        }
        (faces > 0).then_some(Self {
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
    // Position, texture coordinate and normal counts before the current line.
    declared: [u32; 3],
    max: [u32; 3],
    layout: Option<[bool; 2]>,
}

impl Domains {
    fn corner(&mut self, token: &str) -> Option<Vertex> {
        let position;
        let mut uv = 0;
        let mut normal = 0;
        if let Some((p, tail)) = token.split_once('/') {
            position = index(p, self.declared[0])?;
            if let Some((t, n)) = tail.split_once('/') {
                if !t.is_empty() {
                    uv = index(t, self.declared[1])?;
                }
                normal = index(n, self.declared[2])?;
            } else {
                uv = index(tail, self.declared[1])?;
            }
        } else {
            position = index(token, self.declared[0])?;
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
    fn matches(&self, counts: [u32; 3]) -> bool {
        self.layout
            .is_none_or(|layout| layout == [counts[1] != 0, counts[2] != 0])
            && self
                .max
                .into_iter()
                .zip(counts)
                .all(|(index, limit)| index <= limit)
    }
}

fn index(word: &str, declared: u32) -> Option<u32> {
    // Resolve into the same one-based representation as absolute
    // indices. A relative index may only refer to earlier declarations.
    let i = word.parse::<i32>().ok()?;
    match i {
        0 => None,
        1.. => Some(i as u32),
        _ => declared.checked_sub(i.unsigned_abs()).map(|i| i + 1),
    }
}

/// Keep original indices across materials so shared edges remain shared.
/// Diagnostics need authored winding, before rendering repairs the normals.
pub(in super::super) fn indexed(
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Option<super::super::diagnostics::Mesh> {
    use super::super::diagnostics::{Face, MAX_FACES, MAX_POINTS, Mesh};
    use glam::DVec3;
    let source = Source::read(bytes, cancel)?;
    if source.positions.len() > MAX_POINTS || source.faces > MAX_FACES {
        return None;
    }
    let point = |v: Vec3| DVec3::new(v.x.into(), v.y.into(), v.z.into());
    let mut faces = Vec::with_capacity(source.faces);
    for part in &source.parts {
        for face in &part.faces {
            let normal = if source.normals.is_empty() {
                None
            } else {
                let n = face
                    .iter()
                    .map(|v| point(source.normals[v.attribute as usize]))
                    .sum::<DVec3>();
                (n.is_finite() && n != DVec3::ZERO).then_some(n)
            };
            faces.push(Face {
                normal,
                corners: face.map(|v| v.position),
            });
        }
    }
    Some(Mesh {
        vertices: source.positions.into_iter().map(point).collect(),
        faces,
    })
}
