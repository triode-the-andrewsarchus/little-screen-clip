//! Shared geometry for the editor and fabrication drawing, in view units.
use crate::{
    model::GenderLabels,
    project::{Build, labels},
    report::core,
    wireviz::{Conductor, Endpoint, Harness, LinkKind, colors},
};
use emath::{Pos2, Rect, Vec2, pos2, vec2};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

mod channels;
mod tracks;
use channels::{Channels, Path};

pub const WIDTH: f32 = 162.;
pub const HEADER: f32 = 50.;
pub const ROW: f32 = 28.;
const GUTTER: Vec2 = Vec2::new(34., 20.);

pub fn block_size(rows: usize) -> Vec2 {
    vec2(WIDTH, HEADER + rows as f32 * ROW + 6.)
}
pub struct Port {
    pub endpoint: Endpoint,
    pub id: String,
    pub label: String,
    pub bands: Vec<[u8; 3]>,
}
pub struct Block {
    pub name: String,
    pub subtitle: String,
    pub body: Endpoint,
    pub rect: Rect,
    pub ports: Vec<Port>,
    pub folded: bool,
}
pub struct Trace {
    pub endpoints: [Endpoint; 2],
    pub points: Vec<Pos2>,
    pub bands: Vec<[u8; 3]>,
    pub mating: bool,
}
pub struct Drawing {
    pub blocks: Vec<Block>,
    pub traces: Vec<Trace>,
    pub bounds: Rect,
}

fn index(h: &Harness, e: Endpoint) -> usize {
    match e {
        Endpoint::Pin { connector, .. } | Endpoint::Connector(connector) => connector,
        Endpoint::Cable { cable, .. } => h.connectors.len() + cable,
    }
}
fn columns(h: &Harness) -> Vec<usize> {
    let count = h.connectors.len() + h.cables.len();
    let mut edges = vec![BTreeSet::new(); count];
    let mut pending = vec![0; count];
    let mut depth = vec![0; count];
    for link in &h.links {
        let [a, z] = link.endpoints.map(|e| index(h, e));
        if a != z && edges[a].insert(z) {
            pending[z] += 1;
        }
    }
    let mut ready: VecDeque<_> = (0..count).filter(|&i| pending[i] == 0).collect();
    while let Some(i) = ready.pop_front() {
        for &next in &edges[i] {
            depth[next] = depth[next].max(depth[i] + 1);
            pending[next] -= 1;
            if pending[next] == 0 {
                ready.push_back(next);
            }
        }
    }
    for (i, column) in depth.iter_mut().enumerate() {
        if pending[i] != 0 || (i >= h.connectors.len() && *column == 0) {
            *column = usize::from(i >= h.connectors.len());
        }
    }
    depth
}
fn ink(color: Option<&str>) -> Vec<[u8; 3]> {
    color
        .and_then(|s| colors::bands(s).ok())
        .unwrap_or_default()
}
fn blocks(h: &Harness, b: &Build, folded: &HashSet<String>) -> Vec<Block> {
    let mut blocks = vec![];
    for (i, c) in h.connectors.iter().enumerate().filter(|(_, c)| c.used) {
        let d = &b.items[&c.name];
        let subtitle = match d.definition() {
            Some(def) if def.gender_labels == GenderLabels::STANDARD && !d.splice => {
                format!(
                    "{} · {}",
                    def.short_name,
                    if d.plug { "Plug" } else { "Socket" }
                )
            }
            _ => d.description(c),
        };
        let ports = labels(c)
            .into_iter()
            .enumerate()
            .map(|(pin, id)| Port {
                endpoint: Endpoint::Pin { connector: i, pin },
                id,
                label: c.pins[pin].label.clone().unwrap_or_default(),
                bands: ink(c.pins[pin].color.as_deref()),
            })
            .collect();
        blocks.push(Block {
            name: c.name.clone(),
            subtitle,
            body: Endpoint::Connector(i),
            rect: Rect::NOTHING,
            ports,
            folded: false,
        });
    }
    for (i, c) in h.cables.iter().enumerate().filter(|(_, c)| c.used) {
        let d = &b.items[&c.name];
        let mut ports: Vec<_> = c
            .wires
            .iter()
            .enumerate()
            .map(|(j, w)| Port {
                endpoint: core(i, j),
                id: (j + 1).to_string(),
                label: w
                    .label
                    .as_deref()
                    .or(w.color.as_deref())
                    .unwrap_or("Wire")
                    .into(),
                bands: ink(w.color.as_deref()),
            })
            .collect();
        if let Some(shield) = &c.shield {
            ports.push(Port {
                endpoint: Endpoint::Cable {
                    cable: i,
                    conductor: Conductor::Shield,
                },
                id: "S".into(),
                label: "Shield".into(),
                bands: ink(Some(shield)),
            });
        }
        let kind = match (c.bundle, c.wires.len()) {
            (true, 1) => "wire",
            (true, _) => "wires",
            (false, 1) => "core",
            _ => "cores",
        };
        let length = if d.mm == 0 {
            String::new()
        } else {
            format!(" · {} mm", d.mm)
        };
        blocks.push(Block {
            name: c.name.clone(),
            subtitle: format!("{} {kind}{length}", c.wires.len()),
            body: core(i, 0),
            rect: Rect::NOTHING,
            ports,
            folded: folded.contains(&c.name),
        });
    }
    blocks
}

