//! Read-only schematic layout of source-scoped SPICE connectivity.

use super::{
    SpiceNetlistDocument, check_cancelled, join_logical_lines, parameter_token, spice_card_tokens,
};
use eda_view::{
    strokes::{HJustify, TextSpec, VJustify, to_strokes},
    vector::{Item, Layer, LayerKind, Point, Prim, Role, Scene, SceneKind, Side as SceneSide},
};
use graphlay::{
    Edge, Effort, GraphBuilder, LayoutOptions, Limits, NodeId, Placement, PortHint, Side, Size,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::AtomicBool,
};

const MAX_DEVICES: usize = 256;
const MAX_PINS: usize = 1024;
const MAX_PORTS: usize = 24;
const NET_LABEL_FANOUT: usize = 5;

pub struct Sheet {
    pub scene: Scene,
    pub bounds: [f64; 4],
    pub devices: Vec<DeviceLocation>,
    pub omitted: Vec<(usize, String)>,
    pub limited: bool,
    pub external_definitions: usize,
    pub label_fallbacks: usize,
}

pub struct DeviceLocation {
    pub name: String,
    pub card: String,
    pub line: usize,
    pub terminals: Vec<(String, String)>,
    pub bounds: [f64; 4],
    pub definition: Option<usize>,
}

struct Device {
    name: String,
    value: String,
    line: usize,
    card: String,
    kind: Kind,
    definition: Option<usize>,
    pins: Vec<Pin>,
    size: Size,
}

struct Pin {
    name: String,
    net: String,
    side: Side,
    offset: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Resistor,
    Capacitor,
    Inductor,
    Voltage,
    Current,
    Diode,
    Block,
}

type Terminal = (usize, usize);

/// Lays out one source scope. A subcircuit uses its formal pins and does not expand instances.
pub fn generate(
    netlist: &SpiceNetlistDocument,
    scope: Option<usize>,
    cancel: &AtomicBool,
) -> Result<Sheet, String> {
    check_cancelled(cancel, "Schematic layout cancelled")?;
    let ScopeCards {
        devices,
        omitted,
        limited,
    } = read_scope(netlist, scope, cancel)?;
    let mut world = Circuit::new(&devices);
    let mut options = LayoutOptions::layered_default();
    options.effort = Effort::Fast;
    options.spacing.layer_gap = 42.0;
    options.spacing.node_gap = 35.0;
    options.spacing.isolated_max_columns = 4;
    options.routing.bundle_parallel = false;
    options.wrap.viewport_aspect = 1.85;
    options.limits = Limits {
        max_nodes: Some(MAX_DEVICES + MAX_PINS),
        max_edges: Some(MAX_PINS),
        max_dummies: Some(3800),
    };
    let graph = std::mem::take(&mut world.graph).build();
    let result = graphlay::layout(&graph, &options)
        .map_err(|error| format!("Could not lay out the circuit · {error}"))?;
    check_cancelled(cancel, "Schematic layout cancelled")?;
    let mut scene = new_scene();
    let label_fallbacks = world.paint_nets(&mut scene, &result);
    let locations = devices
        .iter()
        .zip(&result.nodes)
        .map(|(device, placement)| {
            device.paint(&mut scene, placement);
            let [x, y] = point(placement.center);
            let [w, h] = [placement.size.width / 2.0, placement.size.height / 2.0];
            DeviceLocation {
                name: device.name.clone(),
                card: device.card.clone(),
                line: device.line,
                terminals: device
                    .pins
                    .iter()
                    .map(|p| (p.name.clone(), p.net.clone()))
                    .collect(),
                bounds: [x - w, y - h, x + w, y + h],
                definition: device.definition,
            }
        })
        .collect();
    scene.recompute_bbox();
    let external_definitions = devices
        .iter()
        .filter(|device| {
            device.name.as_bytes()[0].eq_ignore_ascii_case(&b'X') && device.definition.is_none()
        })
        .count();
    let [x, y] = scene.bbox.min;
    let [u, v] = scene.bbox.max;
    Ok(Sheet {
        scene,
        bounds: [x, y, u, v],
        devices: locations,
        omitted,
        limited,
        external_definitions,
        label_fallbacks,
    })
}

struct ScopeCards {
    devices: Vec<Device>,
    omitted: Vec<(usize, String)>,
    limited: bool,
}

