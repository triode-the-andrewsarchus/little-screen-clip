//! Passive level-package inspection. Only map and image resources are read.
//! Never extract files, mount game data, interpret scripts or resolve base games.
mod mesh;
mod navigation;
pub use navigation::navigation;
mod package;
#[cfg(test)]
mod tests;
mod texture;
mod valve;
mod vpk;
mod wad;
pub(super) use vpk::{material, read_vpk};

use super::{AtomicBool, File, ImageThumbnail, Inspection, Ordering, Report, Visual};
use std::sync::atomic::AtomicU64;

mod inventory;
pub use inventory::{MapDetails, Minecraft, Properties, export_platforms, inventory};

pub struct Levels {
    pub generation: u64,
    pub maps: Vec<Plan>,
    pub textures: Vec<Texture>,
}

pub struct Texture {
    pub row: usize,
    pub image: ImageThumbnail,
}

type Point = [f32; 2];
pub struct Plan {
    pub row: usize,
    pub edges: Vec<[Point; 2]>,
    pub min: Point,
    pub max: Point,
}

impl Levels {
    pub fn heap_bytes(&self) -> usize {
        size_of::<Self>()
            + self.maps.capacity() * size_of::<Plan>()
            + self.textures.capacity() * size_of::<Texture>()
            + self
                .maps
                .iter()
                .map(|m| m.edges.capacity() * size_of::<[Point; 2]>())
                .sum::<usize>()
            + self
                .textures
                .iter()
                .map(|t| t.image.premultiplied_rgba.capacity())
                .sum::<usize>()
    }
}

impl Plan {
    fn new(row: usize) -> Self {
        Self {
            row,
            edges: vec![],
            min: [f32::MAX; 2],
            max: [f32::MIN; 2],
        }
    }
    fn edge(&mut self, a: Point, b: Point) -> Option<()> {
        if a == b {
            return Some(());
        }
        for p in [a, b] {
            for (i, v) in p.into_iter().enumerate() {
                if !(-1.0e8..=1.0e8).contains(&v) {
                    return None;
                }
                self.min[i] = self.min[i].min(v);
                self.max[i] = self.max[i].max(v);
            }
        }
        self.edges.push([a, b]);
        Some(())
    }
}

struct Catalog<'a> {
    report: Report,
    view: Levels,
    token: &'a AtomicBool,
    bytes: usize,
    pixels: usize,
    lines: usize,
    attempts: usize,
    sounds: usize,
    models: usize,
    textures: usize,
    map_files: usize,
}

impl Catalog<'_> {
    fn check(&self) -> Result<(), String> {
        if self.token.load(Ordering::Relaxed) {
            Err("Level preview cancelled".into())
        } else {
            Ok(())
        }
    }

    fn reserve(&mut self, size: usize, map: bool) -> bool {
        let room = if map {
            self.view.maps.len() < 64 && self.lines > 0 && size <= 16 << 20
        } else {
            self.view.textures.len() < 64 && self.pixels > 0 && size <= 4 << 20
        };
        if !room || size > self.bytes || self.attempts == 0 {
            self.report.limited = true;
            return false;
        }
        self.bytes -= size;
        self.attempts -= 1;
        true
    }
    fn plan(&mut self, row: usize, format: &str, mut plan: Plan) {
        if plan.edges.is_empty() {
            return;
        }
        let limit = self.lines.min(32768);
        if plan.edges.len() >= limit {
            self.report.limited = true;
            plan.edges.truncate(limit);
        }
        self.lines -= plan.edges.len();
        let r = &mut self.report.rows[row];
        r.value = format!("{format} · {} edges", plan.edges.len());
        r.detail += &format!(
            "\nPlan view · X {:.1}…{:.1} · Y {:.1}…{:.1}",
            plan.min[0], plan.max[0], plan.min[1], plan.max[1]
        );
        self.view.maps.push(plan);
    }
}

fn catalog<'a>(ext: &str, token: &'a AtomicBool) -> Catalog<'a> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    Catalog {
        report: Report::new(format!("{} · level resources", ext.to_ascii_uppercase())),
        view: Levels {
            generation: NEXT.fetch_add(1, Ordering::Relaxed),
            maps: vec![],
            textures: vec![],
        },
        token,
        bytes: 64 << 20,
        pixels: 24 << 20,
        lines: 131072,
        attempts: 256,
        sounds: 0,
        models: 0,
        textures: 0,
        map_files: 0,
    }
}

pub(super) fn read(file: &mut File, ext: &str, token: &AtomicBool) -> Result<Inspection, String> {
    let mut c = catalog(ext, token);
    match ext {
        "wad" => wad::read(file, &mut c)?,
        "bsp" | "vmf" => valve::read(file, ext, &mut c)?,
        _ => package::read(file, &mut c)?,
    }
    if c.report.rows.is_empty() {
        return Err("Empty level package".into());
    }
    if c.report.summary.is_empty() {
        c.report.summary = format!(
            "Resources {} · Maps {} · Plans {} · Models {} · Sounds {} · Textures {} ({} shown)",
            c.report.rows.len(),
            c.map_files,
            c.view.maps.len(),
            c.models,
            c.sounds,
            c.textures,
            c.view.textures.len()
        );
    }
    c.report.visual = Visual::Levels(Box::new(c.view));
    Ok(Inspection {
        report: c.report,
        image: None,
    })
}
