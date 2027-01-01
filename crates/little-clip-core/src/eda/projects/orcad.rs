//! OrCAD Capture compound storage. See the record descriptions and public
//! fixtures in https://github.com/Werni2A/OpenOrCadParser.
//! Directory records have fixed tails. Page objects instead carry nested
//! lengths relative to each successive typed prefix. Unknown page revisions
//! can still display their validated page and component directories.
use super::{AtomicBool, Cursor, Drawing, Path, Read, check_cancelled, contains, count, take};
use cfb::CompoundFile;
use std::path::PathBuf;

type Container<'a> = CompoundFile<Cursor<&'a [u8]>>;
const DESIGN: &str = "OrCAD Capture";
const LIBRARY: &str = "OrCAD library";

pub(super) fn detect(suffix: &str, head: &[u8]) -> Option<&'static str> {
    // The Library stream can occur well beyond the prefix. The first
    // directory sector normally holds Cache, Cells and Parts storages.
    if !contains(head, b"OrCAD Windows ")
        && ![
            b"C\0a\0c\0h\0e\0\0\0",
            b"C\0e\0l\0l\0s\0\0\0",
            b"P\0a\0r\0t\0s\0\0\0",
        ]
        .iter()
        .all(|word| contains(head, *word))
    {
        return None;
    }
    Some(if matches!(suffix, "dsn" | "dbk") {
        DESIGN
    } else {
        LIBRARY
    })
}

fn stream(file: &mut Container<'_>, path: &Path, max: usize) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    file.open_stream(path)
        .map_err(|e| e.to_string())?
        .take(max as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > max {
        return Err("OrCAD stream exceeds import limit".into());
    }
    Ok(data)
}

fn short(src: &mut &[u8]) -> Result<usize, String> {
    Ok(u16::from_le_bytes(take(src, 2)?.try_into().unwrap()) as usize)
}

fn raw_name<'a>(src: &mut &'a [u8]) -> Result<&'a [u8], String> {
    let len = short(src)?;
    let raw = take(src, len)?;
    if len > 1024 || take(src, 1)? != [0] || raw.iter().any(|&v| v < 32) {
        return Err("Invalid OrCAD string".into());
    }
    Ok(raw)
}

fn decode_name(raw: &[u8]) -> String {
    encoding_rs::WINDOWS_1252
        .decode(raw)
        .0
        .chars()
        .take(128)
        .collect()
}

fn name(src: &mut &[u8]) -> Result<String, String> {
    raw_name(src).map(decode_name)
}

fn directory(src: &[u8], mut visit: impl FnMut(&[u8])) -> Result<usize, String> {
    let mut data = src;
    take(&mut data, 4)?; // modification timestamp
    let n = short(&mut data)?;
    for _ in 0..n {
        let text = raw_name(&mut data)?;
        take(&mut data, 22)?; // kind, creation and modification times, version
        visit(text);
    }
    Ok(n)
}

// The viewer needs the first page path and up to 1024 names. The list
// needs an exact total and should never collect or decode those names.
fn pages(
    file: &Container<'_>,
    cancel: &AtomicBool,
    mut visit: impl FnMut(&Path, &str),
) -> Result<Option<usize>, String> {
    let mut n = 0;
    for (i, item) in file.walk().enumerate() {
        if i >= 8192 {
            return Ok(None);
        }
        check_cancelled(cancel, "OrCAD inspection cancelled")?;
        let path = item.path();
        if item.is_stream()
            && path.starts_with("/Views")
            && path.parent().and_then(Path::file_name) == Some("Pages".as_ref())
        {
            visit(path, item.name());
            n += 1;
        }
    }
    Ok(Some(n))
}

