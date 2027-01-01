//! ESRI geometry, optional record offsets, paired dBASE attributes and CRS hints.
use super::*;
use crate::{
    file_source::read_held_snapshot,
    geography::{basemap::dbf, validate_ring},
};
use std::{fs::File, ops::Range, path::Path};

const EXT: [&str; 4] = ["shp", "shx", "dbf", "prj"];
pub(in crate::geography) fn shape_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| EXT.iter().any(|x| ext.eq_ignore_ascii_case(x)))
}

pub(in crate::geography) fn parse(
    path: &Path,
    bytes: Vec<u8>,
    token: &AtomicBool,
    mut open: impl FnMut(&Path) -> Option<File>,
) -> Import<Document> {
    let ext = path
        .extension()
        .ok_or("Missing shapefile extension")?
        .to_ascii_lowercase();
    let mut files = BTreeMap::new();
    let mut data = Dataset::default();
    let mut sources = Vec::new();
    for key in EXT {
        if ext == key {
            continue;
        }
        check(token)?;
        let mut other = || {
            open(&path.with_extension(key))
                .or_else(|| open(&path.with_extension(key.to_ascii_uppercase())))
        };
        let Some(mut file) = other() else {
            data.notes
                .push(format!("Missing or unavailable .{key} companion."));
            continue;
        };
        match read_held_snapshot(&mut file, MAX_BYTES) {
            Ok((contents, source)) => {
                files.insert(key, contents);
                sources.push((file, source));
            }
            Err(e) => data
                .notes
                .push(format!("Unavailable .{key} companion · {e}")),
        }
    }
    files.insert(ext.to_str().ok_or("Invalid shapefile extension")?, bytes);
    let title = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let result = decode(&files, data, title, token)?;
    for (file, source) in sources {
        source.check_file(&file)?;
    }
    Ok(result)
}

struct Table<'a> {
    rows: &'a [u8],
    layout: dbf::Layout,
    fields: Vec<(String, Range<usize>)>,
}
impl<'a> Table<'a> {
    fn new(bytes: &'a [u8]) -> Import<Self> {
        let header = bytes.first_chunk::<32>().ok_or("Truncated dBASE header")?;
        let layout = dbf::layout(header, bytes.len() as u64).ok_or("Invalid dBASE layout")?;
        let fields = dbf::fields(&bytes[32..layout.header_len], layout.record_len)
            .ok_or("Invalid dBASE fields")?;
        Ok(Self {
            rows: &bytes[layout.header_len..],
            layout,
            fields,
        })
    }

    fn attributes(&self, i: usize) -> Attributes {
        if i >= self.layout.count {
            return vec![];
        }
        let start = i * self.layout.record_len;
        let row = &self.rows[start..start + self.layout.record_len];
        if row[0] == b'*' {
            return vec![("Record".into(), "Deleted".into())];
        }
        self.fields
            .iter()
            .take(48)
            .map(|(name, range)| {
                let text = String::from_utf8_lossy(&row[range.clone()]);
                (name.clone(), text.trim_matches([' ', '\0']).to_string())
            })
            .collect()
    }
}

fn crs(data: &mut Dataset, bytes: Option<&Vec<u8>>) -> Option<Projection> {
    let Some(bytes) = bytes else {
        data.notes
            .push("Assuming WGS84 degrees where coordinates are in range.".into());
        return Some(Projection::Geographic);
    };
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(8192)]);
    data.notes.push(format!("Projection · {text}"));
    let name = text.to_ascii_uppercase().replace([' ', '_', '-'], "");
    let label = name.split_once(',').map_or(name.as_str(), |(s, _)| s);
    if label.contains("WEBMERCATOR") || label.contains("PSEUDOMERCATOR") {
        data.epsg.insert(3857);
        return Some(Projection::WebMercator);
    }
    if (label.starts_with("GEOGCS[")
        || label.starts_with("GEOGCRS[")
        || label.starts_with("GEODCRS["))
        && (label.contains("WGS84") || label.contains("WGS1984"))
    {
        data.epsg.insert(4326);
        return Some(Projection::Geographic);
    }
    data.notes
        .push("Unrecognized projection. Showing attributes without plotting coordinates.".into());
    None
}