/// Reserve a manually placed part's *expanded* footprint. An unrelated
/// insertion must not re-center the connected columns or hide a terminal
/// when the user expands a cable again.
fn arrange(h: &Harness, b: &Build, blocks: &mut [Block]) {
    let cols = columns(h);
    let mut heights = vec![0.; cols.len() + 1];
    let mut reserved = Vec::new();
    for block in &mut *blocks {
        let size = block_size(block.ports.len());
        if let Some([x, y]) = b.items[&block.name].position {
            block.rect = Rect::from_min_size(pos2(x as f32, y as f32), size);
            reserved.push(block.rect.expand2(GUTTER));
        } else {
            heights[cols[index(h, block.body)]] += size.y + 42.;
        }
    }
    reserved.sort_by(|a, b| a.top().total_cmp(&b.top()));
    let max = heights.iter().copied().fold(0f32, f32::max);
    for y in &mut heights {
        *y = (max - *y) * 0.5;
    }
    for block in blocks {
        if block.rect == Rect::NOTHING {
            let col = cols[index(h, block.body)];
            let min = pos2(col as f32 * (WIDTH + 104.), heights[col]);
            let mut rect = Rect::from_min_size(min, block_size(block.ports.len()));
            for obstacle in &reserved {
                if obstacle.intersects(rect) {
                    rect = rect.translate(vec2(0., obstacle.bottom() + 22. - rect.top()));
                }
            }
            heights[col] = rect.bottom() + 42.;
            block.rect = rect;
        }
        if block.folded {
            block.rect = Rect::from_min_size(block.rect.min, block_size(1));
        }
    }
}

impl Drawing {
    pub fn conflict(&self, rect: Rect, moving: Option<usize>) -> Option<usize> {
        self.blocks.iter().enumerate().find_map(|(i, b)| {
            let full = Rect::from_min_size(b.rect.min, block_size(b.ports.len()));
            (Some(i) != moving && full.expand2(GUTTER).intersects(rect)).then_some(i)
        })
    }

    pub fn new(h: &Harness, b: &Build, folded: &HashSet<String>) -> Self {
        let mut blocks = blocks(h, b, folded);
        arrange(h, b, &mut blocks);
        order_cores(h, &mut blocks);
        let mut result = Self {
            blocks,
            traces: vec![],
            bounds: Rect::NOTHING,
        };
        result.route(h);
        result
    }
    pub fn route(&mut self, h: &Harness) {
        let mut anchors = HashMap::new();
        self.bounds = Rect::NOTHING;
        for block in &self.blocks {
            self.bounds = self.bounds.union(block.rect);
            for (i, port) in block.ports.iter().enumerate() {
                let center = block.center(i);
                anchors.insert(port.endpoint, (center, port.bands.as_slice()));
            }
            if matches!(block.body, Endpoint::Connector(_)) {
                anchors.insert(
                    block.body,
                    (block.rect.center_top() + vec2(0., HEADER * 0.5), &[]),
                );
            }
        }
        self.traces.clear();
        let mut channels = Channels::default();
        for link in &h.links {
            let [a, z] = link.endpoints;
            let (Some(&(from, ac)), Some(&(to, zc))) = (anchors.get(&a), anchors.get(&z)) else {
                continue;
            };
            let bands = if matches!(a, Endpoint::Cable { .. }) {
                ac
            } else {
                zc
            };
            let path = Path::new(from, to);
            channels.reserve(path);
            self.traces.push(Trace {
                endpoints: [a, z],
                points: vec![],
                bands: bands.to_vec(),
                mating: matches!(
                    link.kind,
                    LinkKind::PinMating(_) | LinkKind::ConnectorMating(_)
                ),
            });
        }
        channels.route(&self.blocks, &mut self.traces, self.bounds);
        for t in &self.traces {
            for &p in &t.points {
                self.bounds.extend_with(p);
            }
        }
        if !self.bounds.is_finite() {
            self.bounds = Rect::from_min_size(Pos2::ZERO, vec2(400., 240.));
        }
    }
}
impl Block {
    pub fn center(&self, i: usize) -> Pos2 {
        let offset = if self.folded {
            (i as f32 + 0.5) / self.ports.len() as f32
        } else {
            i as f32 + 0.5
        };
        self.rect.center_top() + vec2(0., HEADER + ROW * offset)
    }
}

