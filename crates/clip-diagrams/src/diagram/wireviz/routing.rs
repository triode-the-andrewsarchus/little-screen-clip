//! Keep the native table layout and port positions. Crossovers need a
//! longer run than straight leads, especially when several rows reverse.
use super::{Conductor, Endpoint, Harness};
use std::collections::HashMap;
use svgtypes::{SimplePathSegment, SimplifyingPathParser};

#[derive(Default)]
pub(super) struct Crossings {
    crowded: bool,
    offsets: HashMap<usize, f64>,
}

impl Crossings {
    pub(super) fn plan(harness: &Harness) -> Self {
        let mut pairs = HashMap::<_, Vec<_>>::new();
        for (id, link) in harness.links.iter().enumerate() {
            use Endpoint::{Cable, Pin};
            let mut ends = link.endpoints;
            if matches!(ends[0], Cable { .. }) {
                ends.reverse();
            }
            let [
                Pin { connector, pin },
                Cable {
                    cable,
                    conductor: Conductor::Wire(wire),
                },
            ] = ends
            else {
                continue;
            };
            pairs
                .entry((connector, cable))
                .or_default()
                .push((pin, wire, id));
        }
        let mut plan = Self::default();
        for rows in pairs.values_mut().filter(|rows| rows.len() >= 3) {
            rows.sort_unstable();
            plan.read_rows(rows);
        }
        plan
    }

    fn read_rows(&mut self, rows: &[(usize, usize, usize)]) {
        let mut highest = 0;
        for &(_, wire, _) in rows {
            highest = highest.max(wire);
            self.crowded |= highest - wire >= 2;
        }
        // In a reversed run all the symmetrical splines meet at a single
        // point. Shift the two handles together along the run, in pin order.
        for run in rows.chunk_by(|a, b| a.0 + 1 == b.0 && b.1 + 1 == a.1) {
            if run.len() < 3 {
                continue;
            }
            for (i, &(_, _, id)) in run.iter().enumerate() {
                let phase = i as f64 / (run.len() - 1) as f64 - 0.5;
                if phase != 0. {
                    self.offsets.insert(id, phase * 0.48);
                }
            }
        }
    }

    pub(super) fn separation(&self, harness: &Harness) -> f64 {
        if !self.crowded {
            return 0.7;
        }
        // Graphviz applies rank separation to every column. Limit the width
        // penalty on long runs with several cables.
        let cables = harness.cables.iter().filter(|cable| cable.used).count();
        0.7 + 1.4 / (cables.max(1) as f64).sqrt()
    }

    pub(super) fn stagger(&self, svg: String) -> Result<String, String> {
        if self.offsets.is_empty() {
            return Ok(svg);
        }
        let tree = super::super::svg_document(&svg)?;
        let mut edits = Vec::new();
        for group in tree.descendants().filter(|node| node.has_tag_name("g")) {
            let shift = group
                .attribute("id")
                .and_then(|id| id.strip_prefix("graph-0-wireviz-link-"))
                .and_then(|index| index.parse::<usize>().ok())
                .and_then(|id| self.offsets.get(&id));
            let Some(&shift) = shift else { continue };
            // The gray outlines and every color band move together.
            let bands = group
                .children()
                .filter_map(|node| node.attribute_node("d"))
                .map(|path| Some((path.range_value(), bend(path.value(), shift)?)))
                .collect::<Option<Vec<_>>>();
            if let Some(bands) = bands {
                edits.extend(bands);
            }
        }
        let adjusted = little_clip_core::diagram::apply_edits(&svg, edits)?;
        Ok(if adjusted.len() <= super::super::MAX_SVG {
            adjusted
        } else {
            svg
        })
    }
}

/// Adjust only a direct left-to-right cubic. A multi-segment route may
/// detour around another component and must stay on the native path.
fn bend(d: &str, shift: f64) -> Option<String> {
    use SimplePathSegment::{CurveTo, MoveTo};
    let mut segments = SimplifyingPathParser::from(d);
    let MoveTo { x: start, y: top } = segments.next()?.ok()? else {
        return None;
    };
    let CurveTo {
        x1,
        y1,
        x2,
        y2,
        x,
        y,
    } = segments.next()?.ok()?
    else {
        return None;
    };
    let dx = x - start;
    if segments.next().is_some() || dx <= 0. {
        return None;
    }
    let offset = dx * shift;
    let (a, b) = (x1 + offset, x2 + offset);
    if a.min(b) <= start || a.max(b) >= x {
        return None;
    }
    Some(format!(
        "M {start} {top} C {} {y1} {} {y2} {x} {y}",
        a as f32, b as f32
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::diagram::wireviz;

    #[test]
    fn straight_runs_and_a_single_pair_swap_keep_the_compact_spacing() {
        let source = "connectors:\n  A: {pincount: 4}\n  B: {pincount: 4}\ncables:\n  W: {wirecount: 4}\nconnections:\n  - [{A: [1-4]}, {W: [1-4]}, {B: [1, 2, 4, 3]}]\n";
        let harness = wireviz::parse(source).unwrap();
        let plan = Crossings::plan(&harness);
        assert_eq!(plan.separation(&harness), 0.7);
        assert!(plan.offsets.is_empty());
    }

    #[test]
    fn reversed_conductors_cross_in_different_places_on_either_side_of_the_cable() {
        let source = "connectors:\n  A: {pincount: 3}\n  B: {pincount: 3}\ncables:\n  W: {colors: [WH, BN, GN]}\nconnections:\n  - [{A: [3-1]}, {W: [1-3]}, {B: [3-1]}]\n";
        let harness = wireviz::parse(source).unwrap();
        let plan = Crossings::plan(&harness);
        assert!(plan.separation(&harness) > 1.5);
        assert_eq!(plan.offsets.len(), 4);
        let (svg, _) = super::super::svg(source).unwrap();
        let tree = super::super::super::svg_document(&svg).unwrap();
        let mut centers = Vec::new();
        for i in 0..harness.links.len() {
            let id = format!("graph-0-wireviz-link-{i}");
            let group = tree
                .descendants()
                .find(|node| node.attribute("id") == Some(&id))
                .unwrap();
            let paths = group
                .children()
                .filter_map(|node| node.attribute("d"))
                .collect::<Vec<_>>();
            assert_eq!(paths.len(), 3);
            let mut curve = SimplifyingPathParser::from(paths[1]);
            let Some(Ok(SimplePathSegment::MoveTo { x: start, .. })) = curve.next() else {
                panic!()
            };
            let Some(Ok(SimplePathSegment::CurveTo { x1, x2, x, .. })) = curve.next() else {
                panic!()
            };
            centers.push((start + 3. * x1 + 3. * x2 + x) / 8.);
        }
        centers.sort_by(f64::total_cmp);
        assert!(centers.windows(2).all(|w| w[1] - w[0] > 8.), "{centers:?}");
    }

    #[test]
    fn direct_bends_preserve_anchors_and_leave_detours_intact() {
        let path = "M 20 15 C 65 15 85 75 120 75";
        assert_eq!(bend(path, -0.2).unwrap(), "M 20 15 C 45 15 65 75 120 75");
        assert!(bend(&format!("{path} L 126 80"), 0.2).is_none());
        assert!(bend("M 120 75 C 85 75 65 15 20 15", 0.2).is_none());
        assert!(bend("M 10 10 L 20 20", -0.2).is_none());
    }
}
