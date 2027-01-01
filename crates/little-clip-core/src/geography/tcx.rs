//! Garmin Training Center activities and courses with explicit GPS gaps.
use super::{
    Document, Kind, Node, Point, RawFeature, XmlFeatures, child_text, children, children_text,
    clip, map_xml, xml_point,
};

pub(super) fn parse(bytes: &[u8]) -> Result<Document, String> {
    let xml = map_xml(bytes)?;
    let root = xml.root_element();
    if !root.has_tag_name("TrainingCenterDatabase")
        || !matches!(
            root.tag_name().namespace(),
            None | Some("http://www.garmin.com/xmlschemas/TrainingCenterDatabase/v2")
        )
    {
        return Err("Expected a TCX Training Center Database v2 document".into());
    }
    let mut shapes = XmlFeatures::default();
    let mut readings = super::Sensors::default();
    for group in root
        .children()
        .filter(|node| node.tag_name().namespace() == root.tag_name().namespace())
    {
        match group.tag_name().name() {
            "Activities" => {
                for activity in children(group, "Activity") {
                    if let Some(sport) = activity.attribute("Sport") {
                        readings.sport(sport);
                    }
                    let tracks = children(activity, "Lap").flat_map(|lap| {
                        readings.tcx_lap(lap);
                        children(lap, "Track")
                    });
                    let name = activity
                        .attribute("Sport")
                        .map(|s| clip(s, 256))
                        .unwrap_or_else(|| "Activity".into());
                    track(&mut shapes, activity, name, tracks)?;
                }
            }
            "Courses" => {
                for course in children(group, "Course") {
                    read_course(&mut shapes, course)?;
                }
            }
            _ => {}
        }
    }
    let title = shapes
        .raw
        .first()
        .map(|f| f.name.clone())
        .unwrap_or_default();
    let mut document = shapes.finish(
        title,
        vec!["Showing GPS positions only. Missing fixes break tracks.".into()],
    )?;
    document.track.sensors = readings;
    Ok(document)
}

fn read_course(shapes: &mut XmlFeatures, course: Node<'_, '_>) -> Result<(), String> {
    let name = child_text(course, "Name").unwrap_or_else(|| "Course".into());
    track(shapes, course, name, children(course, "Track"))?;
    for cue in children(course, "CoursePoint") {
        if let Some(point) = position(cue)? {
            shapes.push(RawFeature {
                name: child_text(cue, "Name").unwrap_or_else(|| "Course point".into()),
                kind: Kind::Point,
                paths: vec![vec![point]],
                properties: children_text(cue, &["PointType", "Notes"]),
                time_range: None,
            })?;
        }
    }
    Ok(())
}

fn track<'a>(
    shapes: &mut XmlFeatures,
    parent: Node<'a, 'a>,
    name: String,
    tracks: impl Iterator<Item = Node<'a, 'a>>,
) -> Result<(), String> {
    let mut paths = Vec::new();
    for track in tracks {
        let mut path = Vec::new();
        for sample in children(track, "Trackpoint") {
            match position(sample)? {
                Some(point) => path.push(point),
                None if !path.is_empty() => paths.push(std::mem::take(&mut path)),
                None => {}
            }
        }
        if !path.is_empty() {
            paths.push(path);
        }
    }
    if paths.is_empty() {
        return Ok(());
    }
    shapes.push(RawFeature {
        name,
        kind: Kind::Line,
        paths,
        properties: children_text(parent, &["Id", "Notes"]),
        time_range: None,
    })
}

fn position(sample: Node<'_, '_>) -> Result<Option<Point>, String> {
    let Some(position) = children(sample, "Position").next() else {
        return Ok(None);
    };
    xml_point(
        child_text(position, "LongitudeDegrees").as_deref(),
        child_text(position, "LatitudeDegrees").as_deref(),
        child_text(sample, "AltitudeMeters").as_deref(),
        child_text(sample, "Time").unwrap_or_default(),
    )
    .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activities_preserve_timing_and_elevation_without_bridging_lost_fixes() {
        let doc = parse(include_bytes!("../../tests/fixtures/geography/harbor.tcx")).unwrap();
        let run = &doc.features[0];
        assert_eq!(run.name, "Running");
        assert_eq!(run.points, 4);
        assert_eq!(run.paths.len(), 2);
        assert_eq!(run.paths[1][0].distance_m, run.paths[0][1].distance_m);
        assert_eq!(run.elevation, Some([12.0, 45.0]));
        let [start, end] = doc.recorded_range().unwrap();
        assert_eq!((end - start).num_seconds(), 420);
    }

    #[test]
    fn course_tracks_remain_separate_and_cues_are_selectable() {
        let doc = parse(br#"<TrainingCenterDatabase><Courses><Course><Name>Summit</Name>
          <Track><Trackpoint><Position><LatitudeDegrees>1</LatitudeDegrees><LongitudeDegrees>2</LongitudeDegrees></Position></Trackpoint></Track>
          <Track><Trackpoint><Position><LatitudeDegrees>2</LatitudeDegrees><LongitudeDegrees>3</LongitudeDegrees></Position></Trackpoint></Track>
          <CoursePoint><Name>Turn</Name><Position><LatitudeDegrees>1</LatitudeDegrees><LongitudeDegrees>2</LongitudeDegrees></Position></CoursePoint>
        </Course></Courses></TrainingCenterDatabase>"#).unwrap();
        assert_eq!(doc.features[0].paths.len(), 2);
        assert_eq!(doc.features[0].distance_m, 0.0);
        assert_eq!(doc.features[1].name, "Turn");
        assert_eq!(doc.features[1].kind, Kind::Point);
    }

    #[test]
    fn indoor_foreign_or_out_of_range_positions_never_become_map_points() {
        for sample in [
            "<Time>2026-01-01T12:00:00Z</Time>",
            "<Position><LatitudeDegrees>91</LatitudeDegrees><LongitudeDegrees>0</LongitudeDegrees></Position>",
            "<Position xmlns='urn:other'><LatitudeDegrees>1</LatitudeDegrees><LongitudeDegrees>2</LongitudeDegrees></Position>",
        ] {
            let xml = format!(
                "<TrainingCenterDatabase><Activities><Activity><Lap><Track><Trackpoint>{sample}</Trackpoint></Track></Lap></Activity></Activities></TrainingCenterDatabase>"
            );
            assert!(parse(xml.as_bytes()).is_err());
        }
    }
}