/// Permute the drawn rows of a cable, never pin order or wire identity.
/// Rank the links at each end independently. If two contacts want opposite
/// orders, the original conductor order breaks the tie. This keeps a wide
/// branch or a distant splice from dominating a nearby connector.
fn order_cores(h: &Harness, blocks: &mut [Block]) {
    let mut pins = HashMap::new();
    for b in blocks
        .iter()
        .filter(|b| matches!(b.body, Endpoint::Connector(_)))
    {
        for (i, port) in b.ports.iter().enumerate() {
            pins.insert(port.endpoint, b.center(i).y);
        }
    }
    let mut ranks = HashMap::<Endpoint, [Vec<f32>; 2]>::new();
    for link in &h.links {
        let [a, z] = link.endpoints;
        for (side, (pin, wire)) in [(a, z), (z, a)].into_iter().enumerate() {
            if let Some(y) = pins.get(&pin) {
                ranks.entry(wire).or_default()[side].push(*y);
            }
        }
    }
    for block in blocks
        .iter_mut()
        .filter(|b| matches!(b.body, Endpoint::Cable { .. }))
    {
        let mut score = HashMap::<Endpoint, usize>::new();
        for side in [0, 1] {
            let mut order = block
                .ports
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let y = ranks
                        .get(&p.endpoint)
                        .map(|s| &s[side])
                        .filter(|ys| !ys.is_empty())
                        .map_or_else(
                            || block.center(i).y,
                            |ys| ys.iter().sum::<f32>() / ys.len() as f32,
                        );
                    (p.endpoint, y)
                })
                .collect::<Vec<_>>();
            order.sort_by(|a, b| a.1.total_cmp(&b.1));
            for (i, (port, _)) in order.into_iter().enumerate() {
                *score.entry(port).or_default() += i;
            }
        }
        block.ports.sort_by_cached_key(|p| score[&p.endpoint]);
    }
}

impl Trace {
    /// Ease each elbow inside half of its shorter arm. Retain the orthogonal
    /// skeleton for routing, picking and measurement. The board and exported
    /// sheet share the same visible curve.
    pub fn stroke(&self) -> Vec<Pos2> {
        if self.points.len() < 3 {
            return self.points.clone();
        }
        let mut points = vec![self.points[0]];
        for turn in self.points.windows(3) {
            let (a, b, c) = (turn[0], turn[1], turn[2]);
            let radius = 7f32.min(0.45 * b.distance(a)).min(0.45 * b.distance(c));
            let from = b + (a - b).normalized() * radius;
            let to = b + (c - b).normalized() * radius;
            for n in 0..=4 {
                let t = n as f32 / 4.;
                points.push(from.lerp(b, t).lerp(b.lerp(to, t), t));
            }
        }
        points.push(*self.points.last().unwrap());
        points
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        examples::{EXAMPLES, example},
        wireviz::edits::Editable,
    };
    fn check_routes(d: &Drawing, label: &str) {
        let mut tracks = Vec::new();
        for trace in &d.traces {
            let segments = trace
                .points
                .windows(2)
                .map(|w| Rect::from_two_pos(w[0], w[1]))
                .collect::<Vec<_>>();
            let stroke = trace.stroke();
            assert_eq!(stroke.first(), trace.points.first());
            assert_eq!(stroke.last(), trace.points.last());
            assert!(
                stroke
                    .iter()
                    .all(|pt| pt.is_finite() && d.bounds.contains(*pt))
            );
            for &line in &segments {
                assert!(line.width() == 0. || line.height() == 0.);
                assert!(
                    d.blocks
                        .iter()
                        .all(|block| !block.rect.shrink(1.).intersects(line)),
                    "{label} routes {line:?} through a component"
                );
                for &track in &tracks {
                    let overlap = line.intersect(track);
                    assert!(
                        overlap.is_negative() || overlap.size().length() < 0.01,
                        "{label} overlaps {line:?} and {track:?}"
                    );
                }
            }
            tracks.extend(segments);
        }
    }
    #[test]
    fn example_routes_have_distinct_tracks_and_clear_other_parts() {
        for i in 0..EXAMPLES.len() {
            let source = example(i);
            let editor = Editable::parse(&source).unwrap();
            let b = Build::read(&source, &editor).unwrap();
            let h = editor.harness();
            for folded in [
                HashSet::new(),
                h.cables.iter().map(|c| c.name.clone()).collect(),
            ] {
                let d = Drawing::new(h, &b, &folded);
                assert_eq!(d.traces.len(), h.links.len());
                check_routes(&d, &b.title);
            }
        }
    }

