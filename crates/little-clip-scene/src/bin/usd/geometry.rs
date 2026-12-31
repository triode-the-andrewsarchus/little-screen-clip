//! Match the specialist's saved mesh cage and fixed primitive tessellation.
//! UVs indexed by face corner must follow the same fan and winding as points.
use super::Result;
use crate::scene::{Material, Scene};
use openusd::{gf, tf, usd};
use openusd_schemas::geom;

pub(super) struct Shape<'a> {
    pub scene: &'a mut Scene,
    pub material: Material,
    pub matrix: gf::Mat4d,
    pub axis: geom::UpAxis,
    pub units: f64,
    pub time: usd::TimeCode,
}

impl Shape<'_> {
    fn point(&self, point: gf::Vec3d) -> [f32; 3] {
        let p = self.matrix.transform_affine(point);
        let coords = match self.axis {
            geom::UpAxis::Y => [p.x, p.y, p.z],
            geom::UpAxis::Z => [p.x, p.z, -p.y],
        };
        coords.map(|v| (v * self.units) as f32)
    }

    pub fn emit(&mut self, prim: &usd::Prim, kind: &str) -> Result<()> {
        let left = prim
            .attribute("orientation")
            .get::<tf::Token>()?
            .is_some_and(|v| v.as_str() == "leftHanded");
        let flip = left != (self.matrix.determinant3() < 0.);
        let value = |name: &str| -> Result<f64> {
            Ok(prim
                .attribute(name)
                .get_at::<f64>(self.time)?
                .ok_or("Missing USD dimension")?)
        };
        match kind {
            "Mesh" => self.mesh(prim, flip),
            "Cube" => self.cube(value("size")? / 2., flip),
            "Sphere" => self.round(Profile::Sphere, value("radius")?, 0, flip),
            "Cone" | "Cylinder" => {
                let axis = prim
                    .attribute("axis")
                    .get::<tf::Token>()?
                    .unwrap_or_default();
                let rotation = match axis.as_str() {
                    "X" => 1,
                    "Y" => 2,
                    _ => 0,
                };
                let profile = Profile::Axial {
                    half: value("height")? / 2.,
                    cone: kind == "Cone",
                };
                self.round(profile, value("radius")?, rotation, flip)
            }
            _ => Err("Unsupported USD shape".into()),
        }
    }

    fn mesh(&mut self, prim: &usd::Prim, flip: bool) -> Result<()> {
        let Mesh {
            points,
            sizes,
            indices,
        } = Mesh::read(prim, self.time)?;
        let points: Vec<_> = points.into_iter().map(|p| self.point(p.into())).collect();
        let uv = if self.material.tile.is_some() {
            UVs::read(prim, self.time, &indices)?
        } else {
            None
        };
        let mut offset = 0_usize;
        for size in sizes {
            if size < 3 || size as usize > indices.len() - offset {
                return Err("Invalid USD face size".into());
            }
            let end = offset + size as usize;
            for i in offset + 1..end - 1 {
                let corners = if flip {
                    [i + 1, i, offset]
                } else {
                    [offset, i, i + 1]
                };
                let vertices = corners.map(|c| indices[c] as usize);
                let coords = uv.as_ref().map(|map| map.triangle(corners, vertices));
                self.scene
                    .triangle(vertices.map(|v| points[v]), &self.material, coords)?;
            }
            offset = end;
        }
        if offset != indices.len() {
            return Err("Excess USD face indices".into());
        }
        Ok(())
    }

    fn triangle(&mut self, mut points: [[f32; 3]; 3], flip: bool) -> Result<()> {
        if flip {
            points.swap(0, 2)
        }
        self.scene.triangle(points, &self.material, None)?;
        Ok(())
    }

    fn cube(&mut self, s: f64, flip: bool) -> Result<()> {
        let corners = [
            [-s, -s, -s],
            [s, -s, -s],
            [s, s, -s],
            [-s, s, -s],
            [-s, -s, s],
            [s, -s, s],
            [s, s, s],
            [-s, s, s],
        ]
        .map(|p| self.point(p.into()));
        for [a, b, c, d] in [
            [3, 2, 1, 0],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ] {
            self.triangle([corners[a], corners[b], corners[c]], flip)?;
            self.triangle([corners[a], corners[c], corners[d]], flip)?;
        }
        Ok(())
    }

    fn round(&mut self, profile: Profile, radius: f64, rotation: usize, flip: bool) -> Result<()> {
        use std::f64::consts::PI;
        const SIDES: usize = 24;
        let mut last = [[0.; 3]; SIDES];
        let steps = match profile {
            Profile::Sphere => 12,
            Profile::Axial { .. } => 3,
        };
        for level in 0..=steps {
            let (z, r) = match profile {
                Profile::Sphere => {
                    let (sin, cos) = (level as f64 * PI / 12. - PI / 2.).sin_cos();
                    (radius * sin, radius * cos)
                }
                Profile::Axial { half, cone } => {
                    let rim = level == 1 || (level == 2 && !cone);
                    (
                        if level < 2 { -half } else { half },
                        if rim { radius } else { 0. },
                    )
                }
            };
            let ring = std::array::from_fn(|i| {
                let (sin, cos) = (i as f64 * PI / 12.).sin_cos();
                let mut p = [r * cos, r * sin, z];
                p.rotate_right(rotation);
                self.point(p.into())
            });
            if level > 0 {
                for i in 0..SIDES {
                    let j = (i + 1) % SIDES;
                    self.triangle([last[i], last[j], ring[i]], flip)?;
                    self.triangle([ring[i], last[j], ring[j]], flip)?;
                }
            }
            last = ring;
        }
        Ok(())
    }
}

