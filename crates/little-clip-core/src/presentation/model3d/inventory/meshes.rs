use super::*;

#[derive(Default)]
pub(super) struct Polygons {
    pub faces: u64,
    triangles: u64,
    topology: Option<&'static str>,
    incomplete: bool,
}

impl Polygons {
    pub fn add(&mut self, n: usize) {
        self.faces += 1;
        let label = match n {
            0..=2 => {
                self.incomplete = true;
                return;
            }
            3 => "Triangles",
            4 => "Quads",
            _ => "N-gons",
        };
        self.triangles += (n - 2) as u64;
        self.topology = Some(match self.topology {
            Some(t) if t != label => "Mixed",
            _ => label,
        });
    }
    pub fn apply(self, out: &mut Inventory) {
        if self.faces > 0 {
            out.faces = Some(self.faces);
            if !self.incomplete {
                out.triangles = Some(self.triangles);
                out.topology = self.topology.unwrap_or_default();
            }
        }
    }
}

/// Binary STL stores exactly one triangle per 50-byte record. For ASCII STL
/// and OBJ only count complete sources, never promote a prefix to a file total.
pub(super) fn lines(
    kind: Format,
    file: &mut File,
    size: u64,
    cancel: &AtomicBool,
    out: &mut Inventory,
) -> Result<()> {
    if kind == Format::Stl && size >= 84 {
        let mut bytes = [0; 4];
        file.read_exact_at(&mut bytes, 80).map_err(err)?;
        let faces = u64::from(u32::from_le_bytes(bytes));
        if size == 84 + 50 * faces {
            out.faces = Some(faces);
            out.triangles = Some(faces);
            out.topology = "Triangles";
            out.vertices = Some(faces * 3);
            return Ok(());
        }
    }
    if size > 8 << 20 {
        return Ok(());
    }
    let (bytes, _) = read_held_snapshot(file, 8 << 20).map_err(err)?;
    let (mut v, mut o) = (0u64, 0u64);
    let mut polys = Polygons::default();
    let (mut color, mut uv) = (false, false);
    for (i, line) in bytes.split(|b| *b == b'\n').enumerate() {
        if i % 4096 == 0 && cancel.load(Ordering::Relaxed) {
            return Err("Mesh count cancelled".into());
        }
        let mut parts = line
            .split(|c| *c == b'#')
            .next()
            .unwrap_or_default()
            .split(u8::is_ascii_whitespace)
            .filter(|s| !s.is_empty());
        let tag = parts.next().unwrap_or_default();
        match (kind, tag) {
            (Format::Obj, b"v") => {
                v += 1;
                color |= matches!(parts.count(), 6 | 7);
            }
            (Format::Obj, b"vt") => uv = true,
            (Format::Obj, b"f") => polys.add(parts.count()),
            (Format::Stl, b"vertex") => v += 1,
            (Format::Stl, b"facet") => polys.add(3),
            (Format::Obj, b"o") | (Format::Stl, b"solid") => o += 1,
            _ => {}
        }
    }
    if v > 0 {
        out.vertices = Some(v);
        out.faces = Some(polys.faces);
        polys.apply(out);
        if kind == Format::Obj {
            out.colors = Some(color);
            out.uv_sets = Some(u64::from(uv));
        }
        out.objects = (o > 0).then_some(o);
    }
    Ok(())
}
