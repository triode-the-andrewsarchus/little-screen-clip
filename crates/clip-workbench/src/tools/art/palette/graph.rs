//! Positions affect the canvas only. Each ramp shares its endpoints with adjacent ramps.
use egui::Color32;
use little_clip_ops::creative_fx::{oklab_to_srgb, srgb_to_oklab};
use serde::{Deserialize, Serialize};

pub type Rgb = [u8; 3];
pub const MAX_NODES: usize = 64;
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
fn lab([r, g, b]: Rgb) -> (f32, f32, f32) {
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
            || graph.ramps.len() > 128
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
        if self.ramps.len() >= 128 {
            return None;
        }
        self.ramps.push(Ramp {
            a,
            b,
            steps,
            perceptual: true,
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
    pub fn ramp_colors(&self, r: Ramp) -> Vec<Rgb> {
        let a = self.nodes[r.a].rgb;
        let b = self.nodes[r.b].rgb;
        let mut colors = vec![a];
        colors.extend(
            (1..=r.steps).map(|i| mix(a, b, i as f32 / (r.steps + 1) as f32, r.perceptual)),
        );
        colors.push(b);
        colors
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
    fn midpoint_depends_on_blend_space() {
        assert_eq!(mix([0; 3], [255; 3], 0.5, false), [128; 3]);
        assert_eq!(mix([0; 3], [255; 3], 0.5, true), [99; 3]);
    }
}
