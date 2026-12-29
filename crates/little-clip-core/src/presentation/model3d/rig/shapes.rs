//! Retain a bounded wireframe per visual or collision shape, in link space.
use super::{
    robot::{child, field, numbers, pose, vector},
    *,
};
use crate::file_source::FileSource;
use roxmltree::Node;
use std::fs::File;

pub(super) struct Builder<'a> {
    pub rig: Rig,
    pub geometry: Geometry,
    pub token: &'a AtomicBool,
    open: &'a mut dyn FnMut(&str) -> Option<File>,
    bytes_left: usize,
    files_left: usize,
    remaining: usize,
}

impl<'a> Builder<'a> {
    pub fn new(open: &'a mut dyn FnMut(&str) -> Option<File>, token: &'a AtomicBool) -> Self {
        Self {
            rig: Rig::default(),
            geometry: Geometry::default(),
            token,
            open,
            bytes_left: 24 << 20,
            files_left: 32,
            remaining: MAX_STROKES,
        }
    }

    pub fn finish(mut self) -> Result<Geometry> {
        let count = self
            .rig
            .joints
            .iter()
            .filter(|j| j.limits.is_some())
            .count();
        self.geometry.details.add(
            "Assembly",
            format!("{} links · {count} movable joints", self.rig.joints.len()),
        );
        if !self.rig.visual && !self.rig.collision {
            self.geometry
                .details
                .add("Geometry", "No supported shapes · displaying link origins");
        }
        self.rig.geometry(self.geometry)
    }

    pub fn shapes(&mut self, link: Node<'_, '_>, j: &mut Joint) -> Result<()> {
        for node in link
            .children()
            .filter(|n| n.has_tag_name("visual") || n.has_tag_name("collision"))
        {
            let collision = node.has_tag_name("collision");
            let Some(g) = child(node, "geometry").and_then(|n| n.children().find(Node::is_element))
            else {
                continue;
            };
            let color = if collision {
                [248, 156, 48]
            } else {
                material(node).unwrap_or([85, 195, 218])
            };
            let mut pen = Pen {
                local: pose(node)?,
                color,
                lines: Vec::new(),
            };
            if g.has_tag_name("mesh") {
                let name = field(g, "filename")
                    .or_else(|| field(g, "uri"))
                    .unwrap_or("");
                let scale = vector(field(g, "scale").unwrap_or("1 1 1"))?;
                let status = match self.mesh(name, scale, &mut pen) {
                    Ok(()) => "Loaded mesh",
                    Err(_) => "Missing or unsupported mesh",
                };
                self.geometry.details.add(status, name);
            } else if !pen.primitive(g)? {
                self.geometry
                    .details
                    .add("Unsupported shape", g.tag_name().name());
            }
            if !pen.lines.is_empty() {
                self.remaining = self
                    .remaining
                    .checked_sub(pen.lines.len())
                    .ok_or("Robot wireframe exceeds preview budget")?;
                self.rig.collision |= collision;
                self.rig.visual |= !collision;
                j.shapes.push(Shape {
                    collision,
                    lines: pen.lines,
                });
            }
        }
        Ok(())
    }

    fn mesh(&mut self, name: &str, scale: Vec3, pen: &mut Pen) -> Result<()> {
        let path = crate::kernel_interface::DocumentResources::relative(name)
            .map_err(|e| e.to_string())?;
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .ok_or("No mesh extension")?;
        if !matches!(ext.to_ascii_lowercase().as_str(), "stl" | "ply") {
            return Err("Unsupported robot mesh format".into());
        }
        self.files_left = self
            .files_left
            .checked_sub(1)
            .ok_or("Too many referenced meshes")?;
        let mut file = (self.open)(name).ok_or("Missing resource")?;
        let source = FileSource::capture_file(&file)?;
        let bytes = super::super::inputs::bounded(&mut file, self.bytes_left.min(8 << 20))?;
        self.bytes_left -= bytes.len();
        source.check_file(&file)?;
        let mesh = super::super::Model3d::load_bytes(&bytes, ext, String::new())?;
        if mesh.triangles.is_empty() {
            return Err("Mesh has no faces".into());
        }
        let n = (self.remaining / 3).clamp(1, 2048);
        let scaled = |v: Vec3| Vec3::new(v.x * scale.x, v.y * scale.y, v.z * scale.z);
        for t in mesh
            .triangles
            .iter()
            .step_by(mesh.triangles.len().div_ceil(n))
        {
            let [a, b, c] = [t.v1, t.v2, t.v3].map(scaled);
            pen.line(a, b);
            pen.line(b, c);
            pen.line(c, a);
        }
        Ok(())
    }
}

fn material(node: Node<'_, '_>) -> Option<[u8; 3]> {
    let mat = child(node, "material")?;
    let value = child(mat, "color")
        .and_then(|c| c.attribute("rgba"))
        .or_else(|| field(mat, "diffuse"))?;
    let [r, g, b, _] = numbers(value).ok()?;
    Some([r, g, b].map(|c| (c * 255.) as u8))
}

struct Pen {
    local: Transform,
    color: [u8; 3],
    lines: Vec<Mark>,
}
impl Pen {
    fn line(&mut self, a: Vec3, b: Vec3) {
        self.lines.push(Mark {
            start: self.local.point(a),
            end: Some(self.local.point(b)),
            color: Some(self.color),
        })
    }
    fn ring(&mut self, u: Vec3, v: Vec3, center: Vec3, r: f32) {
        let mut last = center + u.scale(r);
        for i in 1..=24 {
            let (sin, cos) = (std::f32::consts::TAU * i as f32 / 24.).sin_cos();
            let p = center + u.scale(r * cos) + v.scale(r * sin);
            self.line(last, p);
            last = p;
        }
    }
    fn cuboid(&mut self, half: Vec3) {
        let p = |i: usize| {
            Vec3::new(
                if i & 1 == 0 { -half.x } else { half.x },
                if i & 2 == 0 { -half.y } else { half.y },
                if i & 4 == 0 { -half.z } else { half.z },
            )
        };
        for i in 0..8 {
            for axis in [1, 2, 4] {
                if i & axis == 0 {
                    self.line(p(i), p(i | axis));
                }
            }
        }
    }
    fn primitive(&mut self, node: Node<'_, '_>) -> Result<bool> {
        let get = |name| field(node, name).ok_or_else(|| format!("Missing robot {name}"));
        match node.tag_name().name() {
            "box" => self.cuboid(vector(get("size")?)?.scale(0.5)),
            "cylinder" => {
                let r = number(get("radius")?)?;
                let half = Z.scale(number(get("length")?)? * 0.5);
                self.ring(X, Y, half, r);
                self.ring(X, Y, half.scale(-1.), r);
                for i in 0..8 {
                    let (s, c) = (std::f32::consts::FRAC_PI_4 * i as f32).sin_cos();
                    let p = Vec3::new(c * r, s * r, 0.);
                    self.line(p - half, p + half);
                }
            }
            "sphere" => {
                let r = number(get("radius")?)?;
                self.ring(X, Y, Vec3::ZERO, r);
                self.ring(X, Z, Vec3::ZERO, r);
                self.ring(Y, Z, Vec3::ZERO, r);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
