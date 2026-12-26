//! Shared geometry for the editor and fabrication drawing, in view units.
use crate::{
    project::{Build, labels},
    report::core,
    wireviz::{Conductor, Endpoint, Harness, LinkKind, colors},
};
use emath::{Pos2, Rect, pos2, vec2};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

pub const WIDTH: f32 = 162.;
pub const HEADER: f32 = 44.;
pub const ROW: f32 = 26.;
pub struct Port {
    pub endpoint: Endpoint,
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
        let subtitle = d.description(c);
        let ports = labels(c)
            .into_iter()
            .enumerate()
            .map(|(pin, id)| Port {
                endpoint: Endpoint::Pin { connector: i, pin },
                label: format!(
                    "{id}   {}",
                    c.pins[pin].label.as_deref().unwrap_or_default()
                ),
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
                label: format!(
                    "{}   {}",
                    j + 1,
                    w.label.as_deref().or(w.color.as_deref()).unwrap_or("Wire")
                ),
                bands: ink(w.color.as_deref()),
            })
            .collect();
        if let Some(shield) = &c.shield {
            ports.push(Port {
                endpoint: Endpoint::Cable {
                    cable: i,
                    conductor: Conductor::Shield,
                },
                label: "S   Shield".into(),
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

impl Drawing {
    pub fn new(h: &Harness, b: &Build, folded: &HashSet<String>) -> Self {
        let mut blocks = blocks(h, b, folded);
        let cols = columns(h);
        let mut heights = vec![0.; cols.len() + 1];
        for block in &mut blocks {
            let col = cols[index(h, block.body)];
            let rows = if block.folded { 1 } else { block.ports.len() };
            let size = vec2(WIDTH, HEADER + rows as f32 * ROW + 6.);
            block.rect = Rect::from_min_size(pos2(col as f32 * 288., heights[col]), size);
            heights[col] += size.y + 32.;
        }
        let max = heights.iter().copied().fold(0f32, f32::max);
        for block in &mut blocks {
            let col = cols[index(h, block.body)];
            if let Some([x, y]) = b.items[&block.name].position {
                block.rect = Rect::from_min_size(pos2(x as f32, y as f32), block.rect.size());
            } else {
                block.rect = block.rect.translate(vec2(0., (max - heights[col]) * 0.5));
            }
        }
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
            channels.reserve(&path);
            channels.paths.push(path);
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
        let top = self.bounds.top();
        for (path, trace) in std::mem::take(&mut channels.paths)
            .into_iter()
            .zip(&mut self.traces)
        {
            trace.points = channels.draw(path, top);
        }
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

// Normalize every connection to left-to-right before reserving tracks.
// Shared terminals fan out and incoming legs avoid occupied outgoing rows.
struct Path {
    left: Pos2,
    right: Pos2,
    same: bool,
    reverse: bool,
}
impl Path {
    fn new(a: Pos2, z: Pos2) -> Self {
        let reverse = a.x > z.x;
        let (mut left, mut right) = if reverse { (z, a) } else { (a, z) };
        let same = right.x - left.x < WIDTH + 20.;
        left.x += WIDTH / 2.;
        right.x += if same { WIDTH / 2. } else { -WIDTH / 2. };
        Self {
            left,
            right,
            same,
            reverse,
        }
    }
    fn long(&self) -> bool {
        !self.same && self.right.x - self.left.x > WIDTH + 80.
    }
    fn gap(&self) -> (i32, i32) {
        (self.left.x.round() as i32, self.right.x.round() as i32)
    }
}
#[derive(Default)]
struct Slots {
    count: usize,
    next: usize,
}
impl Slots {
    fn take(&mut self, step: f32, extent: f32) -> f32 {
        let n = self.count.saturating_sub(1) as f32;
        let offset = (self.next as f32 - n / 2.) * step.min(extent / n.max(1.));
        self.next += 1;
        offset
    }
}
fn point(p: Pos2) -> (i32, i32) {
    (p.x.round() as i32, p.y.round() as i32)
}
#[derive(Default)]
struct Channels {
    paths: Vec<Path>,
    gaps: HashMap<(i32, i32), Slots>,
    starts: HashMap<(i32, i32), Slots>,
    ends: HashMap<(i32, i32), Slots>,
    vertical: HashMap<i32, Slots>,
    bypass: usize,
}
impl Channels {
    fn reserve(&mut self, path: &Path) {
        self.starts.entry(point(path.left)).or_default().count += 1;
        self.ends.entry(point(path.right)).or_default().count += 1;
        let (a, z) = path.gap();
        if path.long() {
            for x in [a, z] {
                self.vertical.entry(x).or_default().count += 1;
            }
        } else {
            self.gaps.entry((a, z)).or_default().count += 1;
        }
    }
    fn draw(&mut self, path: Path, top: f32) -> Vec<Pos2> {
        let (a, z) = path.gap();
        let (mut l, mut r) = (path.left, path.right);
        l.y += self.starts.get_mut(&point(l)).unwrap().take(10., 18.);
        r.y += self.ends.get_mut(&point(r)).unwrap().take(10., 18.);
        let mut points = if path.long() {
            let x = l.x + 20. + self.vertical.get_mut(&a).unwrap().take(10., 20.);
            let w = r.x - 20. - self.vertical.get_mut(&z).unwrap().take(10., 20.);
            let y = top - 18. - self.bypass as f32 * 11.;
            self.bypass += 1;
            vec![l, pos2(x, l.y), pos2(x, y), pos2(w, y), pos2(w, r.y), r]
        } else {
            let gap = self.gaps.get_mut(&(a, z)).unwrap();
            let space = (r.x - l.x - 68.).max(4.);
            let x = if path.same {
                r.x + 19. + gap.next as f32 * 10.
            } else {
                (l.x + r.x) * 0.5 + gap.take(18., space)
            };
            if path.same {
                gap.next += 1;
            }
            if !path.same && (l.y - r.y).abs() > 1. && self.starts.contains_key(&(a, point(r).1)) {
                let y = r.y + 9.;
                vec![
                    l,
                    pos2(x, l.y),
                    pos2(x, y),
                    pos2(r.x - 8., y),
                    pos2(r.x - 8., r.y),
                    r,
                ]
            } else {
                vec![l, pos2(x, l.y), pos2(x, r.y), r]
            }
        };
        if path.reverse {
            points.reverse();
        }
        points.dedup();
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
    #[test]
    fn example_routes_have_distinct_tracks_and_clear_other_parts() {
        for i in 0..EXAMPLES.len() {
            let source = example(i);
            let editor = Editable::parse(&source).unwrap();
            let b = Build::read(&source, &editor).unwrap();
            let h = editor.harness();
            let d = Drawing::new(h, &b, &HashSet::new());
            assert_eq!(d.traces.len(), h.links.len());
            let mut tracks = Vec::new();
            for trace in &d.traces {
                let segments = trace
                    .points
                    .windows(2)
                    .map(|w| Rect::from_two_pos(w[0], w[1]))
                    .collect::<Vec<_>>();
                for &line in &segments {
                    assert!(line.width() == 0. || line.height() == 0.);
                    assert!(
                        d.blocks
                            .iter()
                            .all(|block| !block.rect.shrink(1.).intersects(line)),
                        "{} routes {line:?} through a component",
                        b.title
                    );
                    for &track in &tracks {
                        let overlap = line.intersect(track);
                        assert!(
                            overlap.is_negative() || overlap.size().length() < 0.01,
                            "{} overlaps {line:?} and {track:?}",
                            b.title
                        );
                    }
                }
                tracks.extend(segments);
            }
        }
    }
}
