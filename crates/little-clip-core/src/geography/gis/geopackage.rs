//! Inspect checkpointed vector layers and tile pyramid metadata without loading
//! SQLite extensions, executing views or looking up sidecars.
use super::*;
use crate::sqlite_snapshot;
use rusqlite::{Connection, OptionalExtension, Row, types::ValueRef};

pub(in crate::geography) fn parse(bytes: &[u8], token: &AtomicBool) -> Import<Document> {
    if !matches!(bytes.get(68..72), Some(b"GPKG" | b"GP10" | b"GP11")) {
        return Err("Expected a GeoPackage application ID".into());
    }
    let mut db = sqlite_snapshot::open(bytes, 8 << 20).map_err(|e| e.to_string())?;
    sqlite_snapshot::authorize_reads(&mut db).map_err(|e| e.to_string())?;
    let mut data = Dataset::default();
    catalog(&db, &mut data, token).map_err(|e| format!("Cannot read GeoPackage · {e}"))?;
    check(token)?;
    data.finish("GeoPackage".into())
}

fn table(db: &Connection, name: &str) -> rusqlite::Result<bool> {
    let sql: Option<String> = db
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type='table' AND name=?1",
            [name],
            |row| row.get(0),
        )
        .optional()?;
    Ok(sql.is_some_and(|s| {
        s.trim_start()
            .get(..12)
            .is_some_and(|h| h.eq_ignore_ascii_case("CREATE TABLE"))
    }))
}

