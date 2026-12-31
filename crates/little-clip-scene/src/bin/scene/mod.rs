//! Bounded geometry, material atlas and binary reply shared by the isolated
//! scene importers. Nothing is published until the entire import succeeds.
#![forbid(unsafe_code)]
mod materials;
mod metadata;
pub(crate) use materials::{Maps, Material, picture_bytes};
pub(crate) use metadata::Header;
use std::io::{self, Read, Write};

const MAX_BYTES: u64 = 96 << 20;
pub(crate) const MAX_FACES: usize = 1_000_000;

pub(crate) struct Scene {
    pub header: Header,
    pub maps: Maps,
    pub faces: Vec<[f32; 12]>,
    instances: usize,
}

pub(crate) fn read(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Source exceeds the scene budget".into());
    }
    Ok(bytes)
}

impl Scene {
    pub fn new(name: &str, source: &[u8]) -> Result<Self, String> {
        Ok(Self {
            header: Header::new(name, source)?,
            maps: Maps::default(),
            faces: Vec::new(),
            instances: 0,
        })
    }

    pub fn begin_mesh(&mut self) -> Result<(), String> {
        self.instances += 1;
        if self.instances > 32_768 {
            return Err("Scene exceeds the mesh instance budget".into());
        }
        Ok(())
    }

    pub fn triangle(
        &mut self,
        points: [[f32; 3]; 3],
        material: &Material,
        uv: Option<[[f32; 2]; 3]>,
    ) -> Result<(), String> {
        if self.faces.len() >= MAX_FACES {
            return Err("Scene exceeds the triangle budget".into());
        }
        // A map can first appear after an untextured mesh. Keep the UV
        // array aligned with triangle indices without allocating it for
        // scenes that never reference a texture.
        if self.maps.image.is_some() && self.maps.coords.is_empty() {
            self.maps.coords.resize(self.faces.len(), [0.; 6]);
        }
        let mut face = [0.; 12];
        face[..9].copy_from_slice(points.as_flattened());
        face[9..].copy_from_slice(&self.maps.color(material, uv));
        self.faces.push(face);
        Ok(())
    }

    pub fn write(&self, mut out: impl Write) -> io::Result<()> {
        self.header
            .write(&mut out, self.faces.len(), self.maps.image.is_some())?;
        write_floats(&mut out, &self.faces)?;
        if let Some(image) = &self.maps.image {
            out.write_all(image)?;
            write_floats(&mut out, &self.maps.coords)?;
        }
        out.flush()
    }
}

fn write_floats<const N: usize>(out: &mut impl Write, data: &[[f32; N]]) -> io::Result<()> {
    #[cfg(target_endian = "little")]
    {
        out.write_all(bytemuck::cast_slice(data.as_flattened()))
    }
    #[cfg(target_endian = "big")]
    {
        for n in data.as_flattened() {
            out.write_all(&n.to_le_bytes())?;
        }
        Ok(())
    }
}