struct Mesh {
    points: Vec<gf::Vec3f>,
    sizes: Vec<i32>,
    indices: Vec<i32>,
}

impl Mesh {
    fn read(prim: &usd::Prim, time: usd::TimeCode) -> Result<Self> {
        let points = prim
            .attribute("points")
            .get_at::<Vec<gf::Vec3f>>(time)?
            .ok_or("Missing USD points")?;
        let sizes = prim
            .attribute("faceVertexCounts")
            .get_at::<Vec<i32>>(time)?
            .ok_or("Missing USD face sizes")?;
        let indices = prim
            .attribute("faceVertexIndices")
            .get_at::<Vec<i32>>(time)?
            .ok_or("Missing USD face indices")?;
        if sizes.is_empty() || indices.len() > 3_000_000 || points.len() > 2_000_000 {
            return Err("Invalid or oversized USD mesh".into());
        }
        if indices.iter().any(|&i| i as usize >= points.len()) {
            return Err("Vertex outside USD mesh".into());
        }
        Ok(Self {
            points,
            sizes,
            indices,
        })
    }
}

enum Profile {
    Sphere,
    Axial { half: f64, cone: bool },
}

struct UVs {
    corners: bool,
    coordinates: Vec<gf::Vec2f>,
}

impl UVs {
    fn read(prim: &usd::Prim, time: usd::TimeCode, indices: &[i32]) -> Result<Option<Self>> {
        let Some(st) = geom::Primvar::from_attribute(prim.attribute("primvars:st")) else {
            return Ok(None);
        };
        let Some(coordinates) = st.flattened::<Vec<gf::Vec2f>>(time)? else {
            return Ok(None);
        };
        let corners = st.interpolation()? == geom::Interpolation::FaceVarying;
        let count = coordinates.len();
        let complete = if corners {
            count >= indices.len()
        } else {
            indices.iter().all(|&i| (i as usize) < count)
        };
        Ok(complete.then_some(Self {
            corners,
            coordinates,
        }))
    }

    fn triangle(&self, corners: [usize; 3], vertices: [usize; 3]) -> [[f32; 2]; 3] {
        let indices = if self.corners { corners } else { vertices };
        indices.map(|i| self.coordinates[i].into())
    }
}
