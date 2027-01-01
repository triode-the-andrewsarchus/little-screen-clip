//! Seek directly to sparse samples in .npy and stored .npz data. Compressed
//! members are streamed in order, only for the selected dataset.
mod header;
use super::{
    AtomicBool, Dataset, File, FileExt, Kind, Ordering, Packet, Plane, Slice, TYPES, count,
    flat_index,
};
use crate::archive_preview::{member_path, zip_header};
use header::Header;
use little_clip_core::{kernel_interface::open_pinned_content, zip_content};
use std::io::{self, Read};
use zip::{CompressionMethod, ZipArchive};

const MAX_INFLATE: u64 = 128 << 20;

#[derive(Clone, Copy)]
struct Element {
    kind: Kind,
    name: &'static str,
    little: bool,
    complex: bool,
    half: bool,
}

impl Element {
    fn size(self) -> usize {
        self.kind.size() * if self.complex { 2 } else { 1 }
    }
    fn value(self, data: &[u8]) -> Option<f64> {
        let real = self.kind.value(data, 0, self.little)?;
        let val = if self.half {
            half::f16::from_bits(real as u16).to_f64()
        } else if self.complex {
            real.hypot(self.kind.value(data, 1, self.little)?)
        } else {
            real
        };
        val.is_finite().then_some(val)
    }
}

enum Source {
    Direct(u64),
    Compressed(usize),
}

struct Entry {
    dataset: Dataset,
    source: Source,
    offset: usize,
    length: usize,
    column_major: bool,
    element: Option<Element>,
}

impl Entry {
    fn from_archive(archive: &mut ZipArchive<File>, index: usize) -> Result<Option<Self>, String> {
        let mut member = archive.by_index(index).map_err(|e| e.to_string())?;
        let Some((name, false, size)) = zip_header(&member)? else {
            return Ok(None);
        };
        let Some(name) = name.strip_suffix(".npy") else {
            return Ok(None);
        };
        let name = member_path(name)?.ok_or("Missing NumPy dataset name")?;
        let source = Source::member(&member, index)?;
        let header = header::read(&mut member).map_err(|e| e.to_string())?;
        let mut entry = Entry::new(name, header, source, size)?;
        if member.compression() != CompressionMethod::Stored {
            entry.dataset.compression = format!("{:?}", member.compression());
        }
        Ok(Some(entry))
    }

    fn new(name: String, h: Header, source: Source, size: u64) -> Result<Self, String> {
        let length = usize::try_from(size)
            .ok()
            .and_then(|s| s.checked_sub(h.offset))
            .ok_or("Truncated NumPy header")?;
        if let Some(e) = h.element {
            let expected = count(&h.shape).and_then(|n| n.checked_mul(e.size()));
            if expected != Some(length) {
                return Err(format!("NumPy data length disagrees with shape for {name}"));
            }
        }
        let order = if h.column_major {
            "Column-major (Fortran)"
        } else {
            "Row-major (C)"
        };
        let oversized = matches!(source, Source::Compressed(_)) && size > MAX_INFLATE;
        let mut detail = format!("{order} · {length} data bytes");
        if oversized {
            detail += "\nCompressed array exceeds the 128 MiB preview limit.";
        }
        if matches!(h.dtype.as_str(), "|O" | "O") {
            detail += "\nObject data is never unpickled.";
        }
        let dataset = Dataset {
            name,
            dtype: h.dtype,
            shape: h.shape,
            detail,
            compression: "None".into(),
            numeric: h.element.is_some() && length != 0 && !oversized,
            ..Default::default()
        };
        Ok(Self {
            dataset,
            source,
            offset: h.offset,
            length,
            column_major: h.column_major,
            element: h.element,
        })
    }
}

impl Source {
    fn member(member: &zip::read::ZipFile<'_, File>, index: usize) -> Result<Self, String> {
        if member.compression() != CompressionMethod::Stored {
            return Ok(Self::Compressed(index));
        }
        if member.compressed_size() != member.size() {
            return Err("Invalid stored NumPy array length".into());
        }
        Ok(Self::Direct(
            member.data_start().ok_or("Missing NumPy member offset")?,
        ))
    }
}

fn catalog(archive: &mut ZipArchive<File>, cancel: &AtomicBool) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    let mut header_bytes = 0;
    for index in 0..archive.len() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled NumPy inventory".into());
        }
        let Some(entry) = Entry::from_archive(archive, index)? else {
            continue;
        };
        header_bytes += entry.offset;
        if entries.len() == 512 || header_bytes > 4 << 20 {
            return Err("NumPy archive exceeds inventory limits".into());
        }
        entries.push(entry);
    }
    entries.sort_by_key(|e| (!e.dataset.numeric, e.dataset.shape.len() < 2));
    Ok(entries)
}