fn read_scope(
    netlist: &SpiceNetlistDocument,
    scope: Option<usize>,
    cancel: &AtomicBool,
) -> Result<ScopeCards, String> {
    let source_prefix = netlist
        .source_excerpt
        .strip_suffix(super::super::SOURCE_TRUNCATION);
    let definition_line = scope
        .map(|index| {
            netlist
                .subcircuits
                .get(index)
                .map(|subcircuit| subcircuit.source_line)
                .ok_or("The selected subcircuit is unavailable")
        })
        .transpose()?;

    let mut in_definition = false;
    let mut in_control = false;
    let mut devices = Vec::new();
    let mut omitted = Vec::new();
    let mut pin_count = 0;
    let mut names = BTreeSet::new();
    let mut layout_full = false;
    let mut cards = join_logical_lines(source_prefix.unwrap_or(&netlist.source_excerpt));
    if source_prefix.is_some() {
        // The last card may end in a clipped token or further continuation lines.
        cards.pop();
    }
    for (index, (line, card)) in cards.into_iter().enumerate() {
        if index.is_multiple_of(128) {
            check_cancelled(cancel, "Schematic source inspection cancelled")?;
        }
        let text = card.trim();
        let command = text
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match command.as_str() {
            ".control" => {
                in_control = true;
                continue;
            }
            ".endc" => {
                in_control = false;
                continue;
            }
            _ if in_control => continue,
            ".subckt" => {
                if in_definition {
                    return Err(
                        "Nested subcircuit scopes are outside generated schematic coverage".into(),
                    );
                }
                in_definition = true;
                continue;
            }
            ".ends" => {
                if definition_line.is_some_and(|start| line > start) {
                    break;
                }
                in_definition = false;
                continue;
            }
            ".end" => break,
            ".if" | ".elseif" | ".else" | ".endif" | ".alter" => {
                return Err(format!(
                    "Line {line} · Conditional and alternate circuits require a saved schematic"
                ));
            }
            _ => {}
        }
        if in_definition != definition_line.is_some()
            || definition_line.is_some_and(|start| line <= start)
        {
            continue;
        }
        if layout_full || text.starts_with(['.', '*', ';', '$']) || text.is_empty() || line == 1 {
            continue;
        }
        let Some(device) = device_from_card(netlist, line, text) else {
            omitted.push((line, text.chars().take(100).collect()));
            continue;
        };
        if !names.insert(device.name.to_ascii_lowercase()) {
            return Err(format!(
                "Line {line} · Duplicate device name {}",
                device.name
            ));
        }
        if devices.len() == MAX_DEVICES || pin_count + device.pins.len() > MAX_PINS {
            layout_full = true;
        } else {
            pin_count += device.pins.len();
            devices.push(device);
        }
    }
    if devices.is_empty() {
        let reason = netlist
            .no_circuit_reason()
            .unwrap_or(if source_prefix.is_some() {
                "No supported circuit elements found in the retained source"
            } else {
                "This scope has no supported circuit elements to draw"
            });
        return Err(reason.into());
    }
    Ok(ScopeCards {
        devices,
        omitted,
        limited: layout_full || source_prefix.is_some(),
    })
}