fn header(bytes: &[u8]) -> Import<&[u8]> {
    let header = bytes
        .first_chunk::<100>()
        .ok_or("Truncated shapefile header")?;
    if big(&header[..4])? != 9994
        || big(&header[24..])? * 2 != bytes.len()
        || little(&header[28..])? != 1000
    {
        return Err("Invalid shapefile header".into());
    }
    Ok(&bytes[100..])
}

fn decode(
    files: &BTreeMap<&str, Vec<u8>>,
    mut data: Dataset,
    title: String,
    token: &AtomicBool,
) -> Import<Document> {
    let table = files.get("dbf").map(|b| Table::new(b)).transpose()?;
    let index = files.get("shx").map(|b| header(b)).transpose()?;
    if index.is_some_and(|b| !b.len().is_multiple_of(8)) {
        return Err("Truncated shape index".into());
    }
    let projection = crs(&mut data, files.get("prj"));
    let shapes = files.get("shp").map(|b| header(b)).transpose()?;
    let mut reader = Records {
        shapes,
        index,
        table,
        projection,
        offset: 100,
    };
    reader.read(&mut data, token)?;
    if data.features.is_empty()
        && let Some(prj) = files.get("prj")
    {
        let name = clip(&String::from_utf8_lossy(prj), 1024);
        data.add(
            "Projection",
            feature(
                "Coordinate reference system".into(),
                vec![("Definition".into(), name)],
            ),
        );
    }
    data.finish(title)
}

struct Records<'a> {
    shapes: Option<&'a [u8]>,
    index: Option<&'a [u8]>,
    table: Option<Table<'a>>,
    projection: Option<Projection>,
    offset: usize,
}

impl<'a> Records<'a> {
    fn read(&mut self, data: &mut Dataset, token: &AtomicBool) -> Import<()> {
        let rows = self.table.as_ref().map_or(0, |t| t.layout.count);
        let indices = self.index.map_or(0, |b| b.len() / 8);
        let mut i = 0;
        while self.shapes.map_or(i < rows.max(indices), |b| !b.is_empty()) {
            check(token)?;
            let props = self
                .table
                .as_ref()
                .map(|t| t.attributes(i))
                .unwrap_or_default();
            let mut item = feature(format!("Record {}", i + 1), props);
            self.annotate(i, &mut item, data)?;
            if let Some(bytes) = self.shapes {
                self.geometry(bytes, &mut item)?
            }
            if !data.add("Shapes", item) {
                return Ok(());
            }
            i += 1;
        }
        if (self.table.is_some() && rows != i) || (self.index.is_some() && indices != i) {
            data.notes
                .push("The companion record counts differ. Attributes follow record order.".into());
        }
        Ok(())
    }

    fn annotate(&mut self, i: usize, item: &mut RawFeature, data: &mut Dataset) -> Import<()> {
        if let Some(bytes) = self.index.and_then(|b| b.get(i * 8..i * 8 + 8)) {
            let offset = big(bytes)? * 2;
            let size = big(&bytes[4..])? * 2;
            if let Some(record) = self.shapes
                && (offset != self.offset
                    || size != big(record.get(4..).ok_or("Truncated shape index")?)? * 2)
            {
                data.notes.push(
                    "SHX offsets disagree with the geometry. Using sequential records.".into(),
                );
                self.index = None;
            } else {
                item.properties.push((
                    "Shape index".into(),
                    format!("Byte {offset} · {size} bytes"),
                ));
            }
        }
        Ok(())
    }
    fn geometry(&mut self, bytes: &'a [u8], item: &mut RawFeature) -> Import<()> {
        let header = bytes.first_chunk::<8>().ok_or("Truncated shape record")?;
        let end = 8 + big(&header[4..])? * 2;
        let record = bytes.get(8..end).ok_or("Truncated geometry")?;
        let code = little(record)?;
        item.properties.push((
            "Shape".into(),
            format!("Record {} · type {code}", big(header)?),
        ));
        if let Some(projection) = self.projection {
            let (kind, paths) = geometry(record, code, projection)?;
            item.kind = kind;
            item.paths = paths;
        }
        self.offset += end;
        self.shapes = Some(&bytes[end..]);
        Ok(())
    }
}

