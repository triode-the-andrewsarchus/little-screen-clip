//! Resolve the two short fields in SubsurfModifierData using the file's
//! own SDNA table. Never follow Blender pointers or instantiate modifiers.
use super::{Header, SCAN_LIMIT, number, scene_input};
use std::{
    fs::File,
    sync::atomic::{AtomicBool, Ordering},
};

/// Maximum viewport and render levels among saved subdivision modifiers.
/// Absent, unknown and over-budget layouts have no value.
pub fn subdivision_levels(file: &mut File, cancel: &AtomicBool) -> Option<[u16; 2]> {
    let (bytes, _) = crate::file_source::read_held_snapshot(file, SCAN_LIMIT).ok()?;
    let data = scene_input(bytes, SCAN_LIMIT, cancel).ok()?;
    read(&data, cancel)
}

pub(super) fn read(mut bytes: &[u8], cancel: &AtomicBool) -> Option<[u16; 2]> {
    let header = super::header(&mut bytes).ok()?;
    let mut data = Vec::new();
    let mut layout = None;
    for _ in 0..65_536 {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let (id, length, index) = header.block(&mut bytes).ok()?;
        let (content, next) = bytes.split_at_checked(length.try_into().ok()?)?;
        bytes = next;
        match &id {
            b"DATA" => data.push((index, content)),
            b"DNA1" => {
                layout = Table {
                    data: content,
                    at: 0,
                    h: &header,
                }
                .layout()
            }
            b"ENDB" => return maximum(&header, layout?, data),
            _ => {}
        }
    }
    None
}

struct Layout {
    index: u32,
    stride: usize,
    preview: usize,
    render: usize,
}

fn maximum(h: &Header, d: Layout, blocks: Vec<(u32, &[u8])>) -> Option<[u16; 2]> {
    let mut max = None;
    for (index, bytes) in blocks {
        if d.index != index {
            continue;
        }
        if !bytes.len().is_multiple_of(d.stride) {
            return None;
        }
        for modifier in bytes.chunks_exact(d.stride) {
            let mut values = max.unwrap_or([0u16; 2]);
            for (v, offset) in values.iter_mut().zip([d.preview, d.render]) {
                let b = modifier.get(offset..offset + 2)?.try_into().ok()?;
                let level = if h.little {
                    u16::from_le_bytes(b)
                } else {
                    u16::from_be_bytes(b)
                };
                if level > 64 {
                    return None;
                }
                *v = (*v).max(level);
            }
            max = Some(values);
        }
    }
    max
}

struct Table<'a> {
    data: &'a [u8],
    at: usize,
    h: &'a Header,
}
impl<'a> Table<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let start = self.at;
        self.at = self.at.checked_add(n)?;
        self.data.get(start..self.at)
    }
    fn short(&mut self) -> Option<usize> {
        let b = self.bytes(2)?.try_into().ok()?;
        let n = if self.h.little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        };
        Some(n.into())
    }
    fn count(&mut self, label: &[u8; 4]) -> Option<usize> {
        self.at = self.at.next_multiple_of(4);
        if self.bytes(4)? != label {
            return None;
        }
        let n = number(self.bytes(4)?.try_into().ok()?, self.h.little);
        (n <= 65_536).then_some(n as usize)
    }
    fn strings(&mut self, tag: &[u8; 4]) -> Option<Vec<&'a [u8]>> {
        let mut result = Vec::new();
        for _ in 0..self.count(tag)? {
            let n = memchr::memchr(0, self.data.get(self.at..)?)?;
            result.push(self.bytes(n)?);
            self.at += 1;
        }
        Some(result)
    }
    fn layout(mut self) -> Option<Layout> {
        if self.bytes(4)? != b"SDNA" {
            return None;
        }
        let names = self.strings(b"NAME")?;
        let types = self.strings(b"TYPE")?;
        self.at = self.at.next_multiple_of(4);
        if self.bytes(4)? != b"TLEN" {
            return None;
        }
        let lengths = (0..types.len())
            .map(|_| self.short())
            .collect::<Option<Vec<_>>>()?;
        for index in 0..self.count(b"STRC")? {
            let ty = self.short()?;
            let count = self.short()?;
            if *types.get(ty)? == b"SubsurfModifierData" {
                let stride = lengths[ty];
                return self.modifier(index as u32, stride, count, &lengths, &names);
            }
            self.bytes(count * 4)?;
        }
        None
    }
    fn modifier(
        &mut self,
        index: u32,
        stride: usize,
        count: usize,
        lengths: &[usize],
        names: &[&[u8]],
    ) -> Option<Layout> {
        let mut offset = 0;
        let (mut preview, mut render) = (None, None);
        for _ in 0..count {
            let size = *lengths.get(self.short()?)?;
            let name = *names.get(self.short()?)?;
            match name {
                b"levels" if size == 2 => preview = Some(offset),
                b"renderLevels" if size == 2 => render = Some(offset),
                // A new layout with an array or pointer before both fields
                // requires explicit alignment support. Do not infer offsets.
                _ if name.contains(&b'*') || name.contains(&b'[') => return None,
                _ => {}
            }
            offset += size;
            if offset > stride {
                return None;
            }
            if let (Some(preview), Some(render)) = (preview, render) {
                return Some(Layout {
                    index,
                    stride,
                    preview,
                    render,
                });
            }
        }
        None
    }
}