fn device_from_card(netlist: &SpiceNetlistDocument, line: usize, card: &str) -> Option<Device> {
    let tokens: Vec<_> = spice_card_tokens(card).collect();
    let name = *tokens.first()?;
    if tokens.iter().any(|token| token.starts_with('$')) {
        return None;
    }
    if !word(name) || name.len() < 2 {
        return None;
    }
    let prefix = name.as_bytes()[0].to_ascii_uppercase();
    let kind = match prefix {
        b'R' => Kind::Resistor,
        b'C' => Kind::Capacitor,
        b'L' => Kind::Inductor,
        b'V' => Kind::Voltage,
        b'I' => Kind::Current,
        b'D' => Kind::Diode,
        b'M' | b'J' | b'X' => Kind::Block,
        _ => return None,
    };
    let count = match prefix {
        b'X' => tokens
            .iter()
            .position(|t| parameter_token(t))
            .unwrap_or(tokens.len())
            .checked_sub(2)?,
        b'M' => 4,
        b'J' => 3,
        _ => 2,
    };
    if !(1..=MAX_PORTS).contains(&count) {
        return None;
    }
    let nodes = tokens.get(1..=count)?;
    if !nodes.iter().copied().all(word) {
        return None;
    }
    let value = *tokens.get(count + 1)?;
    if kind == Kind::Block && !word(value) || nodes.iter().any(|node| node.contains('=')) {
        return None;
    }
    let definition = if prefix == b'X' {
        let mut matches = netlist
            .subcircuits
            .iter()
            .enumerate()
            .filter(|(_, sub)| sub.name.eq_ignore_ascii_case(value));
        matches
            .next()
            .filter(|_| matches.next().is_none())
            .map(|(index, _)| index)
    } else {
        None
    };
    let labels: &[&str] = match prefix {
        b'M' => &["D", "G", "S", "B"],
        b'J' => &["D", "G", "S"],
        _ => &[],
    };
    let formal = definition
        .and_then(|index| netlist.subcircuits.get(index))
        .map(|subcircuit| &subcircuit.ports);
    if formal.is_some_and(|ports| ports.len() != count) {
        return None;
    }
    let grounded = kind != Kind::Block && nodes.iter().filter(|&&node| node == "0").count() == 1;
    let mut pins: Vec<_> = nodes
        .iter()
        .enumerate()
        .map(|(index, net)| {
            let label = formal
                .and_then(|ports| ports.get(index).map(String::as_str))
                .or_else(|| labels.get(index).copied());
            let side = if kind == Kind::Block {
                block_side(index, count, net, label)
            } else if grounded {
                if *net == "0" { Side::Bottom } else { Side::Top }
            } else if index == 0 {
                Side::Left
            } else {
                Side::Right
            };
            Pin {
                name: label.map_or_else(|| (index + 1).to_string(), str::to_owned),
                net: net.to_ascii_lowercase(),
                side,
                offset: 0.0,
            }
        })
        .collect();
    let mut max_side = 1;
    let mut max_rail = 1;
    for side in [Side::Left, Side::Right, Side::Top, Side::Bottom] {
        let count = pins.iter().filter(|p| p.side == side).count();
        if matches!(side, Side::Left | Side::Right) {
            max_side = max_side.max(count);
        } else {
            max_rail = max_rail.max(count);
        }
        for (index, pin) in pins.iter_mut().filter(|p| p.side == side).enumerate() {
            pin.offset = (2.0 * (index + 1) as f64 / (count + 1) as f64 - 1.0) * 0.8;
        }
    }
    let value = if matches!(prefix, b'V' | b'I') {
        let source = tokens[count + 1..].join(" ");
        let caption = source
            .split_once('(')
            .map_or(source.as_str(), |(head, _)| head);
        short(caption.trim_end())
    } else {
        short(value)
    };
    let width = ((value.chars().count().max(name.len()) * 7 + 24).max(max_rail * 32 + 20)) as f64;
    let size = if kind == Kind::Block {
        let side_caption = pins
            .iter()
            .filter(|pin| matches!(pin.side, Side::Left | Side::Right))
            .map(|pin| pin.name.chars().count())
            .max()
            .unwrap_or_default();
        let caption_width = (value.chars().count() * 8 + 2 * (22 + side_caption * 6)) as f64;
        Size::new(
            width.max(caption_width).max(94.0),
            (max_side * 20 + 28).max(64) as f64,
        )
    } else if grounded {
        let caption_width = 2.0 * (width - 24.0) + 44.0;
        Size::new(caption_width.max(85.0), 64.0)
    } else {
        Size::new(width.max(76.0), 56.0)
    };
    Some(Device {
        name: name.to_owned(),
        value,
        line,
        card: card.chars().take(160).collect(),
        kind,
        definition,
        pins,
        size,
    })
}

fn word(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.$:!+-[]#%".contains(&byte))
}

fn short(text: &str) -> String {
    let mut chars = text.chars();
    let mut result: String = chars.by_ref().take(24).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}

fn block_side(index: usize, count: usize, net: &str, formal: Option<&str>) -> Side {
    if net == "0" {
        return Side::Bottom;
    }
    match formal.unwrap_or_default().to_ascii_lowercase().as_str() {
        "vdd" | "vcc" | "vp" => Side::Top,
        "vss" | "vss!" | "gnd" | "vee" => Side::Bottom,
        "d" | "out" | "output" | "q" | "z" => Side::Right,
        "in" | "input" | "g" | "b" | "a" => Side::Left,
        _ if index + 1 == count && count > 1 => Side::Right,
        _ => Side::Left,
    }
}

struct Circuit<'a> {
    devices: &'a [Device],
    graph: GraphBuilder,
    nets: BTreeMap<&'a str, Vec<Terminal>>,
    junctions: Vec<(NodeId, &'a str)>,
    edges: Vec<Wire<'a>>,
}

struct Wire<'a> {
    net: &'a str,
    /// An absent terminal denotes the hub of a multi-pin net.
    terminals: [Option<Terminal>; 2],
}

