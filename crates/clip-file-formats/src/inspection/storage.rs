//! Geometry for the two storage views. All offsets are half-open, and all
//! links point back to the same records used for search and comparison.
use super::{Report, Visual, graph};

/// Image header facts, independent of allocation maps or guest file listings.
#[derive(Default, Debug)]
pub struct Geometry {
    pub format: String,
    pub filesystem: String,
    pub capacity: u64,
    pub unit: Option<u64>,
    pub partitions: Option<usize>,
    pub partition_table: &'static str,
    /// Boot hints from checked partition entries or an optical boot catalog.
    /// No attempt to execute or verify a boot loader.
    pub bootable: Option<bool>,
    pub efi_partition: Option<bool>,
    pub el_torito: Option<bool>,
    pub volume: String,
    pub allocation: String,
    pub version: String,
    pub hardware: String,
    pub snapshots: Option<u32>,
}

pub fn geometry(
    file: &std::fs::File,
    ext: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Geometry, String> {
    match ext {
        "vdi" | "vmdk" | "qcow2" => super::virtual_disk::geometry(file, ext, cancel),
        "chd" => super::chd::geometry(file),
        _ => super::software::geometry(file, ext),
    }
}

#[derive(Default)]
pub struct Storage {
    pub map: Option<Layout>,
    pub tree: Vec<Folder>,
}

pub struct Layout {
    pub size: u64,
    pub unit: String,
    pub piece: Option<u64>,
    pub ranges: Vec<Region>,
}

pub struct Region {
    pub start: u64,
    pub end: u64,
    pub row: usize,
    pub kind: String,
}

#[derive(Default)]
pub struct Folder {
    pub children: Vec<Tile>,
    pub total: u64,
}

pub struct Tile {
    pub row: usize,
    pub start: u64,
    pub end: u64,
}

impl Storage {
    pub(super) fn heap_bytes(&self) -> usize {
        let layout = self.map.as_ref().map_or(0, |map| {
            map.unit.capacity()
                + map.ranges.capacity() * size_of::<Region>()
                + map.ranges.iter().map(|r| r.kind.capacity()).sum::<usize>()
        });
        layout
            + self.tree.capacity() * size_of::<Folder>()
            + self
                .tree
                .iter()
                .map(|f| f.children.capacity() * size_of::<Tile>())
                .sum::<usize>()
    }
}

impl Report {
    pub(super) fn map_size(&mut self, size: u64, unit: &str) {
        self.storage.map = (size > 0).then(|| Layout {
            size,
            unit: unit.into(),
            piece: None,
            ranges: Vec::new(),
        });
    }
    pub(super) fn map_range(&mut self, start: u64, end: u64, row: usize, kind: &str) {
        if let Some(layout) = &mut self.storage.map
            && start < end
            && end <= layout.size
            && row < self.rows.len()
            && layout.ranges.len() < 8192
        {
            layout.ranges.push(Region {
                start,
                end,
                row,
                kind: kind.into(),
            });
        } else {
            self.limited = true;
        }
    }

    /// Names are sorted parent-first. Only leaf sizes count toward the total.
    /// The synthetic root follows the final row. Cache weighted partitions on
    /// the worker so strip painting never has to sort an entire inventory.
    pub(super) fn inventory(&mut self, first: usize, sizes: &[u64]) {
        if sizes.is_empty() {
            return;
        }
        graph::file_tree(self, first);
        self.size_tree(sizes);
    }

    /// An appliance can already have a hardware diagram. Its final package
    /// sheet uses the same row indices without replacing that diagram.
    pub(super) fn size_tree(&mut self, sizes: &[u64]) {
        if sizes.is_empty() {
            return;
        }
        let root = self.rows.len();
        let first = root - sizes.len();
        let Visual::Graph(graph) = &self.visual else {
            return;
        };
        let mut folders: Vec<Folder> = (0..=root).map(|_| Folder::default()).collect();
        for (index, &size) in sizes.iter().enumerate().rev() {
            let row = first + index;
            let bytes = folders[row].total.max(size);
            if bytes > 0 {
                let parent = graph.nodes[row].parent.unwrap_or(root);
                folders[parent].children.push(Tile {
                    row,
                    start: 0,
                    end: bytes,
                });
                folders[parent].total = folders[parent].total.saturating_add(bytes);
            }
        }
        if folders[root].total == 0 {
            return;
        }
        for folder in &mut folders {
            folder
                .children
                .sort_unstable_by_key(|t| (std::cmp::Reverse(t.end), t.row));
            let mut start = 0;
            for tile in &mut folder.children {
                tile.start = start;
                tile.end = tile.end.saturating_add(start);
                start = tile.end;
            }
        }
        self.storage.tree = folders;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn treemap_excludes_metadata_and_counts_each_file_once() {
        let mut report = Report::default();
        for name in ["Author", "a", "a/one", "a/two", "b", "empty"] {
            report.row(name, "", "");
        }
        report.inventory(1, &[0, 12, 16, 27, 0]);
        let tree = &report.storage.tree;
        assert_eq!(tree[6].total, 55);
        assert_eq!(tree[6].children.len(), 2);
        assert_eq!(tree[6].children[1].start, 28);
        assert_eq!(tree[1].children[0].row, 3);
    }
}
