//! Positions affect the canvas only. Each ramp shares its endpoints with adjacent ramps.
use egui::Color32;
use little_clip_ops::creative_fx::{oklab_to_srgb, srgb_to_oklab};
use serde::{Deserialize, Serialize};

pub type Rgb = [u8; 3];
pub const MAX_NODES: usize = 64;
const MAX_RAMPS: usize = 128;
pub const MAX_STEPS: u8 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub pos: [f32; 2],
    pub rgb: Rgb,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ramp {
    pub a: usize,
    pub b: usize,
    pub steps: u8,
    pub perceptual: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<BlendRange>,
}

// Re-blending from a rounded 8-bit midpoint can alter the other shades.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct BlendRange {
    a: Rgb,
    b: Rgb,
    intervals: u8,
    start: u8,
    end: u8,
    perceptual: bool,
}

impl BlendRange {
    fn sample(self, i: u8) -> Rgb {
        if i == 0 {
            return self.a;
        }
        if i == self.intervals {
            return self.b;
        }
        mix(
            self.a,
            self.b,
            i as f32 / self.intervals as f32,
            self.perceptual,
        )
    }

    fn matches(self, r: Ramp, a: Rgb, b: Rgb) -> bool {
        self.intervals <= MAX_STEPS + 1
            && self.end <= self.intervals
            && self.end.checked_sub(self.start) == Some(r.steps + 1)
            && self.perceptual == r.perceptual
            && self.sample(self.start) == a
            && self.sample(self.end) == b
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub ramps: Vec<Ramp>,
}

pub fn color([r, g, b]: Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}
pub fn rgb(c: Color32) -> Rgb {
    [c.r(), c.g(), c.b()]
}
pub(super) fn lab([r, g, b]: Rgb) -> (f32, f32, f32) {
    srgb_to_oklab(r as f32 / 255., g as f32 / 255., b as f32 / 255.)
}
pub fn mix(a: Rgb, b: Rgb, t: f32, perceptual: bool) -> Rgb {
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    if !perceptual {
        return std::array::from_fn(|i| lerp(a[i] as f32, b[i] as f32).round() as u8);
    }
    let (l, x, y) = lab(a);
    let (m, u, v) = lab(b);
    let (r, g, b) = oklab_to_srgb(lerp(l, m), lerp(x, u), lerp(y, v));
    [r, g, b].map(|v| (255. * v).round() as u8)
}

impl Default for Graph {
    fn default() -> Self {
        let nodes = [
            ([0.10, 0.5], [23, 24, 58]),
            ([0.36, 0.19], [111, 69, 148]),
            ([0.65, 0.19], [242, 105, 103]),
            ([0.9, 0.5], [255, 227, 156]),
            ([0.36, 0.81], [23, 99, 135]),
            ([0.65, 0.81], [91, 207, 186]),
        ]
        .into_iter()
        .map(|(pos, rgb)| Node { pos, rgb })
        .collect();
        let ramps = [(0, 1), (1, 2), (2, 3), (0, 4), (4, 5), (5, 3)]
            .into_iter()
            .map(|(a, b)| Ramp {
                a,
                b,
                steps: 3,
                perceptual: true,
                source: None,
            })
            .collect();
        Self { nodes, ramps }
    }
}

impl Graph {
    pub fn load(bytes: &[u8]) -> Result<Self, String> {
        let graph: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if graph.nodes.is_empty()
            || graph.nodes.len() > MAX_NODES
            || graph.ramps.len() > MAX_RAMPS
            || graph
                .nodes
                .iter()
                .flat_map(|n| n.pos)
                .any(|x| !(0.0..=1.).contains(&x))
        {
            return Err("Invalid node positions or graph size".into());
        }
        let mut edges = std::collections::HashSet::new();
        for r in &graph.ramps {
            if r.a == r.b
                || r.a.max(r.b) >= graph.nodes.len()
                || r.steps > MAX_STEPS
                || !edges.insert((r.a.min(r.b), r.a.max(r.b)))
            {
                return Err("Invalid or duplicate ramp".into());
            }
        }
        Ok(graph)
    }
    pub fn from_colors(mut colors: Vec<Rgb>) -> Self {
        colors.sort_by(|a, b| lab(*a).0.total_cmp(&lab(*b).0));
        let count = colors.len();
        let nodes = colors
            .into_iter()
            .enumerate()
            .map(|(i, rgb)| {
                let pos = [
                    (i % 4) as f32 * 0.25 + 0.125,
                    (i / 4) as f32 * 0.48 + if count > 4 { 0.26 } else { 0.50 },
                ];
                Node { rgb, pos }
            })
            .collect();
        let mut graph = Self {
            nodes,
            ramps: vec![],
        };
        for i in 1..count {
            if i % 4 != 0 {
                graph.connect(i - 1, i, 0);
            }
        }
        graph
    }
    pub fn connect(&mut self, a: usize, b: usize, steps: u8) -> Option<usize> {
        if a == b {
            return None;
        }
        if let Some(i) = self
            .ramps
            .iter()
            .position(|r| (r.a, r.b) == (a, b) || (r.a, r.b) == (b, a))
        {
            return Some(i);
        }
        if self.ramps.len() >= MAX_RAMPS {
            return None;
        }
        self.ramps.push(Ramp {
            a,
            b,
            steps,
            perceptual: true,
            source: None,
        });
        Some(self.ramps.len() - 1)
    }
    pub fn remove(&mut self, index: usize) {
        if self.nodes.len() == 1 {
            return;
        }
        self.nodes.remove(index);
        self.ramps.retain(|r| r.a != index && r.b != index);
        for ramp in &mut self.ramps {
            ramp.a -= usize::from(ramp.a > index);
            ramp.b -= usize::from(ramp.b > index);
        }
    }
    fn blend_range(&self, r: Ramp) -> BlendRange {
        let a = self.nodes[r.a].rgb;
        let b = self.nodes[r.b].rgb;
        // Changes to the endpoints, step count or blend mode start a local blend.
        r.source
            .filter(|s| s.matches(r, a, b))
            .unwrap_or(BlendRange {
                a,
                b,
                intervals: r.steps + 1,
                start: 0,
                end: r.steps + 1,
                perceptual: r.perceptual,
            })
    }
    pub fn ramp_colors(&self, r: Ramp) -> Vec<Rgb> {
        let range = self.blend_range(r);
        (range.start..=range.end).map(|i| range.sample(i)).collect()
    }
    pub fn split_ramp(&mut self, index: usize, fraction: f32) -> Option<usize> {
        let r = *self.ramps.get(index)?;
        if r.steps == 0 || self.nodes.len() >= MAX_NODES || self.ramps.len() >= MAX_RAMPS {
            return None;
        }
        // The canvas and inspector both paint equal-width cells including the ends.
        let cells = f32::from(r.steps + 2);
        let shade = ((fraction * cells) as u8).clamp(1, r.steps);
        let t = (f32::from(shade) + 0.5) / cells;
        let a = self.nodes[r.a].pos;
        let b = self.nodes[r.b].pos;
        let pos = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        let range = self.blend_range(r);
        let mid = range.start + shade;
        let id = self.nodes.len();
        self.nodes.push(Node {
            pos,
            rgb: range.sample(mid),
        });
        self.ramps[index] = Ramp {
            b: id,
            steps: shade - 1,
            source: Some(BlendRange { end: mid, ..range }),
            ..r
        };
        self.ramps.insert(
            index + 1,
            Ramp {
                a: id,
                steps: r.steps - shade,
                source: Some(BlendRange {
                    start: mid,
                    ..range
                }),
                ..r
            },
        );
        Some(id)
    }
    pub fn colors(&self) -> Vec<Rgb> {
        let mut seen = std::collections::HashSet::new();
        self.ramps
            .iter()
            .flat_map(|&r| self.ramp_colors(r))
            .chain(self.nodes.iter().map(|n| n.rgb))
            .filter(|&c| seen.insert(c))
            .collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steps_exclude_shared_endpoints_and_removal_repairs_links() {
        let mut g = Graph::default();
        assert_eq!(g.colors().len(), 24);
        assert_eq!(g.connect(1, 0, 2), Some(0));
        assert_eq!(g.ramps.len(), 6);
        g.remove(1);
        let json = serde_json::to_vec(&g).unwrap();
        assert_eq!(Graph::load(&json).unwrap(), g);
        g.ramps[0].a = 99;
        assert!(Graph::load(&serde_json::to_vec(&g).unwrap()).is_err());
    }
    #[test]
    fn splitting_preserves_order_and_exact_shades_across_edits_and_reload() {
        for perceptual in [false, true] {
            let mut g = Graph::default();
            g.ramps[1].steps = 11;
            g.ramps[1].perceptual = perceptual;
            let before = g.colors();
            let middle = g.ramp_colors(g.ramps[1])[6];
            let id = g.split_ramp(1, 0.5).unwrap();
            assert_eq!(g.nodes[id].rgb, middle);
            assert_eq!((g.ramps[1].steps, g.ramps[2].steps), (5, 5));
            assert_eq!((g.ramps[1].b, g.ramps[2].a), (id, id));
            assert_eq!(g.colors(), before);
            g.split_ramp(2, 1.5 / 7.).unwrap();
            assert_eq!((g.ramps[2].steps, g.ramps[3].steps), (0, 4));
            assert_eq!(g.split_ramp(2, 0.5), None);
            let mut g = Graph::load(&serde_json::to_vec(&g).unwrap()).unwrap();
            assert_eq!(g.colors(), before);
            g.nodes[id].rgb = [0; 3];
            assert_eq!(
                g.ramp_colors(g.ramps[1])[3],
                mix(g.nodes[1].rgb, [0; 3], 0.5, perceptual)
            );
        }
    }
    #[test]
    fn midpoint_depends_on_blend_space() {
        assert_eq!(mix([0; 3], [255; 3], 0.5, false), [128; 3]);
        assert_eq!(mix([0; 3], [255; 3], 0.5, true), [99; 3]);
    }
}