impl<'a> Circuit<'a> {
    fn new(devices: &'a [Device]) -> Self {
        let mut graph = GraphBuilder::new();
        let mut nets: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (i, device) in devices.iter().enumerate() {
            graph.add_box(device.size);
            for (j, pin) in device.pins.iter().enumerate() {
                nets.entry(pin.net.as_str()).or_default().push((i, j));
            }
        }
        let mut circuit = Self {
            devices,
            graph,
            nets,
            junctions: Vec::new(),
            edges: Vec::new(),
        };
        for (&name, terminals) in &circuit.nets {
            if name == "0" || terminals.len() < 2 || terminals.len() >= NET_LABEL_FANOUT {
                continue;
            }
            let mut pins = terminals.clone();
            pins.sort_by_key(|&pin| std::cmp::Reverse(circuit.drive_priority(pin)));
            let first = pins[0];
            if pins.len() == 2 {
                circuit.edges.push(Wire {
                    net: name,
                    terminals: [Some(first), Some(pins[1])],
                });
                let mut edge = Edge::new(NodeId(first.0 as u32), NodeId(pins[1].0 as u32));
                edge.source_port = Some(circuit.pin(first).hint());
                edge.target_port = Some(circuit.pin(pins[1]).hint());
                edge.label_size = Some(Size::new((name.chars().count() * 6 + 8) as f64, 13.0));
                circuit.graph.add_edge(edge);
            } else {
                let hub = circuit.graph.add_box(Size::new(
                    12.0_f64.max(name.chars().count() as f64 * 6.5),
                    18.0,
                ));
                circuit.junctions.push((hub, name));
                for (i, pin) in pins.into_iter().enumerate() {
                    let node = NodeId(pin.0 as u32);
                    let mut edge = if i == 0 {
                        Edge::new(node, hub)
                    } else {
                        Edge::new(hub, node)
                    };
                    let end = usize::from(i != 0);
                    let mut terminals = [None; 2];
                    terminals[end] = Some(pin);
                    if end == 0 {
                        edge.source_port = Some(circuit.pin(pin).hint());
                    } else {
                        edge.target_port = Some(circuit.pin(pin).hint());
                    }
                    circuit.edges.push(Wire {
                        net: name,
                        terminals,
                    });
                    circuit.graph.add_edge(edge);
                }
            }
        }
        circuit
    }

    fn pin(&self, (device, pin): Terminal) -> &Pin {
        &self.devices[device].pins[pin]
    }

    fn drive_priority(&self, terminal: Terminal) -> u8 {
        if matches!(self.devices[terminal.0].kind, Kind::Voltage | Kind::Current) {
            return 4;
        }
        match self.pin(terminal).side {
            Side::Right => 3,
            Side::Bottom => 2,
            Side::Top => 1,
            Side::Left => 0,
        }
    }

    fn paint_nets(&self, scene: &mut Scene, layout: &graphlay::Layout) -> usize {
        let mut bad = BTreeSet::new();
        for (wire, route) in self.edges.iter().zip(&layout.edges) {
            let ends = [route.points.first(), route.points.last()];
            if route.points.len() < 2
                || wire.terminals.iter().zip(ends).any(|(&terminal, end)| {
                    terminal.is_some_and(|terminal| {
                        let [x, y] = self.pin(terminal).position(&layout.nodes[terminal.0]);
                        end.is_none_or(|p| (p.x - x).hypot(p.y - y) > 0.05)
                    })
                })
            {
                bad.insert(wire.net);
            }
        }
        let sections = self
            .edges
            .iter()
            .zip(&layout.edges)
            .flat_map(|(wire, route)| {
                route.points.windows(2).map(|ends| Segment {
                    net: wire.net,
                    a: point(ends[0]),
                    b: point(ends[1]),
                })
            });
        mark_ambiguous_routes(sections, &mut bad);
        for (wire, route) in self.edges.iter().zip(&layout.edges) {
            if bad.contains(wire.net) {
                continue;
            }
            wire_line(scene, route.points.iter().copied().map(point).collect());
            if let Some(anchor) = route.label_anchor {
                text(
                    scene,
                    [anchor.x, anchor.y - 9.0],
                    wire.net,
                    10.0,
                    HJustify::Center,
                );
            }
        }
        self.paint_junctions(scene, layout, &bad);
        for (&net, pins) in &self.nets {
            if bad.contains(net) || net == "0" || pins.len() < 2 || pins.len() >= NET_LABEL_FANOUT {
                for &(device, index) in pins {
                    let pin = self.pin((device, index));
                    terminal_label(scene, net, pin.position(&layout.nodes[device]), pin.side);
                }
            }
        }
        bad.len()
    }

