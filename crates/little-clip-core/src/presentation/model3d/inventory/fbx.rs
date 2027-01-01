//! Binary node layout follows ufbx's ufbxi_binary_parse_node. Walk only
//! Objects and Geometry, skipping all vertex payloads and embedded resources.
use super::*;
use std::io::Read;

struct Node<'a> {
    name: &'a [u8],
    properties: &'a [u8],
    children: std::ops::Range<usize>,
}

fn word(bytes: &[u8]) -> usize {
    let mut w = [0; 8];
    w[..bytes.len()].copy_from_slice(bytes);
    u64::from_le_bytes(w) as usize
}

fn node(bytes: &[u8], at: usize, end: usize, width: usize) -> Result<Option<Node<'_>>> {
    let remaining = bytes.get(at..end).ok_or("Invalid FBX range")?;
    let header = remaining.get(..3 * width + 1).ok_or("Truncated FBX node")?;
    let next = word(&header[..width]);
    let n = header[3 * width] as usize;
    if next == 0 && n == 0 {
        return Ok(None);
    }
    let properties = word(&header[2 * width..3 * width]);
    let start = at + header.len();
    let name_end = start + n;
    let content = name_end
        .checked_add(properties)
        .ok_or("Excessive FBX property data")?;
    if next > end || content > next {
        return Err("Invalid FBX record length".into());
    }
    Ok(Some(Node {
        name: &bytes[start..name_end],
        properties: &bytes[name_end..content],
        children: content..next,
    }))
}

#[derive(Default)]
struct Counts {
    meshes: u64,
    materials: u64,
    vertices: u64,
    polys: super::meshes::Polygons,
    clips: u64,
    textures: u64,
    colors: bool,
    tangents: bool,
    index_bytes: usize,
}

pub(super) fn read(data: &[u8], token: &AtomicBool, out: &mut Inventory) -> Result<()> {
    if !data.starts_with(b"Kaydara FBX Binary  \0\x1a\0") {
        return Ok(());
    }
    let version = word(data.get(23..27).ok_or("Truncated FBX version")?);
    out.version = version.to_string();
    let width = if version >= 7500 { 8 } else { 4 };
    let mut counts = Counts::default();
    let mut stack = vec![(27..data.len(), 0u8)];
    let mut remaining = 65_536usize;
    while let Some((range, depth)) = stack.pop() {
        let mut at = range.start;
        while at < range.end {
            if token.load(Ordering::Relaxed) || remaining == 0 {
                return Err("FBX inventory interrupted".into());
            }
            remaining -= 1;
            let Some(n) = node(data, at, range.end, width)? else {
                break;
            };
            at = n.children.end;
            match (depth, n.name) {
                (0, b"Objects") | (1, b"Geometry") => stack.push((n.children, depth + 1)),
                (1, b"Material") => counts.materials += 1,
                (1, b"AnimationStack") => counts.clips += 1,
                (1, b"Texture") => counts.textures += 1,
                (2, b"LayerElementColor") => counts.colors = true,
                (2, b"LayerElementTangent") => counts.tangents = true,
                (2, b"Vertices") => counts.positions(n.properties)?,
                (2, b"PolygonVertexIndex") => counts.polygons(n.properties)?,
                _ => {}
            }
        }
    }
    if counts.meshes > 0 {
        out.objects = Some(counts.meshes);
        out.vertices = Some(counts.vertices);
        counts.polys.apply(out);
        out.clips = Some(counts.clips);
        out.textures = Some(counts.textures);
        out.colors = Some(counts.colors);
        out.tangents = Some(counts.tangents);
        out.materials = Some(counts.materials);
    }
    Ok(())
}

impl Counts {
    fn positions(&mut self, data: &[u8]) -> Result<()> {
        let [b'd' | b'f', length @ ..] = data else {
            return Err("Missing FBX position array".into());
        };
        let n = word(length.get(..4).ok_or("Missing FBX position length")?);
        if !n.is_multiple_of(3) {
            return Err("Incomplete FBX position".into());
        }
        self.vertices += (n / 3) as u64;
        self.meshes += 1;
        Ok(())
    }

    // Negative indices end a polygon. Its corner count alone is insufficient
    // for models containing quads. Bound aggregate decompression across meshes.
    fn polygons(&mut self, data: &[u8]) -> Result<()> {
        if data.len() < 13 || data[0] != b'i' {
            return Err("Invalid FBX index array".into());
        }
        let count = word(&data[1..5]);
        if count > (MAX_INDEX - self.index_bytes) / 4 {
            return Err("Large FBX polygon index".into());
        }
        let size = count * 4;
        self.index_bytes += size;
        let data_end = word(&data[9..13])
            .checked_add(13)
            .ok_or("Excessive FBX index length")?;
        let source = data.get(13..data_end).ok_or("Truncated FBX index array")?;
        let mut expanded = Vec::new();
        let bytes = match word(&data[5..9]) {
            0 => source,
            1 => {
                flate2::read::ZlibDecoder::new(source)
                    .take(size as u64 + 1)
                    .read_to_end(&mut expanded)
                    .map_err(err)?;
                &expanded
            }
            _ => return Err("Unsupported FBX index encoding".into()),
        };
        if bytes.len() != size {
            return Err("Incomplete FBX polygon index".into());
        }
        let mut corners = 0;
        for index in bytes.as_chunks::<4>().0 {
            corners += 1;
            if index[3] & 0x80 != 0 {
                self.polys.add(corners);
                corners = 0;
            }
        }
        if corners != 0 {
            return Err("Incomplete FBX polygon".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polygon_counts_follow_end_markers_not_triangle_assumptions() {
        let mut counts = Counts::default();
        let mut bytes = b"i\x07\0\0\0\0\0\0\0\x1c\0\0\0".to_vec();
        for i in [0i32, 1, 2, !3, 4, 5, !6] {
            bytes.extend(i.to_le_bytes())
        }
        counts.polygons(&bytes).unwrap();
        assert_eq!(counts.polys.faces, 2);
        let mut out = Inventory::default();
        std::mem::take(&mut counts.polys).apply(&mut out);
        assert_eq!(out.triangles, Some(3));
        assert_eq!(out.topology, "Mixed");
        assert!(counts.polygons(&bytes[..bytes.len() - 1]).is_err());
        bytes[1..5].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(counts.polygons(&bytes).is_err());
    }

    #[test]
    fn reject_wrapping_or_backward_node_offsets() {
        let mut data = [0u8; 32];
        data[0] = 1;
        assert!(node(&data, 0, 32, 4).is_err());
        data[0] = 32;
        data[16..24].fill(255);
        assert!(node(&data, 0, 32, 8).is_err());
    }
}
