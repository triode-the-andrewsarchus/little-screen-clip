//! Bounded text scans and line storage, including minified documents.
use crate::file_source::FileSource;
use std::{
    borrow::Cow,
    fs::File,
    io::{self, BufRead, Read},
    sync::Arc,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) const LINE_LIMIT: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bom {
    Utf8,
    Utf16Le,
    Utf16Be,
}

impl Bom {
    pub fn detect(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
            Some(Self::Utf8)
        } else if bytes.starts_with(&[0xff, 0xfe]) {
            Some(Self::Utf16Le)
        } else if bytes.starts_with(&[0xfe, 0xff]) {
            Some(Self::Utf16Be)
        } else {
            None
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE BOM",
            Self::Utf16Be => "UTF-16 BE BOM",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LineEndings {
    None,
    Lf,
    Crlf,
    Cr,
    Mixed,
}

impl LineEndings {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "No line breaks",
            Self::Lf => "LF",
            Self::Crlf => "CRLF",
            Self::Cr => "CR",
            Self::Mixed => "Mixed",
        }
    }
}

pub(super) struct Shape {
    pub lines: u64,
    pub longest: usize,
    pub lossy: bool,
    pub bom: Option<Bom>,
    pub line_endings: LineEndings,
    pub prefix: String,
}

pub(super) struct Scan {
    pub shape: Arc<Shape>,
    pub contents: Option<Vec<u8>>,
}

impl Scan {
    pub fn read(file: &mut File, source: &FileSource, cancel: &AtomicBool) -> Result<Self, String> {
        const SNAPSHOT: usize = 1 << 20;
        static SHAPES: little_clip_core::preview_cache::Cache<(), Shape> =
            little_clip_core::preview_cache::Cache::new(4 << 20);
        if source.observed_size() <= SNAPSHOT as u64 {
            // The worker drops these bytes as soon as it has a minimap. The
            // metadata prefix stays bounded even for a complete snapshot.
            let (contents, revision) = crate::file_source::read_held_snapshot(file, SNAPSHOT)
                .map_err(|e| e.to_string())?;
            if &revision != source {
                return Err("Source changed while reading".into());
            }
            let shape = scan(&mut contents.as_slice(), cancel).map_err(|e| e.to_string())?;
            return Ok(Self {
                shape: Arc::new(shape),
                contents: Some(contents),
            });
        }
        let shape = SHAPES.load(source, (), cancel, || {
            let shape = scan(file, cancel).map_err(|e| e.to_string())?;
            let bytes = size_of::<Shape>() + shape.prefix.capacity();
            Ok((shape, bytes))
        })?;
        Ok(Self {
            shape,
            contents: None,
        })
    }
}

#[derive(Default)]
struct Utf8Check {
    pending: Vec<u8>,
    lossy: bool,
}
impl Utf8Check {
    fn update(&mut self, bytes: &[u8]) {
        if self.lossy || (self.pending.is_empty() && bytes.is_ascii()) {
            return;
        }
        self.pending.extend_from_slice(bytes);
        match std::str::from_utf8(&self.pending) {
            Ok(_) => self.pending.clear(),
            Err(error) if error.error_len().is_none() => {
                self.pending.drain(..error.valid_up_to());
            }
            Err(_) => {
                self.lossy = true;
                self.pending.clear();
            }
        }
    }
}

#[derive(Default)]
struct LineCounts {
    breaks: u64,
    longest: usize,
    current: usize,
    after_cr: bool,
    lf: u64,
    crlf: u64,
    cr: u64,
}

impl LineCounts {
    fn endings(&self) -> LineEndings {
        let kinds =
            usize::from(self.lf > 0) + usize::from(self.crlf > 0) + usize::from(self.cr > 0);
        match kinds {
            0 => LineEndings::None,
            1 if self.lf > 0 => LineEndings::Lf,
            1 if self.crlf > 0 => LineEndings::Crlf,
            1 => LineEndings::Cr,
            _ => LineEndings::Mixed,
        }
    }