pub(in crate::eda) fn metrics(
    bytes: &[u8],
    out: &mut crate::eda::Inventory,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut file = CompoundFile::open(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    if out.format == DESIGN {
        out.sheets = pages(&file, cancel, |_, _| {})?;
    } else {
        for (name, target) in [
            ("Symbols Directory", &mut out.symbols),
            ("Parts Directory", &mut out.components),
        ] {
            let path = Path::new(name);
            if file.is_stream(path) {
                let data = stream(&mut file, path, 2 << 20)?;
                *target = Some(directory(&data, |_| {})?);
            }
        }
    }
    Ok(())
}

fn index(
    file: &mut Container<'_>,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<Option<PathBuf>, String> {
    let mut first = None;
    pages(file, cancel, |path, name| {
        if out.details.len() < 1024 {
            let view = path.iter().nth(2).unwrap_or_default().to_string_lossy();
            let title = name.replace('\u{3}', ":");
            out.details.push((view.into_owned(), title));
            first.get_or_insert_with(|| path.to_owned());
        }
    })?;
    let page_count = out.details.len();
    let mut counts = Vec::new();
    if page_count > 0 {
        counts.push(format!("{page_count} pages"))
    }
    for label in ["Packages", "Parts", "Symbols", "Cells", "Views"] {
        check_cancelled(cancel, "OrCAD inspection cancelled")?;
        let dir = PathBuf::from(format!("{label} Directory"));
        if !file.is_stream(&dir) {
            continue;
        }
        let data = stream(file, &dir, 2 << 20)?;
        let n = directory(&data, |raw| {
            if out.details.len() < 3000 {
                out.details.push((label.into(), decode_name(raw)));
            }
        })?;
        if n > 0 {
            counts.push(format!("{n} {}", label.to_ascii_lowercase()))
        }
    }
    if counts.is_empty() {
        return Err("Empty OrCAD directory".into());
    }
    out.title = format!("{} · {}", out.title, counts.join(" · "));
    Ok(first)
}

pub(super) fn read(bytes: &[u8], out: &mut Drawing, cancel: &AtomicBool) -> Result<(), String> {
    let mut file = CompoundFile::open(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let header = stream(&mut file, Path::new("Library"), 2 << 20)?;
    let expected = if out.name == DESIGN {
        b"OrCAD Windows Design".as_slice()
    } else {
        b"OrCAD Windows Library"
    };
    if !header.starts_with(expected) {
        return Err("Unrecognized OrCAD Library stream".into());
    }
    let first = index(&mut file, out, cancel)?;
    if let Some(path) = first {
        let data = stream(&mut file, &path, 12 << 20)?;
        match page(&data, cancel) {
            Ok(mut sheet) if !sheet.is_empty() => {
                out.notes.push(format!("Page {} only. Wire paths and component bounds with reference labels. No pin artwork or connectivity reconstruction.",sheet.title));
                // Keep the real page coordinates and the design-wide directory.
                sheet.title = std::mem::take(&mut out.title);
                sheet.notes.append(&mut out.notes);
                out.details.append(&mut sheet.details);
                sheet.details = std::mem::take(&mut out.details);
                *out = sheet;
            }
            _ => out
                .notes
                .push("Unsupported or empty OrCAD page. Showing the saved directories.".into()),
        }
        check_cancelled(cancel, "OrCAD inspection cancelled")?;
    }
    Ok(())
}

// Each record starts with a type and its 64-bit little-endian body length.
// Further lengths are offsets from the END of their own prefix.
fn pointer(data: &[u8], index: usize) -> Result<usize, String> {
    let start = index * 9;
    let bytes = data
        .get(start..start + 9)
        .ok_or("Missing OrCAD record prefix")?;
    if bytes[0] != data[0] || bytes[5..9] != [0; 4] {
        return Err("Invalid OrCAD prefix".into());
    }
    let offset = usize::try_from(u32::from_le_bytes(bytes[1..5].try_into().unwrap()))
        .map_err(|e| e.to_string())?;
    (start + 9)
        .checked_add(offset)
        .filter(|n| *n <= data.len())
        .ok_or_else(|| "Invalid OrCAD length".into())
}

fn record<'a>(src: &mut &'a [u8], tags: &[u8]) -> Result<&'a [u8], String> {
    let len = pointer(src, 0)?;
    if !tags.contains(&src[0]) {
        return Err("Unsupported OrCAD page revision".into());
    }
    take(src, len)
}

fn wire(data: &[u8], out: &mut Drawing) -> Result<(), String> {
    let mut body = &data[pointer(data, 1)?..];
    take(&mut body, 12)?;
    let mut coords = [0.; 4];
    for v in &mut coords {
        *v = f64::from(i32::from_le_bytes(take(&mut body, 4)?.try_into().unwrap()));
    }
    let [x, y, u, v] = coords;
    out.line(
        if data[0] == 20 { "Wires" } else { "Buses" },
        [x, -y],
        [u, -v],
        0.,
    );
    Ok(())
}