pub(in crate::inspection::arrays) fn read(
    file: &File,
    ext: &str,
    selection: Option<(usize, &[usize])>,
    cancel: &AtomicBool,
) -> Result<Packet, String> {
    let mut cursor = open_pinned_content(file).map_err(|e| e.to_string())?;
    let mut archive = None;
    let (title, entries) = if ext == "npz" {
        let zip = archive.insert(zip_content::package_archive(cursor, 0)?);
        ("NumPy archive", catalog(zip, cancel)?)
    } else {
        let size = cursor.metadata().map_err(|e| e.to_string())?.len();
        let h = header::read(&mut cursor).map_err(|e| e.to_string())?;
        (
            "NumPy array",
            vec![Entry::new("Array".into(), h, Source::Direct(0), size)?],
        )
    };
    let mut plane = None;
    if let Some((row, fixed)) = selection {
        let selected = entries.get(row).ok_or("Missing NumPy array")?;
        if selected.dataset.numeric {
            plane = Some(selected.sample(file, archive.as_mut(), fixed, cancel)?);
        }
    }
    Ok(Packet {
        title: title.into(),
        items: entries.into_iter().map(|e| e.dataset).collect(),
        plane,
        ..Default::default()
    })
}

impl Entry {
    fn sample(
        &self,
        file: &File,
        archive: Option<&mut ZipArchive<File>>,
        fixed: &[usize],
        cancel: &AtomicBool,
    ) -> Result<Plane, String> {
        let element = self.element.ok_or("Unsupported NumPy scalar")?;
        let shape = &self.dataset.shape;
        let slice = Slice::new(shape, fixed).ok_or("Invalid NumPy slice")?;
        let mut plan = Vec::with_capacity(slice.width * slice.height);
        slice
            .visit(cancel, |idx| {
                let i = flat_index(shape, self.column_major, |axis| idx[axis]);
                plan.push((i * element.size(), plan.len()));
                Some(())
            })
            .ok_or("Cancelled NumPy slice")?;
        if self.column_major {
            plan.sort_unstable();
        }
        let mut values = vec![None; plan.len()];
        match self.source {
            Source::Direct(base) => {
                let start = base
                    .checked_add(self.offset as u64)
                    .ok_or("Invalid NumPy offset")?;
                self.sample_file(file, start, element, &plan, &mut values, cancel)
            }
            Source::Compressed(index) => {
                let mut member = archive
                    .ok_or("Missing NumPy archive")?
                    .by_index(index)
                    .map_err(|e| e.to_string())?;
                header::read(&mut member).map_err(|e| e.to_string())?;
                self.sample_stream(&mut member, element, &plan, &mut values, cancel)
            }
        }
        .map_err(|e| e.to_string())?;
        Ok(Plane {
            width: slice.width,
            height: slice.height,
            values,
            magnitude: element.complex,
            ..Default::default()
        })
    }

    fn sample_file(
        &self,
        file: &File,
        start: u64,
        element: Element,
        plan: &[(usize, usize)],
        values: &mut [Option<f64>],
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        let mut buf = [0; 4096];
        let mut span = 0..0;
        for &(offset, slot) in plan {
            if !span.contains(&offset) {
                if cancel.load(Ordering::Relaxed) {
                    return Err(io::Error::other("Cancelled NumPy slice"));
                }
                let n = buf.len().min(self.length - offset);
                file.read_exact_at(
                    &mut buf[..n],
                    start
                        .checked_add(offset as u64)
                        .ok_or_else(|| io::Error::other("Invalid NumPy offset"))?,
                )?;
                span = offset..offset + n;
            }
            values[slot] = element.value(&buf[offset - span.start..]);
        }
        Ok(())
    }

    fn sample_stream(
        &self,
        input: &mut impl Read,
        element: Element,
        mut plan: &[(usize, usize)],
        values: &mut [Option<f64>],
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        let mut buf = [0; 65536];
        for start in (0..self.length).step_by(buf.len()) {
            if cancel.load(Ordering::Relaxed) {
                return Err(io::Error::other("Cancelled NumPy slice"));
            }
            let n = buf.len().min(self.length - start);
            input.read_exact(&mut buf[..n])?;
            while let Some(&(offset, slot)) = plan.first().filter(|&&(i, _)| i < start + n) {
                values[slot] = element.value(&buf[offset - start..]);
                plan = &plan[1..];
            }
        }
        if input.read(&mut [0])? != 0 {
            return Err(io::Error::other("Oversized NumPy member"));
        }
        Ok(())
    }
}
