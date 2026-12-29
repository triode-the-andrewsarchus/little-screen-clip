//! Interactive layout. Long flows reserve an empty channel at every
//! intermediate column. The worker orders those channels once per revision.
//! A live amount drag only has to repack the bands in those same slots.
use super::*;
use std::collections::VecDeque;

const BAR: f32 = 16.;
const PAD: f32 = 121.;
const ROW_GAP: f32 = 42.;
const STEPS: usize = 24;

#[derive(Default)]
struct Slot {
    // (flow index, neighboring slot), sorted by the neighboring slot’s rank.
    incoming: Vec<(usize, usize)>,
    outgoing: Vec<(usize, usize)>,
}

pub(super) struct Plan {
    columns: Vec<Vec<usize>>,
    slots: Vec<Slot>,
    size: Vec2,
}

pub(super) struct Plot {
    pub bars: Vec<Rect>,
    pub bands: Vec<Band>,
    pub unit: f64,
    pub bounds: Rect,
}

pub(super) struct Band {
    pub points: Vec<Pos2>,
    pub thickness: f32,
    pub value: f64,
}

fn depths(data: &Diagram) -> Result<Vec<usize>, String> {
    let mut needed: Vec<_> = data.nodes.iter().map(|n| n.incoming.len()).collect();
    let mut layer = vec![0; needed.len()];
    let mut queue: VecDeque<_> = (0..needed.len()).filter(|&i| needed[i] == 0).collect();
    while let Some(i) = queue.pop_front() {
        for &row in &data.nodes[i].outgoing {
            let j = data.flows[row].ends[1];
            layer[j] = layer[j].max(layer[i] + 1);
            needed[j] -= 1;
            if needed[j] == 0 {
                queue.push_back(j);
            }
        }
    }
    if needed.iter().any(|&count| count > 0) {
        return Err("Sankey flows form a cycle. Change an endpoint in Source.".into());
    }
    let last = layer.iter().copied().max().unwrap_or_default();
    for (i, node) in data.nodes.iter().enumerate() {
        if node.outgoing.is_empty() {
            layer[i] = last;
        }
    }
    Ok(layer)
}

impl Plan {
    pub fn new(data: &Diagram) -> Result<Self, String> {
        let layers = depths(data)?;
        let n = layers.iter().copied().max().unwrap_or(0) + 1;
        let mut columns = vec![vec![]; n];
        let mut slots = vec![];
        for (i, &column) in layers.iter().enumerate() {
            slots.push(Slot::default());
            columns[column].push(i);
        }
        for (row, flow) in data.flows.iter().enumerate() {
            let [mut from, to] = flow.ends;
            for column in &mut columns[layers[from] + 1..layers[to]] {
                if slots.len() >= 768 {
                    return Err("Use Source for this many long flows.".into());
                }
                let next = slots.len();
                slots[from].outgoing.push((row, next));
                slots.push(Slot {
                    incoming: vec![(row, from)],
                    outgoing: vec![],
                });
                column.push(next);
                from = next;
            }
            slots[from].outgoing.push((row, to));
            slots[to].incoming.push((row, from));
        }
        let count = columns.iter().map(Vec::len).max().unwrap_or(1);
        let width = (2. * PAD + (n - 1) as f32 * 190.).max(690.);
        let height = (count as f32 * 78.).max(430.);
        let mut plan = Self {
            columns,
            slots,
            size: vec2(width, height),
        };
        plan.arrange(data);
        Ok(plan)
    }

    fn arrange(&mut self, data: &Diagram) {
        let mut ranks = vec![0.; self.slots.len()];
        for column in &self.columns {
            for (pos, &i) in column.iter().enumerate() {
                ranks[i] = pos as f64;
            }
        }
        // Alternating barycentric sweeps keep parallel edges in declaration
        // order and reduce crossings without changing the source file.
        for pass in 0..6 {
            let forward = pass % 2 == 0;
            let n = self.columns.len();
            for step in 1..n {
                let index = if forward { step } else { n - 1 - step };
                let column = &mut self.columns[index];
                for &i in column.iter() {
                    let slot = &self.slots[i];
                    let neighbors = if forward {
                        &slot.incoming
                    } else {
                        &slot.outgoing
                    };
                    let (sum, weight) =
                        neighbors.iter().fold((0., 0.), |(sum, total), &(row, j)| {
                            let v = data.flows[row].value;
                            (sum + ranks[j] * v, total + v)
                        });
                    if weight > 0. {
                        ranks[i] = sum / weight;
                    }
                }
                column.sort_by(|&a, &b| ranks[a].total_cmp(&ranks[b]));
                for (pos, &i) in column.iter().enumerate() {
                    ranks[i] = pos as f64;
                }
            }
        }
        for slot in &mut self.slots {
            for side in [&mut slot.incoming, &mut slot.outgoing] {
                side.sort_by(|&(_, a), &(_, b)| ranks[a].total_cmp(&ranks[b]));
            }
        }
    }

