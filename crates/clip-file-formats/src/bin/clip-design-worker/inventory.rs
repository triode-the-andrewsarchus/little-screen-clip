//! Count records in a bounded, read-only database snapshot. No preview,
//! attributed string, layer bitmap or file referenced by a row is loaded.
use super::*;
use little_clip_core::image_document::Inventory;

pub(super) fn read(file: File, ext: &str) -> Result<Inventory> {
    let (db, pro) = match ext {
        "clip" => return clip(&file),
        "pxd" | "pxm" => {
            let (mut archive, first) = package(&file)?;
            project_index(&mut archive, &file, first)?
        }
        "pxd-directory" | "pxm-directory" => (
            database(&file, 0, file.metadata()?.len())?,
            ext == "pxd-directory",
        ),
        _ => return Err("Unsupported design inventory".into()),
    };
    let query = if pro {
        "SELECT 1 FROM document_layers"
    } else {
        "SELECT 1 FROM document_layer"
    };
    Ok(Inventory {
        dimensions: index::dimensions(&db, pro).unwrap_or(None),
        layers: count(&db, query).ok(),
        ..Default::default()
    })
}

fn count(db: &rusqlite::Connection, query: &str) -> Result<usize> {
    let mut stmt = db.prepare(query)?;
    let mut rows = stmt.query([])?;
    let mut count = 0;
    while rows.next()?.is_some() {
        count += 1;
        if count > 65536 {
            return Err("Layer budget exceeded".into());
        }
    }
    Ok(count)
}

fn database(file: &File, offset: u64, size: u64) -> Result<rusqlite::Connection> {
    if size > MEMBER_LIMIT as u64 {
        return Err("Design index too large".into());
    }
    let mut bytes = vec![0; size as usize];
    file.read_exact_at(&mut bytes, offset)?;
    open_index(&bytes)
}

fn clip(file: &File) -> Result<Inventory> {
    let db = clip_database(file)?;
    let (width, height): (f64, f64) = db.query_row(
        "SELECT CanvasWidth, CanvasHeight FROM Canvas LIMIT 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(Inventory {
        dimensions: Some((width as u32, height as u32)),
        layers: count(&db, "SELECT 1 FROM Layer").ok(),
        ..Default::default()
    })
}

fn clip_database(file: &File) -> Result<rusqlite::Connection> {
    let mut header = [0; 16];
    file.read_exact_at(&mut header, 0)?;
    if &header[..8] != b"CSFCHUNK" {
        return Err("Missing Clip Studio header".into());
    }
    let length = file.metadata()?.len();
    let mut at = 24;
    for _ in 0..65536 {
        file.read_exact_at(&mut header, at)?;
        let size = u64::from_be_bytes(header[8..].try_into()?);
        at += 16;
        if !header.starts_with(b"CHNK") || size > length.saturating_sub(at) {
            break;
        }
        if &header[..8] == b"CHNKSQLi" {
            return database(file, at, size);
        }
        at += size;
    }
    Err("Missing Clip Studio database".into())
}
