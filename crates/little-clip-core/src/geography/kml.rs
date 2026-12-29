//! Offline KML placemarks. Only the selected KML member of a KMZ is decompressed.
use super::{
    Document, Kind, MAX_BYTES, MAX_PATHS, MAX_POINTS, Node, Point, RawFeature, XmlFeatures,
    child_text, children, children_text, clip, map_xml, parse_instant, validate_ring, xml_point,
};
use crate::zip_content;

pub(super) fn archive(bytes: &[u8]) -> Result<Document, String> {
    let mut zip = zip_content::archive(bytes)?;
    let mut names = Vec::new();
    for name in zip.file_names() {
        let name = name.map_err(|error| error.to_string())?;
        if name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("kml"))
        {
            names.push(name);
        }
    }
    let name = match names.as_slice() {
        [] => return Err("KMZ contains no KML document".into()),
        [only] => only,
        _ => names
            .iter()
            .find(|name| name.eq_ignore_ascii_case("doc.kml"))
            .ok_or("KMZ contains several KML documents without a main doc.kml")?,
    }
    .to_string();
    parse(&zip_content::entry(&mut zip, &name, MAX_BYTES)?)
}

pub(super) fn parse(bytes: &[u8]) -> Result<Document, String> {
    let xml = map_xml(bytes)?;
    let root = xml.root_element();
    let namespace = root.tag_name().namespace();
    if root.tag_name().name() != "kml"
        || !matches!(
            namespace,
            None | Some(
                "http://www.opengis.net/kml/2.2"
                    | "http://earth.google.com/kml/2.2"
                    | "http://earth.google.com/kml/2.1"
                    | "http://earth.google.com/kml/2.0"
            )
        )
    {
        return Err("Expected a KML document".into());
    }
    let title = children(root, "Document")
        .chain(children(root, "Folder"))
        .next()
        .and_then(|node| child_text(node, "name"))
        .unwrap_or_default();
    let mut shapes = XmlFeatures::default();
    for node in nested(root, &["Document", "Folder"], &["Placemark"]) {
        placemark(node, &mut shapes)?;
    }
    shapes.finish(title, vec!["Showing placemark points, lines and polygon boundaries. Styles, overlays, extensions and links are ignored.".into()])
}

// Descend only through known containers, never into links, descriptions or extensions.
fn nested<'a>(
    root: Node<'a, 'a>,
    containers: &'static [&str],
    targets: &'static [&str],
) -> impl Iterator<Item = Node<'a, 'a>> {
    let namespace = root.tag_name().namespace();
    root.descendants().filter(move |node| {
        let tag = node.tag_name();
        targets.contains(&tag.name())
            && tag.namespace() == namespace
            && node
                .ancestors()
                .skip(1)
                .take_while(|&n| n != root)
                .all(|n| {
                    n.tag_name().namespace() == namespace
                        && containers.contains(&n.tag_name().name())
                })
    })
}

fn placemark(node: Node<'_, '_>, shapes: &mut XmlFeatures) -> Result<(), String> {
    let name = child_text(node, "name").unwrap_or_else(|| "Placemark".into());
    let properties = children_text(node, &["description", "address"]);
    let timestamp = children(node, "TimeStamp")
        .next()
        .and_then(|stamp| child_text(stamp, "when"))
        .and_then(|value| parse_instant(value.trim()));
    for geometry in nested(
        node,
        &["MultiGeometry"],
        &["Point", "LineString", "LinearRing", "Polygon"],
    ) {
        let (kind, paths) = geometry_paths(geometry, MAX_POINTS - shapes.points)?;
        shapes.push(RawFeature {
            name: clip(&name, 256),
            kind,
            paths,
            properties: properties.clone(),
            time_range: timestamp.map(|time| [time; 2]),
        })?;
    }
    Ok(())
}

fn geometry_paths(
    node: Node<'_, '_>,
    mut remaining: usize,
) -> Result<(Kind, Vec<Vec<Point>>), String> {
    if node.has_tag_name("Polygon") {
        let outer = children(node, "outerBoundaryIs")
            .next()
            .ok_or("KML polygon lacks an outer boundary")?;
        let mut paths = Vec::new();
        for boundary in std::iter::once(outer).chain(children(node, "innerBoundaryIs")) {
            if paths.len() >= MAX_PATHS {
                return Err("KML exceeds the 4,096-segment limit".into());
            }
            let ring = children(boundary, "LinearRing")
                .next()
                .ok_or("Missing KML polygon ring")?;
            let path = coordinates(ring, remaining)?;
            remaining -= path.len();
            paths.push(path);
        }
        return Ok((Kind::Polygon, paths));
    }
    let path = coordinates(node, remaining)?;
    let kind = match node.tag_name().name() {
        "Point" if path.len() == 1 => Kind::Point,
        "Point" => return Err("A KML point needs exactly one position".into()),
        _ if path.len() < 2 => return Err("A KML line needs at least two positions".into()),
        _ => Kind::Line,
    };
    Ok((kind, vec![path]))
}

