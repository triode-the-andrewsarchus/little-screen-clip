//! Bounded traversal of the bookmark list and its local named destinations.

use super::PdfOutlineEntry;
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{HashMap, HashSet};

const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 16_384;
const MAX_TITLE_BYTES: usize = 4 * 1024;

pub(super) fn read(document: &Document) -> Result<Vec<PdfOutlineEntry>, String> {
    let catalog = document.catalog().map_err(|error| error.to_string())?;
    let Ok(root) = catalog.get(b"Outlines") else {
        return Ok(Vec::new());
    };
    let root = dictionary(document, root)?;
    let Ok(first) = root.get(b"First") else {
        return Ok(Vec::new());
    };
    let destinations = named_destinations(document, catalog)?;
    let pages: HashMap<_, _> = document
        .page_iter()
        .enumerate()
        .map(|(index, id)| (id, index + 1))
        .collect();
    let mut pending = vec![(first, 0)];
    let mut visited = HashSet::new();
    let mut entries = Vec::new();

    while let Some((object, depth)) = pending.pop() {
        let node = dictionary(document, object)?;
        visit(node, depth, &mut visited)?;
        if let Some(entry) = bookmark(document, node, depth, &destinations, &pages) {
            entries.push(entry);
        }
        if let Ok(next) = node.get(b"Next") {
            pending.push((next, depth));
        }
        if let Ok(child) = node.get(b"First") {
            pending.push((child, depth + 1));
        }
    }
    Ok(entries)
}

fn dictionary<'a>(document: &'a Document, object: &'a Object) -> Result<&'a Dictionary, String> {
    document
        .dereference(object)
        .and_then(|(_, object)| object.as_dict())
        .map_err(|error| error.to_string())
}

fn visit(
    node: &Dictionary,
    depth: usize,
    visited: &mut HashSet<*const Dictionary>,
) -> Result<(), String> {
    if depth >= MAX_DEPTH || visited.len() >= MAX_NODES {
        return Err("PDF outline or destination tree exceeds its traversal limit".into());
    }
    if !visited.insert(std::ptr::from_ref(node)) {
        return Err("PDF outline or destination tree contains repeated nodes".into());
    }
    Ok(())
}

fn bookmark(
    document: &Document,
    node: &Dictionary,
    depth: usize,
    destinations: &HashMap<&[u8], ObjectId>,
    pages: &HashMap<ObjectId, usize>,
) -> Option<PdfOutlineEntry> {
    let target = match node.get_deref(b"A", document).and_then(Object::as_dict) {
        Ok(action) if action.get(b"S").and_then(Object::as_name).ok()? == b"GoTo" => {
            action.get_deref(b"D", document).ok()?
        }
        Ok(_) => return None,
        Err(_) => node.get_deref(b"Dest", document).ok()?,
    };
    let id = match target {
        Object::Name(name) | Object::String(name, _) => *destinations.get(name.as_slice())?,
        _ => destination_page(document, target)?,
    };
    let page = *pages.get(&id)?;
    let title = node.get_deref(b"Title", document).ok()?;
    if title.as_str().ok()?.len() > MAX_TITLE_BYTES {
        return None;
    }
    let title = lopdf::decode_text_string(title).ok()?;
    Some(PdfOutlineEntry { title, page, depth })
}

fn destination_page(document: &Document, target: &Object) -> Option<ObjectId> {
    let (_, target) = document.dereference(target).ok()?;
    let target = match target {
        Object::Dictionary(node) => node.get_deref(b"D", document).ok()?,
        value => value,
    };
    let [page, _, ..] = target.as_array().ok()?.as_slice() else {
        return None;
    };
    page.as_reference().ok()
}

fn named_destinations<'a>(
    document: &'a Document,
    catalog: &'a Dictionary,
) -> Result<HashMap<&'a [u8], ObjectId>, String> {
    let mut destinations = HashMap::new();
    if let Ok(legacy) = catalog
        .get_deref(b"Dests", document)
        .and_then(Object::as_dict)
    {
        if legacy.len() > MAX_NODES {
            return Err("PDF named destinations exceed the entry limit".into());
        }
        destinations.extend(legacy.iter().filter_map(|(name, target)| {
            destination_page(document, target).map(|page| (name.as_slice(), page))
        }));
    }
    if let Ok(names) = catalog
        .get_deref(b"Names", document)
        .and_then(Object::as_dict)
        && let Ok(tree) = names.get(b"Dests")
    {
        read_name_tree(document, tree, &mut destinations)?;
    }
    Ok(destinations)
}

fn read_name_tree<'a>(
    document: &'a Document,
    tree: &'a Object,
    destinations: &mut HashMap<&'a [u8], ObjectId>,
) -> Result<(), String> {
    let mut pending = vec![(tree, 0)];
    let mut visited = HashSet::new();
    let mut entries = destinations.len();
    while let Some((object, depth)) = pending.pop() {
        let node = dictionary(document, object)?;
        visit(node, depth, &mut visited)?;
        if let Ok(kids) = node.get_deref(b"Kids", document).and_then(Object::as_array) {
            if pending.len() + visited.len() + kids.len() > MAX_NODES {
                return Err("PDF named destinations exceed the node limit".into());
            }
            pending.extend(kids.iter().rev().map(|child| (child, depth + 1)));
        }
        if let Ok(names) = node
            .get_deref(b"Names", document)
            .and_then(Object::as_array)
        {
            let (pairs, _) = names.as_chunks::<2>();
            entries += pairs.len();
            if entries > MAX_NODES {
                return Err("PDF named destinations exceed the entry limit".into());
            }
            destinations.extend(pairs.iter().filter_map(|[key, target]| {
                Some((key.as_str().ok()?, destination_page(document, target)?))
            }));
        }
    }
    Ok(())
}