    #[test]
    fn a_placed_part_does_not_move_the_other_columns_or_hide_a_folded_cable() {
        use crate::project::{Change, Item};
        let src = example(0);
        let doc = Editable::parse(&src).unwrap();
        let build = Build::read(&src, &doc).unwrap();
        let first = Drawing::new(doc.harness(), &build, &HashSet::new());
        let src = Change::Place {
            name: "Extra".into(),
            item: Item {
                position: Some([272, 230]),
                pins: 5,
                ..Default::default()
            },
            cores: 0,
            shield: false,
            bundle: false,
        }
        .apply(&doc, &src, &build)
        .unwrap();
        let doc = Editable::parse(&src).unwrap();
        let mut build = Build::read(&src, &doc).unwrap();
        let folded = HashSet::from(["W1".to_owned()]);
        let d = Drawing::new(doc.harness(), &build, &folded);
        for previous in first.blocks {
            let b = d.blocks.iter().find(|b| b.name == previous.name).unwrap();
            assert_eq!(b.rect.min, previous.rect.min);
        }
        let cable = d.blocks.iter().position(|b| b.name == "W1").unwrap();
        let at = Rect::from_min_size(pos2(272., 120.), block_size(5));
        let extra = d.blocks.iter().position(|b| b.name == "Extra").unwrap();
        assert_eq!(d.conflict(at, Some(extra)), Some(cable));
        build.items.get_mut("Extra").unwrap().position = Some([272, 120]);
        let d = Drawing::new(doc.harness(), &build, &HashSet::new());
        assert_eq!(
            d.blocks.iter().find(|b| b.name == "Extra").unwrap().rect,
            at
        );
        for (i, b) in d.blocks.iter().enumerate() {
            assert_eq!(d.conflict(b.rect, Some(i)), None);
        }
    }

    #[test]
    fn aligning_the_shield_leaves_all_conductor_ids_and_source_order_intact() {
        let src = example(0);
        let doc = Editable::parse(&src).unwrap();
        let build = Build::read(&src, &doc).unwrap();
        let h = doc.harness();
        let d = Drawing::new(h, &build, &HashSet::new());
        let cable = &d.blocks.iter().find(|b| b.name == "W1").unwrap();
        let labels = cable.ports.iter().map(|p| p.endpoint).collect::<Vec<_>>();
        assert_eq!(
            labels,
            [
                Endpoint::Cable {
                    cable: 0,
                    conductor: Conductor::Shield
                },
                core(0, 0),
                core(0, 1)
            ]
        );
        for (trace, link) in d.traces.iter().zip(&h.links) {
            assert_eq!(trace.endpoints, link.endpoints);
            assert_eq!(trace.points.len(), 2);
            assert_eq!(trace.points[0].y, trace.points[1].y);
        }
    }

    #[test]
    fn a_shared_sleeve_does_not_graze_the_send_wire() {
        let src = example(1);
        let doc = Editable::parse(&src).unwrap();
        let b = Build::read(&src, &doc).unwrap();
        let d = Drawing::new(doc.harness(), &b, &HashSet::new());
        let [send, sleeve] = [&d.traces[0], &d.traces[1]];
        for a in send.points.windows(2) {
            for z in sleeve.points.windows(2) {
                assert!(
                    !Rect::from_two_pos(a[0], a[1])
                        .expand(9.)
                        .intersects(Rect::from_two_pos(z[0], z[1]))
                );
            }
        }
    }

    #[test]
    fn dragging_a_loom_block_around_splices_routes_around_their_bodies() {
        let src = example(2);
        let doc = Editable::parse(&src).unwrap();
        let b = Build::read(&src, &doc).unwrap();
        let h = doc.harness();
        let mut d = Drawing::new(h, &b, &HashSet::new());
        let trunk = d.blocks.iter().position(|p| p.name == "TRUNK").unwrap();
        for xy in [
            [336., -112.],
            [528., -208.],
            [80., 320.],
            [752., 408.],
            [-90000., -50000.],
        ] {
            let rect = &mut d.blocks[trunk].rect;
            *rect = Rect::from_min_size(xy.into(), rect.size());
            d.route(h);
            check_routes(&d, "dragged trunk");
        }
    }
}
