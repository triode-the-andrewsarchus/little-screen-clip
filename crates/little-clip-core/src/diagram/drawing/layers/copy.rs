//! Remap just the selected records. Unrelated malformed neighbors do not
//! participate, and embedded resources stay shared by ID in the original file.
use super::*;
use excalidraw_document::{ElementId, GroupId, IdMap, OpaquePolicy};

impl Scene {
    pub(super) fn duplicate(
        &self,
        document: &mut Document,
        selected: &BTreeSet<usize>,
        by: [f64; 2],
    ) -> Result<(), Error> {
        let old = elements(document)?;
        if old.len() + selected.len() > MAX_ELEMENTS {
            return Err(invalid(
                "A copy would exceed the 2048-element canvas budget.",
            ));
        }
        let ids: HashSet<_> = selected
            .iter()
            .filter_map(|i| old[*i]["id"].as_str())
            .collect();
        let mut files = serde_json::Map::new();
        let mut copies = Vec::new();
        let mut map = IdMap::default();
        let tail = old.iter().filter_map(|v| v["index"].as_str()).max();
        for &i in selected {
            let value = &old[i];
            copy_references(value, document, &mut map, &mut files)?;
            let index = copy_index(tail, old.len() + copies.len())?;
            let mut shape = copy_shape(value, by, index)?;
            edits::retain_links(&mut shape, value, |id| ids.contains(id));
            copies.push(Value::Object(shape.into_object()));
        }
        let mut batch = Document::new("little-screen-clip");
        batch.set_root("files", Value::Object(files))?;
        batch.set_root("elements", Value::Array(copies))?;
        let remapped = batch.remap_ids(&map, OpaquePolicy::Preserve)?;
        let mut next = old.to_vec();
        next.extend_from_slice(elements(&remapped.document)?);
        document.set_root("elements", Value::Array(next))
    }
}

fn copy_references(
    value: &Value,
    document: &Document,
    map: &mut IdMap,
    files: &mut excalidraw_document::Object,
) -> Result<(), Error> {
    let id = value["id"]
        .as_str()
        .ok_or_else(|| invalid("Missing element identity"))?;
    map.elements
        .insert(id.into(), ElementId(uuid::Uuid::new_v4().to_string()));
    for group in groups(value) {
        map.groups
            .entry(group.into())
            .or_insert_with(|| GroupId(uuid::Uuid::new_v4().to_string()));
    }
    if let Some(file) = value["fileId"].as_str() {
        let data = document
            .as_object()
            .get("files")
            .and_then(|v| v.get(file))
            .ok_or_else(|| invalid("The selected image is missing its embedded file."))?;
        files.entry(file).or_insert_with(|| data.clone());
    }

    Ok(())
}
fn copy_shape(value: &Value, by: [f64; 2], index: Value) -> Result<Element, Error> {
    let bounds = Bounds::read(value).ok_or_else(|| invalid("Invalid object geometry"))?;
    let mut shape = Element::from_object(value.as_object().unwrap().clone());
    edits::set_position(&mut shape, [bounds.x + by[0], bounds.y + by[1]])?;
    shape.set_raw("index", index);
    shape.set_raw("version", json!(1));
    stamp(&mut shape);
    Ok(shape)
}

/// A nonzero fractional suffix sorts after the previous key. Reuse the
/// suffix on repeated copies to avoid unbounded key growth.
fn copy_index(last: Option<&str>, ordinal: usize) -> Result<Value, Error> {
    let Some(last) = last else {
        return Ok(Value::Null);
    };
    if last.len() > 256 || !last.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(invalid(
            "Invalid layer order key. Check the index in Source.",
        ));
    }
    if let Some((prefix, part)) = last.strip_suffix('V').and_then(|s| s.rsplit_once('V'))
        && part.len() == 4
        && part.parse::<usize>().is_ok_and(|v| v < ordinal)
        && prefix.len() >= 2
    {
        return Ok(json!(format!("{prefix}V{ordinal:04}V")));
    }
    Ok(json!(format!("{last}V{ordinal:04}V")))
}