    fn paint_junctions(&self, scene: &mut Scene, layout: &graphlay::Layout, bad: &BTreeSet<&str>) {
        // An explicit junction joins precisely the routes whose edges address that net.
        for &(node, net) in &self.junctions {
            if bad.contains(net) {
                continue;
            }
            let placement = &layout.nodes[node.index()];
            let c = point(placement.center);
            shape(
                scene,
                0,
                Role::Junction,
                Prim::Circle {
                    center: c,
                    radius: 3.2,
                    fill: true,
                    stroke: 0.0,
                },
            );
            // The hub is only a layout box. Connect its perimeter to the junction.
            for (wire, route) in self
                .edges
                .iter()
                .zip(&layout.edges)
                .filter(|(wire, _)| wire.net == net)
            {
                let end = if wire.terminals[0].is_none() {
                    route.points.first()
                } else {
                    route.points.last()
                };
                if let Some(end) = end {
                    wire_line(scene, vec![point(*end), c]);
                }
            }
            text(scene, [c[0], c[1] - 14.0], net, 10.0, HJustify::Center);
        }
    }
}

struct Segment<'a> {
    net: &'a str,
    a: Point,
    b: Point,
}

fn mark_ambiguous_routes<'a>(
    mut sections: impl Iterator<Item = Segment<'a>>,
    bad: &mut BTreeSet<&'a str>,
) {
    const MAX_SECTIONS: usize = 3000;
    let mut checked: Vec<Segment<'_>> = Vec::new();
    for section in sections.by_ref().take(MAX_SECTIONS) {
        if !bad.contains(section.net) {
            for earlier in &checked {
                if section.net != earlier.net && ambiguous_contact(&section, earlier) {
                    bad.insert(section.net);
                    bad.insert(earlier.net);
                }
            }
        }
        checked.push(section);
    }
    if let Some(section) = sections.next() {
        // A large route can still be represented with named nets.
        bad.insert(section.net);
        bad.extend(checked.iter().map(|s| s.net));
        bad.extend(sections.map(|s| s.net));
    }
}

fn ambiguous_contact(a: &Segment<'_>, b: &Segment<'_>) -> bool {
    const CLEARANCE: f64 = 1.6;
    let range = |p: f64, q: f64| (p.min(q), p.max(q));
    let [ax, ay] = [range(a.a[0], a.b[0]), range(a.a[1], a.b[1])];
    let [bx, by] = [range(b.a[0], b.b[0]), range(b.a[1], b.b[1])];
    let x_overlap = ax.1.min(bx.1) - ax.0.max(bx.0);
    let y_overlap = ay.1.min(by.1) - ay.0.max(by.0);
    if x_overlap < -CLEARANCE || y_overlap < -CLEARANCE {
        return false;
    }
    let a_vertical = ax.1 - ax.0 < 0.01;
    let b_vertical = bx.1 - bx.0 < 0.01;
    if a_vertical == b_vertical {
        return true;
    }
    // Distinct nets may cross in their interiors. A touch at a corner or endpoint would look
    // like a connection, so both nets get authoritative labels instead of these routes.
    let (xs, y, x, ys) = if a_vertical {
        (bx, by.0, ax.0, ay)
    } else {
        (ax, ay.0, bx.0, by)
    };
    [x - xs.0, xs.1 - x, y - ys.0, ys.1 - y]
        .into_iter()
        .any(|d| d < CLEARANCE)
}

impl Pin {
    fn hint(&self) -> PortHint {
        PortHint::Offset {
            side: self.side,
            t: self.offset,
        }
    }

    fn position(&self, placement: &Placement) -> Point {
        let [x, y] = point(placement.center);
        let [w, h] = [placement.size.width / 2.0, placement.size.height / 2.0];
        match self.side {
            Side::Left => [x - w, y + h * self.offset],
            Side::Right => [x + w, y + h * self.offset],
            Side::Top => [x + w * self.offset, y - h],
            Side::Bottom => [x + w * self.offset, y + h],
        }
    }
}

impl Device {
    fn paint(&self, scene: &mut Scene, at: &Placement) {
        let c = point(at.center);
        let [width, height] = [at.size.width, at.size.height];
        if self.kind == Kind::Block {
            let left = c[0] - width / 2.0 + 7.0;
            let right = c[0] + width / 2.0 - 7.0;
            let top = c[1] - height / 2.0 + 7.0;
            let bottom = c[1] + height / 2.0 - 7.0;
            symbol_line(
                scene,
                vec![
                    [left, top],
                    [right, top],
                    [right, bottom],
                    [left, bottom],
                    [left, top],
                ],
            );
            for pin in &self.pins {
                let p = pin.position(at);
                let q = step(p, pin.side, -7.0);
                symbol_line(scene, vec![p, q]);
                let label = step(q, pin.side, -7.0);
                let justify = match pin.side {
                    Side::Left => HJustify::Left,
                    Side::Right => HJustify::Right,
                    _ => HJustify::Center,
                };
                text(scene, label, &pin.name, 8.0, justify);
            }
            text(
                scene,
                [c[0], top - 10.0],
                &self.name,
                12.0,
                HJustify::Center,
            );
            text(scene, [c[0], c[1]], &self.value, 10.0, HJustify::Center);
            return;
        }
        let [a, b] = [self.pins[0].position(at), self.pins[1].position(at)];
        primitive_symbol(scene, self.kind, a, b, c);
        let [name_pos, value_pos] = if self.pins[0].side == Side::Left {
            [[c[0], c[1] - 21.0], [c[0], c[1] + 21.0]]
        } else {
            [[c[0] + 17.0, c[1] - 9.0], [c[0] + 17.0, c[1] + 9.0]]
        };
        let justify = if self.pins[0].side == Side::Left {
            HJustify::Center
        } else {
            HJustify::Left
        };
        text(scene, name_pos, &self.name, 12.0, justify);
        text(scene, value_pos, &self.value, 10.0, justify);
    }
}