fn component(data: &[u8], out: &mut Drawing) -> Result<(), String> {
    let mut body = &data[pointer(data, 3)?..];
    take(&mut body, 8)?;
    let part = name(&mut body)?;
    let reference = name(&mut &data[pointer(data, 2)?..])?;
    take(&mut body, 4)?;
    // Stored bounding rectangle is in top, left, bottom, right order.
    let mut coords = [0.; 6];
    for v in &mut coords {
        *v = f64::from(i16::from_le_bytes(take(&mut body, 2)?.try_into().unwrap()));
    }
    let [top, left, bottom, right, x, y] = coords;
    if left < right && top < bottom && (left..=right).contains(&x) && (top..=bottom).contains(&y) {
        out.rect("Component bounds", [left, -top], [right, -bottom]);
    }
    out.label("Reference", [x, -y], &reference);
    if out.details.len() < 1024 {
        out.details.push((reference, part))
    }
    Ok(())
}

fn net_index(src: &mut &[u8], out: &mut Drawing) -> Result<(), String> {
    for tag in [65, 52, 53] {
        for _ in 0..short(src)? {
            record(src, &[tag])?;
        }
    }
    for _ in 0..short(src)? {
        let net = name(src)?;
        count(src)?;
        if out.details.len() < 512 {
            out.details.push(("Net".into(), net))
        }
    }
    Ok(())
}

fn objects(src: &mut &[u8], out: &mut Drawing, cancel: &AtomicBool) -> Result<(), String> {
    for _ in 0..short(src)? {
        check_cancelled(cancel, "OrCAD wire import cancelled")?;
        wire(record(src, &[20, 21])?, out)?;
    }
    for _ in 0..short(src)? {
        check_cancelled(cancel, "OrCAD component import cancelled")?;
        component(record(src, &[13])?, out)?;
    }
    Ok(())
}

fn page(data: &[u8], cancel: &AtomicBool) -> Result<Drawing, String> {
    let frame = record(&mut &data[..], &[10])?;
    let mut src = &frame[pointer(frame, 1)?..];
    let title = name(&mut src)?;
    let size = name(&mut src)?;
    let mut out = Drawing::new(DESIGN, title, "source units");
    out.details.push(("Page size".into(), size));
    take(&mut src, 156)?;
    net_index(&mut src, &mut out)?;
    objects(&mut src, &mut out, cancel)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn container(header: &[u8], dir: &[u8]) -> Vec<u8> {
        let mut file =
            CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new())).unwrap();
        file.create_stream("Library")
            .unwrap()
            .write_all(header)
            .unwrap();
        file.create_stream("Parts Directory")
            .unwrap()
            .write_all(dir)
            .unwrap();
        file.into_inner().into_inner()
    }

    #[test]
    fn library_index_checks_header_and_record_lengths() {
        let cancel = AtomicBool::new(false);
        let mut dir = b"\0\0\0\0\x01\0\x03\0AMP\0".to_vec();
        dir.extend_from_slice(&[0; 22]);
        let data = container(b"OrCAD Windows Library", &dir);
        let read = |file: &[u8]| super::super::read(Path::new("symbols.OLB"), file, &cancel);
        let index = read(&data).unwrap().finish(&data).unwrap();
        assert_eq!(index.units, "rows");
        assert!(index.bounds[2] > index.bounds[0]);
        assert_eq!(index.details[0], ("Parts".into(), "AMP".into()));
        assert!(read(&container(b"OrCAD Windows Design", &dir)).is_err());
        dir.pop();
        assert!(read(&container(b"OrCAD Windows Library", &dir)).is_err());
        assert!(
            super::super::detect(Path::new("other.dsn"), b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1")
                .is_none()
        );
    }

    fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
        let mut data = vec![kind];
        data.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        data.extend_from_slice(payload);
        data
    }
    #[test]
    fn typed_page_records_preserve_wires_and_reject_bad_pointer() {
        let mut body = frame(10, &[0; 11]);
        body.extend_from_slice(b"\x02\0P1\0\x02\0A4\0");
        body.extend_from_slice(&[0; 164]); // page settings, three empty title/graphics sections and net count
        body.extend_from_slice(&1u16.to_le_bytes());
        let mut wire = frame(20, &[0; 11]);
        wire.extend_from_slice(&[0; 12]);
        for coord in [10i32, 20, 30, 25] {
            wire.extend_from_slice(&coord.to_le_bytes())
        }
        body.extend(frame(20, &wire));
        body.extend_from_slice(&0u16.to_le_bytes());
        let cancel = AtomicBool::new(false);
        let mut data = frame(10, &body);
        let drawing = page(&data, &cancel).unwrap().finish(&data).unwrap();
        assert_eq!(drawing.layers["Wires"], 1);
        assert_eq!(drawing.bounds, [10., 20., 30., 25.]);
        data[10..14].fill(255);
        assert!(page(&data, &cancel).is_err());
    }
}
