//! Read-only Minecraft data inspection from a retained source. No asset lookups,
//! scripts or extraction. The map studio handles live Java terrain separately.
mod bedrock;
mod nbt;
mod region;
mod structure;

#[cfg(test)]
mod tests;

use super::{Inspection, Report, Visual, bytes};
use std::{
    fs::File,
    io::Read,
    sync::atomic::{AtomicBool, Ordering},
};

/// Palette indices also identify records in the containing report.
pub struct Block {
    pub pos: [i32; 3],
    pub row: usize,
    /// Negative then positive adjacency bits in X, Y and Z order.
    pub neighbors: u8,
}

pub struct Voxel {
    pub generation: u64,
    pub blocks: Vec<Block>,
    pub colors: Vec<[u8; 3]>,
    pub min: [i32; 3],
    pub max: [i32; 3],
    pub step: i32,
}

impl Voxel {
    pub(super) fn heap_bytes(&self) -> usize {
        self.blocks.capacity() * size_of::<Block>() + self.colors.capacity() * 3
    }
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Minecraft preview cancelled".into());
    }
    Ok(())
}

pub(super) fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    check(cancel)?;
    match ext {
        "mcpack" | "mcaddon" | "mcworld" | "mctemplate" => bedrock::read(file, ext, cancel),
        "mcr" => region::read(file, cancel),
        _ => {
            let input = bytes(file, 32 << 20)?;
            let decoded = nbt::decode(&input, 32 << 20, cancel)?;
            let root = nbt::parse(&decoded, cancel)?;
            let report = if ext == "nbt" {
                nbt::tree(&root, cancel)?
            } else {
                structure::read(&root, ext, cancel)?
            };
            Ok(Inspection {
                report,
                image: None,
            })
        }
    }
}
