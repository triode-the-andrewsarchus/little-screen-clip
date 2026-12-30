//! Bounded expansion of in-document block instances and saved dimension drawings.
use super::{Drawing, Entity, Transform, Vec3, number, point, value};
use std::collections::HashMap;
type Row<'a> = Vec<(i16, &'a str)>;

#[derive(Default)]
pub(super) struct Library<'a> {
    definitions: HashMap<String, Block<'a>>,
    current: Option<String>,
    saved: usize,
    pub section: &'a str,
}
struct Block<'a> {
    origin: Vec3,
    rows: Vec<Row<'a>>,
}

impl<'a> Library<'a> {
    pub fn push(&mut self, row: &mut Row<'a>, drawing: &mut Drawing) -> Result<(), String> {
        let Some(&(0, kind)) = row.first() else {
            return Ok(());
        };
        match kind {
            "SECTION" => self.section = value(row, 2).unwrap_or_default(),
            "ENDSEC" => {
                self.section = "";
                self.current = None;
            }
            _ if self.section == "BLOCKS" => self.save(kind, row)?,
            _ if self.section == "ENTITIES" => drawing.entity(row, self, 0)?,
            _ => (),
        }
        Ok(())
    }

    fn save(&mut self, kind: &str, row: &mut Row<'a>) -> Result<(), String> {
        self.saved += row.len();
        if self.saved > 500_000 {
            return Err("DXF block library exceeds the preview budget".into());
        }
        if kind == "BLOCK" {
            let name = value(row, 2).unwrap_or_default().to_ascii_uppercase();
            self.current = Some(name.clone());
            let origin = if value(row, 10).is_some() {
                point(row, 0)?
            } else {
                Vec3::ZERO
            };
            self.definitions.insert(
                name,
                Block {
                    origin,
                    rows: vec![],
                },
            );
        } else if kind == "ENDBLK" {
            self.current = None;
        } else if let Some(block) = self
            .current
            .as_ref()
            .and_then(|k| self.definitions.get_mut(k))
        {
            block.rows.push(std::mem::take(row));
        }
        Ok(())
    }

    pub fn place(
        &self,
        drawing: &mut Drawing,
        row: &Entity<'_>,
        depth: usize,
    ) -> Result<(), String> {
        if depth >= 12 {
            return Err("Recursive or deeply nested DXF block".into());
        }
        let Some(block) =
            value(row, 2).and_then(|key| self.definitions.get(&key.to_ascii_uppercase()))
        else {
            drawing.skipped += 1;
            return Ok(());
        };
        let parent = drawing.transform;
        let grid = Placement::parse(row)?;
        for r in 0..grid.rows {
            for c in 0..grid.cols {
                drawing.instances += 1;
                if drawing.instances > 32_768 {
                    return Err("Too many DXF instances".into());
                }
                drawing.transform = parent.compose(grid.at(block.origin, c, r));
                for item in &block.rows {
                    drawing.entity(item, self, depth + 1)?;
                }
            }
        }
        drawing.transform = parent;
        Ok(())
    }
}

struct Placement {
    shift: Vec3,
    scale: Vec3,
    angle: f32,
    spacing: [f32; 2],
    cols: usize,
    rows: usize,
}
impl Placement {
    fn parse(row: &Entity<'_>) -> Result<Self, String> {
        let dimension = value(row, 0) == Some("DIMENSION");
        let read = |code, default| number(value(row, code).unwrap_or(default));
        // Dimension blocks already use world coordinates. Definition points are
        // measurements, not INSERT translations, scales or array counts.
        if dimension {
            return Ok(Self {
                shift: Vec3::ZERO,
                scale: Vec3::new(1., 1., 1.),
                angle: 0.,
                spacing: [0.; 2],
                rows: 1,
                cols: 1,
            });
        }
        let count = |code| {
            value(row, code)
                .unwrap_or("1")
                .parse::<usize>()
                .ok()
                .filter(|v| *v > 0)
                .ok_or("Invalid DXF array count")
        };
        Ok(Self {
            shift: point(row, 0)?,
            scale: Vec3::new(read(41, "1")?, read(42, "1")?, read(43, "1")?),
            angle: read(50, "0")?.to_radians(),
            spacing: [read(44, "0")?, read(45, "0")?],
            cols: count(70)?,
            rows: count(71)?,
        })
    }
    fn at(&self, origin: Vec3, col: usize, row: usize) -> Transform {
        let (s, c) = self.angle.sin_cos();
        let x = Vec3::new(c, s, 0.);
        let y = Vec3::new(-s, c, 0.);
        let offset = x.scale(col as f32 * self.spacing[0]) + y.scale(row as f32 * self.spacing[1]);
        let mut transform = Transform([
            x.scale(self.scale.x),
            y.scale(self.scale.y),
            Vec3::new(0., 0., self.scale.z),
            self.shift + offset,
        ]);
        transform.0[3] = transform.0[3] - transform.direction(origin);
        transform
    }
}