    fn update(&mut self, bytes: &[u8]) -> io::Result<()> {
        // A fixed-width minimum lets LLVM skip whole runs with no controls.
        // Dense delimiters still take one linear pass. UTF-8 is checked separately.
        for chunk in bytes.chunks(16) {
            if let Some(run) = chunk.first_chunk::<16>()
                && run.iter().copied().min().is_some_and(|lowest| lowest >= 32)
            {
                self.current += run.len();
                self.after_cr = false;
                continue;
            }
            for &byte in chunk {
                match byte {
                    b'\n' if self.after_cr => {
                        self.cr = self.cr.saturating_sub(1);
                        self.crlf += 1;
                    }
                    b'\r' => {
                        self.breaks += 1;
                        self.cr += 1;
                        self.longest = self.longest.max(self.current);
                        self.current = 0;
                    }
                    b'\n' => {
                        self.breaks += 1;
                        self.lf += 1;
                        self.longest = self.longest.max(self.current);
                        self.current = 0;
                    }
                    b'\t' | 12 | 32.. => self.current += 1,
                    _ => return Err(io::Error::other("Binary file")),
                }
                self.after_cr = byte == b'\r';
            }
        }
        Ok(())
    }
}

pub(super) fn scan(reader: &mut impl Read, cancelled: &AtomicBool) -> io::Result<Shape> {
    let mut buffer = [0; 64 * 1024];
    let mut utf8 = Utf8Check::default();
    let mut prefix = Vec::new();
    let mut lines = LineCounts::default();
    loop {
        check_cancel(cancelled)?;
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        prefix.extend(
            buffer[..count]
                .iter()
                // Include the complete bounded metadata region plus a few
                // bytes proving a delimiter at the limit is a complete line.
                .take((64 * 1024 + 4_usize).saturating_sub(prefix.len())),
        );
        lines.update(&buffer[..count])?;
        utf8.update(&buffer[..count]);
    }
    Ok(Shape {
        lines: lines.breaks + u64::from(lines.current != 0),
        longest: lines.longest.max(lines.current),
        lossy: utf8.lossy || !utf8.pending.is_empty(),
        bom: Bom::detect(&prefix),
        line_endings: lines.endings(),
        prefix: String::from_utf8_lossy(&prefix).into_owned(),
    })
}

pub(super) fn check_cancel(cancelled: &AtomicBool) -> io::Result<()> {
    if cancelled.load(Ordering::Relaxed) {
        Err(io::Error::other("Preview cancelled"))
    } else {
        Ok(())
    }
}

pub(super) struct Lines<R> {
    reader: R,
    offset: u64,
    scratch: Vec<u8>,
}
impl<R: BufRead> Lines<R> {
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            offset: 0,
            scratch: Vec::new(),
        }
    }
    // The slice is valid up to the next read. Preserve source byte offsets
    // before normalizing a delimiter, including CRLF across two buffers.
    pub fn next(&mut self, cancelled: &AtomicBool) -> io::Result<Option<(Cow<'_, str>, u64)>> {
        let bytes = &mut self.scratch;
        bytes.clear();
        let mut seen = false;
        loop {
            check_cancel(cancelled)?;
            let buffer = self.reader.fill_buf()?;
            if buffer.is_empty() {
                return Ok(seen.then(|| (String::from_utf8_lossy(bytes), self.offset)));
            }
            seen = true;
            let end = memchr::memchr2(b'\r', b'\n', buffer);
            let length = end.unwrap_or(buffer.len());
            let copy = length.min(LINE_LIMIT.saturating_sub(bytes.len()));
            bytes.extend_from_slice(&buffer[..copy]);
            if let Some(end) = end {
                let cr = buffer[end] == b'\r';
                self.reader.consume(end + 1);
                self.offset += (end + 1) as u64;
                if cr && self.reader.fill_buf()?.first() == Some(&b'\n') {
                    self.reader.consume(1);
                    self.offset += 1;
                }
                bytes.push(b'\n');
                return Ok(Some((String::from_utf8_lossy(bytes), self.offset)));
            }
            self.reader.consume(length);
            self.offset += length as u64;
        }
    }
}