    pub fn plot(&self, data: &Diagram, edit: Option<(usize, f64)>) -> Plot {
        let mut amounts: Vec<_> = data.flows.iter().map(|flow| flow.value).collect();
        if let Some((row, value)) = edit {
            amounts[row] = value;
        }
        let sizes: Vec<_> = self
            .slots
            .iter()
            .map(|slot| {
                let sum = |side: &[(usize, usize)]| {
                    side.iter().map(|&(row, _)| amounts[row]).sum::<f64>()
                };
                sum(&slot.incoming).max(sum(&slot.outgoing))
            })
            .collect();
        let total = |column: &[usize]| column.iter().map(|&i| sizes[i]).sum::<f64>();
        let unit = self
            .columns
            .iter()
            .filter(|col| total(col) > 0.)
            .map(|col| {
                let available = self.size.y - ROW_GAP * (col.len() - 1) as f32;
                f64::from(available) / total(col)
            })
            .reduce(f64::min)
            .unwrap_or(1.);
        let mut plot = Plot {
            unit,
            bounds: Rect::from_min_size(Pos2::ZERO, self.size),
            bars: vec![Rect::NOTHING; data.nodes.len()],
            bands: amounts
                .into_iter()
                .map(|value| Band {
                    points: vec![],
                    thickness: (value * unit) as f32,
                    value,
                })
                .collect(),
        };
        let pitch = (self.size.x - 2. * PAD) / (self.columns.len() - 1) as f32;
        for (col, items) in self.columns.iter().enumerate() {
            let x = PAD + pitch * col as f32;
            let slack =
                self.size.y - (unit * total(items)) as f32 - ROW_GAP * (items.len() - 1) as f32;
            let extra = slack / (items.len() + 1) as f32;
            let mut y = extra;
            for &i in items {
                let height = (sizes[i] * unit) as f32;
                let bar = Rect::from_center_size(pos2(x, y + height * 0.5), vec2(BAR, height));
                if let Some(r) = plot.bars.get_mut(i) {
                    *r = bar;
                }
                plot.attach(&self.slots[i].incoming, bar.left_center(), true);
                plot.attach(&self.slots[i].outgoing, bar.right_center(), false);
                y += height + ROW_GAP + extra;
            }
        }
        plot
    }
}

impl Plot {
    fn attach(&mut self, side: &[(usize, usize)], at: Pos2, incoming: bool) {
        let height = side
            .iter()
            .map(|&(row, _)| self.bands[row].thickness)
            .sum::<f32>();
        let mut y = at.y - height * 0.5;
        for &(row, _) in side {
            let band = &mut self.bands[row];
            let point = pos2(at.x, y + band.thickness * 0.5);
            if incoming {
                band.curve_to(point);
            } else {
                band.points.push(point);
            }
            y += band.thickness;
        }
    }

    pub fn title(&self, i: usize) -> Rect {
        let bar = self.bars[i];
        let mut center = bar.center();
        let side = if center.x <= PAD + 1. {
            -1.
        } else if center.x >= self.bounds.right() - PAD - 1. {
            1.
        } else {
            0.
        };
        center.x += side * 65.;
        Rect::from_center_size(center, vec2(104., 38.))
    }

    pub fn item(&self, pick: Pick) -> Rect {
        match pick {
            Pick::Port(p) => self.title(p.node),
            Pick::Link(i) => Rect::from_center_size(self.bands[i].middle(), vec2(80., 44.)),
        }
    }
}

impl Band {
    // Monotone horizontal samples bound the fill, both borders and the hit
    // test. Keep thickness in vertical units even where a band bends.
    fn curve_to(&mut self, end: Pos2) {
        let start = *self
            .points
            .last()
            .expect("flow already started in the previous column");
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            self.points.push(pos2(
                egui::lerp(start.x..=end.x, t),
                egui::lerp(start.y..=end.y, t * t * (3. - 2. * t)),
            ));
        }
    }
    pub fn middle(&self) -> Pos2 {
        self.points[self.points.len() / 2]
    }
    pub fn handle(&self, side: usize) -> Pos2 {
        let i = if side == 0 { 7 } else { self.points.len() - 8 };
        self.points[i]
    }
    pub fn distance(&self, point: Pos2) -> Option<f32> {
        let next = self.points.partition_point(|p| p.x < point.x);
        let a = self.points.get(next.checked_sub(1)?)?;
        let b = self.points.get(next)?;
        let t = (point.x - a.x) / (b.x - a.x);
        Some((point.y - egui::lerp(a.y..=b.y, t)).abs())
    }
}