fn catalog(db: &Connection, data: &mut Dataset, token: &AtomicBool) -> rusqlite::Result<()> {
    if !table(db, "gpkg_contents")? {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let mut stmt = db.prepare("SELECT table_name,data_type FROM gpkg_contents LIMIT 65")?;
    let mut rows = stmt.query([])?;
    let mut count = 0;
    while let Some(row) = rows.next()? {
        if token.load(Ordering::Relaxed) {
            break;
        }
        let name = row.get_ref(0)?.as_str()?;
        let ty = row.get_ref(1)?.as_str()?;
        if count == 64 {
            data.notes
                .push("Only the first 64 layers are shown.".into());
            break;
        }
        count += 1;
        let result = import_table(db, data, name, ty, token);
        match result {
            Ok(true) => (),
            Ok(false) => break,
            Err(e) => data.notes.push(format!("{name} · {e}")),
        }
    }
    Ok(())
}

fn tile_layer(db: &Connection, data: &mut Dataset, name: &str) -> rusqlite::Result<bool> {
    if !table(db, "gpkg_tile_matrix")? {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let mut stmt = db.prepare(
        "SELECT zoom_level,matrix_width,matrix_height,tile_width,tile_height
         FROM gpkg_tile_matrix WHERE table_name=?1 LIMIT 64",
    )?;
    let mut rows = stmt.query([name])?;
    let mut values = Vec::new();
    while let Some(r) = rows.next()? {
        let value = |i| r.get::<_, i64>(i);
        values.push((
            format!("Zoom {}", value(0)?),
            format!(
                "{} × {} tiles · {} × {} px",
                value(1)?,
                value(2)?,
                value(3)?,
                value(4)?
            ),
        ));
    }
    Ok(data.add(name, feature(format!("{name} · tile pyramid"), values)))
}

fn read_layer(
    db: &Connection,
    data: &mut Dataset,
    name: &str,
    token: &AtomicBool,
) -> rusqlite::Result<bool> {
    let layer = metadata(db, data, name)?;
    let quoted = name.replace('"', "\"\"");
    let mut stmt = db.prepare(&format!("SELECT * FROM \"{quoted}\" LIMIT 4097"))?;
    let index = stmt.column_index(&layer.column)?;
    let labels = stmt.column_names().map(|v| clip(v, 96)).collect::<Vec<_>>();
    let mut rows = stmt.query([])?;
    let mut count = 0;
    let mut skipped = 0;
    while let Some(row) = rows.next()? {
        if token.load(Ordering::Relaxed) {
            return Ok(false);
        }
        count += 1;
        let mut attrs = attributes(row, &labels, index)?;
        attrs.push(("Layer".into(), name.into()));
        attrs.push(("Geometry".into(), layer.schema.clone()));
        let mut item = feature(format!("{name} · {count}"), attrs);

        if layer.geometry(row.get_ref(index)?, &mut item).is_err() {
            skipped += 1;
        }
        if !data.add(name, item) {
            return Ok(false);
        }
    }
    if skipped > 0 {
        data.notes.push(format!(
            "{name} · {skipped} invalid or unsupported geometries were omitted."
        ))
    }
    if count == 0 {
        return Ok(data.add(
            name,
            feature(
                format!("{name} · empty"),
                vec![("Geometry".into(), layer.schema)],
            ),
        ));
    }
    Ok(true)
}

fn attributes(row: &Row<'_>, labels: &[String], geometry: usize) -> rusqlite::Result<Attributes> {
    let mut fields = Vec::new();
    for (i, key) in labels.iter().enumerate().take(48) {
        if i == geometry {
            continue;
        }
        let value = match row.get_ref(i)? {
            ValueRef::Null => "∅".into(),
            ValueRef::Integer(n) => n.to_string(),
            ValueRef::Real(n) => n.to_string(),
            ValueRef::Text(s) => clip(&String::from_utf8_lossy(&s[..s.len().min(1024)]), 512),
            ValueRef::Blob(b) => format!("{} bytes", b.len()),
        };
        fields.push((key.clone(), value))
    }
    Ok(fields)
}

fn import_table(
    db: &Connection,
    data: &mut Dataset,
    name: &str,
    ty: &str,
    token: &AtomicBool,
) -> rusqlite::Result<bool> {
    if name.len() > 128 || name.contains('\0') || !table(db, name)? {
        data.notes
            .push("Skipped an unavailable or unsupported layer.".into());
        return Ok(true);
    }
    match ty {
        "features" => read_layer(db, data, name, token),
        "tiles" => tile_layer(db, data, name),
        _ => Ok(data.add(
            name,
            feature(name.into(), vec![("Content type".into(), clip(ty, 128))]),
        )),
    }
}

struct Layer {
    column: String,
    schema: String,
    srs: i32,
    projection: Option<Projection>,
}

impl Layer {
    fn geometry(&self, value: ValueRef<'_>, item: &mut RawFeature) -> Import<()> {
        let Some(projection) = self.projection else {
            return Ok(());
        };
        match value {
            ValueRef::Null => Ok(()),
            ValueRef::Blob(bytes) => wkb::attach(bytes, self.srs, projection, item),
            _ => Err("Missing geometry blob".into()),
        }
    }
}

fn metadata(db: &Connection, data: &mut Dataset, name: &str) -> rusqlite::Result<Layer> {
    if !table(db, "gpkg_geometry_columns")? {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let (column, ty, srs): (String, String, i32) = db.query_row(
        "SELECT column_name,geometry_type_name,srs_id
         FROM gpkg_geometry_columns WHERE table_name=?1",
        [name],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let epsg = if table(db, "gpkg_spatial_ref_sys")? {
        db.query_row(
            "SELECT organization_coordsys_id FROM gpkg_spatial_ref_sys
             WHERE srs_id=?1 AND organization='EPSG' COLLATE NOCASE",
            [srs],
            |r| r.get::<_, i32>(0),
        )
        .optional()?
        .unwrap_or(0)
    } else {
        srs
    };
    let projection = match epsg {
        4326 => Some(Projection::Geographic),
        3857 => Some(Projection::WebMercator),
        _ => {
            data.notes.push(format!(
                "{name} · unknown projection {srs}. Showing attributes only."
            ));
            None
        }
    };
    let schema = format!("{} · {} · SRS {srs}", clip(&column, 96), clip(&ty, 96));

    let schema = if epsg > 0 {
        data.epsg.insert(epsg);
        format!("{schema} · EPSG {epsg}")
    } else {
        schema
    };
    Ok(Layer {
        column,
        schema,
        srs,
        projection,
    })
}