fn coordinates(node: Node<'_, '_>, remaining: usize) -> Result<Vec<Point>, String> {
    let text = children(node, "coordinates")
        .next()
        .and_then(|n| n.text())
        .ok_or("Missing KML coordinates")?;
    let mut path = Vec::new();
    for tuple in text.split_ascii_whitespace() {
        if path.len() >= remaining {
            return Err("KML exceeds the 200,000-position limit".into());
        }
        let mut values = tuple.split(',');
        let point = xml_point(values.next(), values.next(), values.next(), String::new())?;
        if values.next().is_some() {
            return Err("Unexpected extra KML coordinate".into());
        }
        path.push(point);
    }
    if node.has_tag_name("LinearRing") {
        validate_ring(&path)?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    const HARBOR: &[u8] = include_bytes!("../../tests/fixtures/geography/harbor.kml");

    #[test]
    fn plain_and_compressed_placemarks_keep_holes_altitudes_and_dates() {
        let kmz = include_bytes!("../../tests/fixtures/geography/harbor.kmz");
        for doc in [parse(HARBOR).unwrap(), archive(kmz).unwrap()] {
            assert_eq!(doc.title, "Harbor map");
            assert_eq!(doc.points, 14);
            assert_eq!(doc.features.len(), 3);
            let park = &doc.features[0];
            assert_eq!(park.kind, Kind::Polygon);
            assert_eq!(park.paths.len(), 2);
            assert_eq!(park.properties[0].1, "Outer path and pond");
            assert_eq!(doc.features[1].kind, Kind::Point);
            assert_eq!(doc.features[2].name, "Ferry landing");
            assert_eq!(doc.features[2].elevation, Some([2.0, 12.0]));
            assert_eq!(
                doc.recorded_range().unwrap()[0].to_rfc3339(),
                "2026-11-09T15:00:00+00:00"
            );
        }
    }

    #[test]
    fn links_extensions_impostors_and_broken_positions_cannot_supply_geometry() {
        for xml in [
            r#"<kml><NetworkLink><Link><href>https://example.invalid/map.kml</href></Link></NetworkLink></kml>"#,
            r#"<kml><Placemark><ExtendedData><Point><coordinates>1,2</coordinates></Point></ExtendedData></Placemark></kml>"#,
            r#"<kml><Placemark xmlns="urn:foreign"><Point><coordinates>1,2</coordinates></Point></Placemark></kml>"#,
            r#"<kml><Placemark><Point><coordinates>NaN,0</coordinates></Point></Placemark></kml>"#,
            r#"<kml><Placemark><LinearRing><coordinates>0,0 1,0 1,1 0,1</coordinates></LinearRing></Placemark></kml>"#,
            r#"<!DOCTYPE kml [<!ENTITY p "1,2">]><kml><Placemark><Point><coordinates>&p;</coordinates></Point></Placemark></kml>"#,
        ] {
            assert!(parse(xml.as_bytes()).is_err(), "{xml}");
        }
        let dense = format!(
            "<kml><Placemark><LineString><coordinates>{}</coordinates></LineString></Placemark></kml>",
            "0,0 ".repeat(MAX_POINTS + 1)
        );
        assert!(parse(dense.as_bytes()).is_err());
    }

    #[test]
    fn kmz_reads_only_the_main_document_and_limits_expansion() {
        let pack = |members: &[(&str, &[u8])]| {
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for &(name, bytes) in members {
                zip.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(bytes).unwrap();
            }
            zip.finish().unwrap().into_inner()
        };
        assert!(archive(&pack(&[("secondary.kml", b"bad"), ("doc.kml", HARBOR)])).is_ok());
        assert!(archive(&pack(&[("folder/route.KML", HARBOR)])).is_ok());
        assert!(archive(&pack(&[("a.kml", HARBOR), ("b.kml", HARBOR)])).is_err());
        let large = pack(&[("doc.kml", &vec![b' '; MAX_BYTES + 1])]);
        assert!(archive(&large).err().unwrap().contains("import budget"));
    }
}