fn primitive_symbol(scene: &mut Scene, kind: Kind, a: Point, b: Point, center: Point) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let length = dx.hypot(dy);
    if !length.is_finite() || length < 1e-12 {
        return;
    }
    let [u, v] = [dx / length, dy / length];
    let at = |x: f64, y: f64| [center[0] + u * x - v * y, center[1] + v * x + u * y];
    let mut draw = |points: &[[f64; 2]]| {
        symbol_line(scene, points.iter().map(|&[x, y]| at(x, y)).collect());
    };
    let end = length / 2.0;
    let span = match kind {
        Kind::Capacitor => 4.0,
        Kind::Voltage | Kind::Current => 12.0,
        _ => 15.0,
    };
    draw(&[[-end, 0.0], [-span, 0.0]]);
    draw(&[[span, 0.0], [end, 0.0]]);
    match kind {
        Kind::Resistor => draw(&[
            [-15.0, 0.0],
            [-12.0, 5.0],
            [-8.0, -5.0],
            [-4.0, 5.0],
            [0.0, -5.0],
            [4.0, 5.0],
            [8.0, -5.0],
            [12.0, 5.0],
            [15.0, 0.0],
        ]),
        Kind::Capacitor => {
            draw(&[[-4.0, -10.0], [-4.0, 10.0]]);
            draw(&[[4.0, -10.0], [4.0, 10.0]]);
        }
        Kind::Inductor => {
            let points: Vec<_> = (0..=24)
                .map(|i| {
                    let t = i as f64 / 24.0;
                    [
                        t * 30.0 - 15.0,
                        -6.0 * (t * 4.0 * std::f64::consts::PI).sin().abs(),
                    ]
                })
                .collect();
            draw(&points);
        }
        Kind::Diode => {
            draw(&[
                [-15.0, 0.0],
                [-7.0, 0.0],
                [-7.0, -8.0],
                [7.0, 0.0],
                [-7.0, 8.0],
                [-7.0, 0.0],
            ]);
            draw(&[[7.0, -8.0], [7.0, 8.0]]);
            draw(&[[7.0, 0.0], [15.0, 0.0]]);
        }
        Kind::Voltage | Kind::Current => {
            if kind == Kind::Voltage {
                draw(&[[-6.0, -3.0], [-6.0, 3.0]]);
                draw(&[[-9.0, 0.0], [-3.0, 0.0]]);
                draw(&[[5.0, -3.0], [5.0, 3.0]]);
            } else {
                draw(&[[-6.0, 0.0], [6.0, 0.0], [2.0, -4.0]]);
                draw(&[[6.0, 0.0], [2.0, 4.0]]);
            }
            shape(
                scene,
                1,
                Role::SymbolBody,
                Prim::Circle {
                    center,
                    radius: 12.0,
                    fill: false,
                    stroke: 1.7,
                },
            );
        }
        Kind::Block => {}
    }
}

fn point(value: graphlay::Point) -> Point {
    [value.x, value.y]
}

fn step([x, y]: Point, dir: Side, d: f64) -> Point {
    match dir {
        Side::Left => [x - d, y],
        Side::Right => [x + d, y],
        Side::Top => [x, y - d],
        Side::Bottom => [x, y + d],
    }
}

fn terminal_label(scene: &mut Scene, net: &str, p: Point, side: Side) {
    let end = step(p, side, 9.0);
    wire_line(scene, vec![p, end]);
    if net == "0" && side == Side::Bottom {
        let [x, y] = end;
        for (offset, width) in [(0.0, 8.0), (3.0, 5.0), (6.0, 2.0)] {
            wire_line(
                scene,
                vec![[x - width, y + offset], [x + width, y + offset]],
            );
        }
    } else {
        let [x, y] = step(end, side, 4.0);
        let (pos, align) = match side {
            Side::Left => ([x, y - 7.0], HJustify::Right),
            Side::Right => ([x, y - 7.0], HJustify::Left),
            Side::Top => ([x, y - 5.0], HJustify::Center),
            Side::Bottom => ([x, y + 5.0], HJustify::Center),
        };
        text(scene, pos, net, 10.0, align);
    }
}