fn big(bytes: &[u8]) -> Import<usize> {
    Ok(u32::from_be_bytes(*bytes.first_chunk().ok_or("Truncated shapefile length")?) as usize)
}
fn little(bytes: &[u8]) -> Import<usize> {
    Ok(u32::from_le_bytes(*bytes.first_chunk().ok_or("Truncated shapefile field")?) as usize)
}
fn ordinate(bytes: &[u8], at: usize) -> Import<f64> {
    let value = bytes.get(at..at + 8).ok_or("Truncated ordinate")?;
    Ok(f64::from_le_bytes(
        value.try_into().map_err(|_| "Invalid coordinate")?,
    ))
}

fn geometry(record: &[u8], code: usize, projection: Projection) -> Import<(Kind, Vec<Vec<Point>>)> {
    let kind = match code {
        0 => return Ok((Kind::Empty, Vec::new())),
        1 | 11 | 21 => {
            let z = (code == 11).then(|| ordinate(record, 20)).transpose()?;
            return Ok((
                Kind::Point,
                vec![vec![projection.position(
                    ordinate(record, 4)?,
                    ordinate(record, 12)?,
                    z,
                )?]],
            ));
        }
        8 | 18 | 28 => Kind::Point,
        3 | 13 | 23 => Kind::Line,
        5 | 15 | 25 => Kind::Polygon,
        _ => return Err(format!("Unsupported shapefile geometry type {code}")),
    };
    let paths = multipart(
        record,
        projection,
        kind,
        code == 13 || code == 15 || code == 18,
    )?;
    Ok((kind, paths))
}
fn multipart(
    record: &[u8],
    projection: Projection,
    kind: Kind,
    has_z: bool,
) -> Import<Vec<Vec<Point>>> {
    let (start, count, parts) = parts(record, kind)?;
    let mut paths = Vec::new();
    for range in parts.windows(2) {
        let mut path = Vec::new();
        for i in range[0]..range[1] {
            let at = start + i * 16;
            let z = has_z
                .then(|| ordinate(record, start + count * 16 + 16 + i * 8))
                .transpose()?;
            path.push(projection.position(ordinate(record, at)?, ordinate(record, at + 8)?, z)?)
        }
        if kind == Kind::Polygon {
            validate_ring(&path)?
        }
        paths.push(path);
    }
    Ok(paths)
}

fn parts(record: &[u8], kind: Kind) -> Import<(usize, usize, Vec<usize>)> {
    let metadata = record.get(36..).ok_or("Truncated shape bounds")?;
    let (start, count, mut parts) = if kind == Kind::Point {
        (40, little(metadata)?, vec![0])
    } else {
        let n = little(metadata)?;
        if n == 0 || n > MAX_PATHS {
            return Err("Invalid shapefile part count".into());
        }
        let end = 44 + 4 * n;
        let offsets = record.get(44..end).ok_or("Truncated part table")?;
        let parts = offsets
            .as_chunks::<4>()
            .0
            .iter()
            .map(|n| u32::from_le_bytes(*n) as usize)
            .collect::<Vec<_>>();
        (end, little(&metadata[4..])?, parts)
    };
    parts.push(count);
    if count > MAX_POINTS || parts.first() != Some(&0) || parts.windows(2).any(|r| r[0] >= r[1]) {
        return Err("Invalid shapefile point count or segment index".into());
    }
    Ok((start, count, parts))
}
