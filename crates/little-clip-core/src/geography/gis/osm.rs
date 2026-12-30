//! Resolve local OSM node references only. Missing references split a way.
use super::*;
use crate::geography::{Node, children, map_xml, xml_point};
use std::collections::{HashMap, HashSet};

type Nodes = HashMap<i64, Point>;

pub(in crate::geography) fn parse(bytes: &[u8], token: &AtomicBool) -> Import<Document> {
    let xml = map_xml(bytes)?;
    let root = xml.root_element();
    if !root.has_tag_name("osm") {
        return Err("Expected OpenStreetMap XML".into());
    }
    let nodes = positions(root, token)?;
    let mut dataset = Dataset::default();
    let mut used = HashSet::new();
    let mut missing = 0usize;
    for way in children(root, "way") {
        check(token)?;
        let (layer, mut item) = attributes(way, "Ways")?;
        item.paths = paths(way, &nodes, &mut used, &mut missing, token)?;
        item.kind = way_kind(&item);
        if !dataset.add(layer, item) {
            return dataset.finish("OpenStreetMap".into());
        }
    }
    if missing > 0 {
        dataset.notes.push(format!(
            "{missing} unresolved node references. Gaps are shown separately."
        ));
    }
    if !add_nodes(root, &nodes, &used, &mut dataset, token)? {
        return dataset.finish("OpenStreetMap".into());
    }
    add_relations(root, &mut dataset, token)?;
    dataset.finish("OpenStreetMap".into())
}

fn number(node: Node<'_, '_>, key: &str) -> Import<i64> {
    node.attribute(key)
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("Expected an OSM {key} number"))
}

fn positions(root: Node<'_, '_>, token: &AtomicBool) -> Import<Nodes> {
    let mut nodes = Nodes::new();
    for node in children(root, "node") {
        check(token)?;
        if nodes.len() >= MAX_POINTS {
            return Err("OSM exceeds 200,000 nodes".into());
        }
        let id = number(node, "id")?;
        if nodes
            .insert(
                id,
                xml_point(
                    node.attribute("lon"),
                    node.attribute("lat"),
                    None,
                    String::new(),
                )?,
            )
            .is_some()
        {
            return Err("Duplicate OSM node identifier".into());
        }
    }
    Ok(nodes)
}

fn add_nodes(
    root: Node<'_, '_>,
    nodes: &Nodes,
    used: &HashSet<i64>,
    dataset: &mut Dataset,
    token: &AtomicBool,
) -> Import<bool> {
    for node in children(root, "node") {
        check(token)?;
        let id = number(node, "id")?;
        if used.contains(&id) && children(node, "tag").next().is_none() {
            continue;
        }
        let (layer, mut item) = attributes(node, "Nodes")?;
        item.kind = Kind::Point;
        item.paths
            .push(vec![nodes.get(&id).ok_or("Missing OSM node")?.clone()]);
        if !dataset.add(layer, item) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn attributes(node: Node<'_, '_>, default: &'static str) -> Import<(&'static str, RawFeature)> {
    let mut values = children(node, "tag")
        .filter_map(|t| Some((clip(t.attribute("k")?, 96), clip(t.attribute("v")?, 512))))
        .take(48)
        .collect::<Attributes>();
    let layer = values
        .iter()
        .find_map(|(k, _)| {
            Some(match k.as_str() {
                "highway" => "Roads and paths",
                "railway" => "Rail",
                "building" => "Buildings",
                "natural" => "Natural features",
                "waterway" => "Waterways",
                "landuse" => "Land use",
                "amenity" => "Amenities",
                "place" => "Places",
                _ => return None,
            })
        })
        .unwrap_or(default);
    for key in ["id", "timestamp", "user", "version", "changeset"] {
        if let Some(value) = node.attribute(key) {
            values.push((key.into(), clip(value, 128)))
        }
    }
    let label = format!("{} {}", node.tag_name().name(), number(node, "id")?);
    Ok((layer, feature(label, values)))
}

fn way_kind(item: &RawFeature) -> Kind {
    let [path] = item.paths.as_slice() else {
        return if item.paths.is_empty() {
            Kind::Empty
        } else {
            Kind::Line
        };
    };
    if path.len() < 4
        || path[0].lon != path[path.len() - 1].lon
        || path[0].lat != path[path.len() - 1].lat
    {
        return Kind::Line;
    }
    let area = item
        .properties
        .iter()
        .find(|(key, _)| key == "area")
        .map(|(_, v)| v == "yes")
        .unwrap_or_else(|| {
            item.properties.iter().any(|(k, _)| {
                matches!(
                    k.as_str(),
                    "building" | "landuse" | "amenity" | "leisure" | "water"
                )
            })
        });
    if area { Kind::Polygon } else { Kind::Line }
}

fn paths(
    way: Node<'_, '_>,
    nodes: &Nodes,
    used: &mut HashSet<i64>,
    missing: &mut usize,
    token: &AtomicBool,
) -> Import<Vec<Vec<Point>>> {
    let mut paths = vec![];
    let mut line = Vec::new();
    for reference in children(way, "nd") {
        check(token)?;
        let id = number(reference, "ref")?;
        if let Some(p) = nodes.get(&id) {
            used.insert(id);
            line.push(p.clone());
        } else {
            *missing += 1;
            if !line.is_empty() {
                paths.push(std::mem::take(&mut line));
            }
        }
    }
    if !line.is_empty() {
        paths.push(line)
    }

    Ok(paths)
}

fn add_relations(root: Node<'_, '_>, dataset: &mut Dataset, token: &AtomicBool) -> Import<()> {
    for relation in children(root, "relation") {
        check(token)?;
        let (_, mut item) = attributes(relation, "Relations")?;
        item.properties.push((
            "Members".into(),
            children(relation, "member").count().to_string(),
        ));
        for member in children(relation, "member").take(32) {
            let label = |key| clip(member.attribute(key).unwrap_or(""), 96);
            item.properties
                .push((format!("{} {}", label("type"), label("ref")), label("role")));
        }
        if !dataset.add("Relations", item) {
            break;
        }
    }
    if dataset.layers.contains_key("Relations") {
        dataset
            .notes
            .push("Relations list their first 32 members. Ways are drawn individually.".into());
    }

    Ok(())
}