fn new_scene() -> Scene {
    let mut scene = Scene::new(SceneKind::Schematic, true);
    scene.layers = [
        ("Nets", LayerKind::Connectivity, [156, 213, 116, 255]),
        ("Devices", LayerKind::Symbol, [132, 183, 249, 255]),
        ("Labels", LayerKind::Text, [227, 232, 238, 255]),
    ]
    .into_iter()
    .enumerate()
    .map(|(id, (name, kind, color))| Layer {
        id: id as u16,
        name: name.into(),
        kind,
        color,
        side: SceneSide::None,
        z: id as i32,
        visible: true,
    })
    .collect();
    scene
}

fn shape(scene: &mut Scene, layer: u16, role: Role, prim: Prim) {
    scene.items.push(Item {
        id: scene.items.len() as u32,
        layer,
        role,
        prim,
        net: None,
        group: None,
        props: Vec::new(),
    });
}

fn wire_line(scene: &mut Scene, points: Vec<Point>) {
    shape(scene, 0, Role::Wire, Prim::Polyline { points, width: 1.5 });
}

fn symbol_line(scene: &mut Scene, points: Vec<Point>) {
    shape(
        scene,
        1,
        Role::SymbolBody,
        Prim::Polyline { points, width: 1.7 },
    );
}

fn text(scene: &mut Scene, pos: Point, value: &str, size: f64, justify_h: HJustify) {
    let spec = TextSpec {
        text: value.into(),
        pos,
        size: [size; 2],
        justify_h,
        justify_v: VJustify::Center,
        ..TextSpec::default()
    };
    shape(scene, 2, Role::Label, to_strokes(&spec).into_prim());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn primitive_symbol_skips_degenerate_lead_geometry() {
        let mut scene = new_scene();
        for (a, b) in [
            ([3.0, 2.0], [3.0, 2.0]),
            ([0.0, 0.0], [1e-13, 0.0]),
            ([-f64::MAX, 0.0], [f64::MAX, 0.0]),
        ] {
            primitive_symbol(&mut scene, Kind::Resistor, a, b, [0.0, 0.0]);
        }
        assert!(scene.items.is_empty());
        primitive_symbol(
            &mut scene,
            Kind::Resistor,
            [-40.0, 0.0],
            [40.0, 0.0],
            [0.0, 0.0],
        );
        assert!(!scene.items.is_empty());
    }

    #[test]
    fn rc_schematic_preserves_ground_and_the_shared_output_net() {
        let cancel = AtomicBool::new(false);
        let bytes = include_bytes!("../../../tests/fixtures/eda/trusted_rc.cir");
        let net = SpiceNetlistDocument::parse(Path::new("rc.cir"), bytes, &cancel).unwrap();
        let sheet = generate(&net, None, &cancel).unwrap();
        assert!(sheet.omitted.is_empty());
        let nodes: Vec<_> = sheet
            .devices
            .iter()
            .map(|d| {
                (
                    d.name.as_str(),
                    d.terminals
                        .iter()
                        .map(|(_, net)| net.as_str())
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            nodes,
            [
                ("V1", vec!["in", "0"]),
                ("R1", vec!["in", "out"]),
                ("R2", vec!["out", "0"]),
                ("C1", vec!["out", "0"]),
            ]
        );
        assert!(
            sheet
                .scene
                .items
                .iter()
                .any(|item| item.role == Role::Junction)
        );
        assert!(
            sheet
                .scene
                .items
                .iter()
                .any(|item| item.role == Role::SymbolBody)
        );
        assert!(sheet.bounds.iter().all(|bound| bound.is_finite()));
    }

    #[test]
    fn schematic_uses_local_definitions_and_never_draws_control_commands() {
        let cancel = AtomicBool::new(false);
        let deck = b"Ring\n.lib pdk.lib typical\n.subckt nand a b vd vs z\nXM1 z a vd vd pmos\nR1 z vs 1k\n.ends\nXNAND1 1 1 VDD 0 2 nand\nXNAND2 2 2 VDD 0 1 nand\n.control\npre_osdi testmodel.osdi\nrun\n.endc\n.end\n";
        let net = SpiceNetlistDocument::parse(Path::new("ring.cir"), deck, &cancel).unwrap();
        let top = generate(&net, None, &cancel).unwrap();
        assert!(top.omitted.is_empty());
        assert_eq!(top.devices.len(), 2);
        assert_eq!(top.devices[0].definition, Some(0));
        assert_eq!(top.devices[0].terminals[0], ("a".into(), "1".into()));
        assert_eq!(top.devices[0].terminals[1], ("b".into(), "1".into()));
        assert_eq!(top.external_definitions, 0);
        let child = generate(&net, Some(0), &cancel).unwrap();
        assert_eq!(child.devices.len(), 2);
        assert_eq!(child.devices[0].line, 4);
        assert_eq!(child.devices[0].terminals[0].1, "z");
        assert_eq!(child.external_definitions, 1);
    }

    #[test]
    fn schematic_reports_unknown_cards_and_rejects_conditional_topology() {
        let cancel = AtomicBool::new(false);
        let read =
            |input: &[u8]| SpiceNetlistDocument::parse(Path::new("x.cir"), input, &cancel).unwrap();
        let net = read(b"Circuit\nR1 a 0 1k\nK1 L1 L2 0.9\n.end\n");
        assert_eq!(generate(&net, None, &cancel).unwrap().omitted[0].0, 3);
        let alternate = read(b"Circuit\n.if (1)\nR1 a 0 1k\n.endif\n.end\n");
        assert!(
            generate(&alternate, None, &cancel)
                .err()
                .unwrap()
                .contains("Conditional")
        );
        let conditional_definition =
            read(b"Circuit\n.if (1)\n.subckt cell a b\nR1 a b 1k\n.ends\n.endif\n.end\n");
        assert!(
            generate(&conditional_definition, Some(0), &cancel)
                .err()
                .unwrap()
                .contains("Conditional")
        );
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(generate(&net, None, &cancel).is_err());
    }

    #[test]
    fn schematic_replaces_false_connections_with_named_nets() {
        let horizontal = Segment {
            net: "input",
            a: [0.0, 10.0],
            b: [20.0, 10.0],
        };
        let crossing = Segment {
            net: "feedback",
            a: [10.0, 0.0],
            b: [10.0, 20.0],
        };
        assert!(!ambiguous_contact(&horizontal, &crossing));
        let false_junction = Segment {
            net: "supply",
            a: [5.0, 0.0],
            b: [5.0, 10.0],
        };
        let mut bad = BTreeSet::new();
        mark_ambiguous_routes([horizontal, crossing, false_junction].into_iter(), &mut bad);
        assert_eq!(bad, BTreeSet::from(["input", "supply"]));
    }

    #[test]
    fn large_deck_counts_all_nodes_and_draws_a_labeled_partial_schematic() {
        use std::fmt::Write;
        let cancel = AtomicBool::new(false);
        let mut deck = String::from("Many independent branches\n");
        for node in 1..=MAX_DEVICES + 20 {
            writeln!(deck, "R{node} {node} 0 1k").unwrap();
        }
        let net =
            SpiceNetlistDocument::parse(Path::new("large.sp"), deck.as_bytes(), &cancel).unwrap();
        assert_eq!(net.node_count, MAX_DEVICES + 21);
        assert!(net.expensive_schematic(None));
        let sheet = generate(&net, None, &cancel).unwrap();
        assert!(sheet.limited);
        assert_eq!(sheet.devices.len(), MAX_DEVICES);
        let (thumbnail, limited) = net.render_schematic_thumbnail([240, 144], &cancel).unwrap();
        assert!(limited);
        assert!(
            thumbnail
                .premultiplied_rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[2] > 90)
        );
    }

    #[test]
    fn parameter_only_model_corner_explains_an_empty_topology() {
        let cancel = AtomicBool::new(false);
        let deck = b"* PDK process corner\n.param\n+ threshold = 0.6\n+ scale = 1.0\n";
        let net = SpiceNetlistDocument::parse(Path::new("corner.spice"), deck, &cancel).unwrap();
        assert_eq!(net.node_count, 0);
        assert_eq!(net.subcircuits.len(), 0);
        assert!(net.strip_summary().specs.contains("definitions only"));
        assert_eq!(
            generate(&net, None, &cancel).err().unwrap(),
            "Parameter or model definitions only · no circuit to draw"
        );
    }

    #[test]
    fn a_clipped_source_still_draws_complete_cards() {
        let cancel = AtomicBool::new(false);
        let deck = b"Circuit\nR1 input 0 1k\nR2 input output 1k\n";
        let mut net = SpiceNetlistDocument::parse(Path::new("clipped.cir"), deck, &cancel).unwrap();
        net.source_excerpt = format!(
            "Circuit\nR1 input 0 1k\nR2 input{}",
            super::super::super::SOURCE_TRUNCATION
        );
        let sheet = generate(&net, None, &cancel).unwrap();
        assert!(sheet.limited);
        assert_eq!(sheet.devices.len(), 1);
        assert_eq!(sheet.devices[0].name, "R1");
    }
}
