//! BlockDiag groups and ActDiag lanes are source scopes, separate from the
//! graph's linkable elements. Keep the actual membership statement so a
//! move can preserve attributes, references and independent declarations.
use super::*;
use blocks::{Document, Entry, content, value};
use egui::Color32;
use std::collections::HashMap;
mod edit;
mod inspector;
mod layout;
mod links;
mod native;
mod tools;
pub(super) use links::clean;
pub(super) use native::{literal, target};
mod panel;
#[cfg(test)]
mod tests;

#[derive(Default)]
struct Owner {
    area: Option<usize>,
    origin: Origin,
}

#[derive(Default, Clone)]
enum Origin {
    #[default]
    Inferred,
    Declaration(usize),
    Attribute(Range<usize>),
    Shared,
}

struct Area {
    key: String,
    token: Option<Range<usize>>,
    title: String,
    section: Option<usize>,
    parent: Option<usize>,
    color: Option<Range<usize>>,
}

pub(super) struct Regions {
    doc: Document,
    layout: layout::Layout,
    areas: Vec<Area>,
    owners: Vec<Owner>,
    pub active: Option<usize>,
    lanes: bool,
    native: artwork::Names,
}

pub(super) fn valid(text: &str) -> bool {
    d2::valid(text) && !text.contains(['"', '\\'])
}

impl Regions {
    pub(super) fn has_areas(&self) -> bool {
        !self.areas.is_empty()
    }

    pub(super) fn target_name(&self, node: usize) -> Option<&str> {
        let area = node.checked_sub(self.owners.len())?;
        self.areas.get(area).map(|a| a.title.as_str())
    }

    fn read(s: &str, f: Format) -> Result<Self, String> {
        let doc = Document::read(s)?;
        let lanes = f == Format::Actdiag;
        let mut areas = vec![];
        let tag = if lanes { "lane" } else { "group" };
        for (i, sec) in doc.sections.iter().enumerate().skip(1) {
            if sec.heading.term(s, 0) != Some(tag) || lanes && sec.parent != 0 {
                return Err(format!("Use Source for this nested {tag}."));
            }
            let key = sec
                .heading
                .terms
                .get(1)
                .map(|r| native::literal(&s[r.clone()]))
                .unwrap_or_default();
            let title = doc
                .property(s, i, "label")
                .map(|r| value(s, r).to_owned())
                .unwrap_or_else(|| {
                    if key.is_empty() {
                        format!("{tag} {i}")
                    } else {
                        key.trim_matches(['"', '\'']).to_owned()
                    }
                });
            let color = doc.property(s, i, "color");
            areas.push(Area {
                key,
                token: sec.heading.terms.get(1).cloned(),
                title,
                color,
                section: Some(i),
                parent: sec.parent.checked_sub(1),
            });
        }
        Ok(Self {
            layout: layout::Layout::read(&doc, s),
            doc,
            areas,
            lanes,
            owners: vec![],
            active: None,
            native: Default::default(),
        })
    }

    fn named(&mut self, s: &str, span: Range<usize>) -> usize {
        let key = native::literal(&s[span.clone()]);
        if let Some(id) = self.areas.iter().position(|a| a.key == key) {
            return id;
        }
        self.areas.push(Area {
            title: key.clone(),
            key,
            token: Some(span),
            color: None,
            section: None,
            parent: None,
        });
        self.areas.len() - 1
    }

    fn assign(&mut self, i: usize, area: Option<usize>, origin: Origin) {
        if self.owners.len() <= i {
            self.owners.resize_with(i + 1, Owner::default);
        }
        if area.is_none() {
            return;
        }
        let prev = &mut self.owners[i];
        let origin = if prev.area.is_some() {
            Origin::Shared
        } else {
            origin
        };
        *prev = Owner { area, origin };
    }

    fn inherit_lanes(&mut self, g: &Graph) {
        if !self.lanes || self.areas.is_empty() {
            return;
        }
        for i in 0..g.nodes.len() {
            if self.owners[i].area.is_some() {
                continue;
            }
            // The bundled ActDiag builder checks already-assigned parents
            // in declaration order, then falls back to the first lane.
            let parent = g
                .links
                .iter()
                // ActDiag uses the textual pair, independent of the drawn arrow.
                .map(|l| l.arrow.endpoints(l.from, l.to))
                .filter_map(|(first, last)| (last == i).then_some(first))
                .filter(|&n| self.owners[n].area.is_some())
                .min();
            self.owners[i].area = parent.and_then(|n| self.owners[n].area).or(Some(0));
        }
    }

    fn member_count(&self, area: usize) -> usize {
        let immediate = self.owners.iter().filter(|m| m.area == Some(area)).count();
        immediate + self.areas.iter().filter(|a| a.parent == Some(area)).count()
    }

    pub fn decorate(
        &self,
        s: &str,
        mut cards: Vec<Card>,
        wires: Vec<Wire>,
        vertical: bool,
    ) -> Result<Board, String> {
        if self.areas.is_empty() {
            return Ok(Board::new(cards, wires, vertical));
        }
        if self.areas.len() > 32 {
            return Err("Design view fits 32 groups or lanes.".into());
        }
        let n = cards.len();
        let mut parents: Vec<_> = self.owners.iter().map(|m| m.area.map(|k| n + k)).collect();
        for (j, area) in self.areas.iter().enumerate() {
            let mut card = Card::new(&area.title);
            card.section = true;
            let count = self.member_count(j);
            card.detail = if count == 0 {
                "Empty".into()
            } else {
                count.to_string()
            };
            card.color = Color32::from_hex(Properties::text(s, &area.color)).ok();
            cards.push(card);
            parents.push(area.parent.map(|k| n + k));
        }
        if self.lanes {
            Board::lanes(cards, wires, &parents[..n])
        } else {
            Board::nested(cards, wires, &parents, vertical)
        }
    }
}

pub(super) fn properties(s: &str, e: &Entry, edge: bool) -> Properties {
    let color = e.option(s, "color");
    Properties {
        label: e.option(s, "label"),
        shape: e.option(s, "shape"),
        fill: if edge { None } else { color.clone() },
        stroke: if edge {
            color
        } else {
            e.option(s, "linecolor")
        },
        style: e.option(s, "style"),
        brackets: e.append.is_some(),
        append: Some(e.append.unwrap_or(e.span.end)),
    }
}

pub(super) fn declaration(
    s: &str,
    node: &mut Node,
    e: &Entry,
    mut props: Properties,
    shared: bool,
) {
    if node.line.is_some() && e.append.is_none() {
        return;
    }
    if shared {
        node.inherited = props;
        return;
    }
    props = props.inherit(&node.props);
    if let Some(label) = props.label.clone() {
        let range = content(s, label);
        node.name = s[range.clone()].into();
        node.span = Some(range);
    }
    node.props = props;
    node.line = Some(e.removable(s));
}

struct Chain {
    ids: Vec<Vec<usize>>,
    arrows: Vec<Range<usize>>,
}
struct Index<'a> {
    graph: Graph,
    source: &'a str,
    classes: HashMap<String, Properties>,
    defaults: Properties,
}

impl Index<'_> {
    fn entry(&mut self, m: &mut Regions, k: usize) -> Result<(), String> {
        let s = self.source;
        let e = &m.doc.entries[k];
        let Some(id) = e.term(s, 0) else {
            return Ok(());
        };
        if let Some((key, token)) = e.assignment(s) {
            if e.owner == 0 {
                self.global(key, token);
            }
            return Ok(());
        }
        if id == "class" {
            if let Some(name) = e.term(s, 1) {
                self.classes.insert(name.into(), properties(s, e, false));
            }
            return Ok(());
        }
        if id == "plugin" {
            return Err("Plugins are disabled in local previews.".into());
        }
        let Chain { ids, arrows } = self.chain(e)?;
        let edge = !arrows.is_empty();
        let props = properties(s, e, edge);
        let mut area = e.owner.checked_sub(1);
        let group = (!m.lanes && !edge).then(|| e.option(s, "group")).flatten();
        if edge {
            self.connect(e, &ids, &arrows, props)?;
        } else {
            self.describe(e, &ids[0], props);
        }
        if let Some(r) = &group {
            area = Some(m.named(s, r.clone()));
        }
        let origin = if edge || ids[0].len() > 1 {
            Origin::Shared
        } else {
            group.map_or(Origin::Declaration(k), Origin::Attribute)
        };
        for i in ids.iter().flatten().copied() {
            m.assign(i, area, origin.clone());
        }
        Ok(())
    }

    fn global(&mut self, key: &str, token: Range<usize>) {
        match key {
            "orientation" => {
                self.graph.flow = if value(self.source, token.clone()) == "portrait" {
                    Direction::Down
                } else {
                    Direction::Right
                };
                self.graph.direction = Some(content(self.source, token));
            }
            "default_shape" => self.defaults.shape = Some(token),
            "default_node_color" => self.defaults.fill = Some(token),
            "default_line_color" | "default_linecolor" => self.defaults.stroke = Some(token),
            _ => {}
        }
    }

    fn describe(&mut self, e: &Entry, nodes: &[usize], props: Properties) {
        let class = e
            .option(self.source, "class")
            .and_then(|r| self.classes.get(value(self.source, r)));
        for &i in nodes {
            let node = &mut self.graph.nodes[i];
            if let Some(style) = class {
                node.inherited = style.clone().inherit(&node.inherited);
            }
            declaration(self.source, node, e, props.clone(), nodes.len() > 1);
        }
    }

    fn chain(&mut self, e: &Entry) -> Result<Chain, String> {
        let mut ids: Vec<Vec<usize>> = vec![];
        let mut arrows = vec![];
        for (pos, r) in e.terms.iter().enumerate() {
            let id = &self.source[r.clone()];
            if pos % 2 == 0 {
                let key = native::literal(id);
                let i = match self.graph.nodes.iter().position(|n| n.key == key) {
                    Some(i) => i,
                    None => self.graph.index(id),
                };
                if i == 64 {
                    return Err("Design view fits 64 nodes.".into());
                }
                let node = &mut self.graph.nodes[i];
                node.key = key;
                if node.line.is_none() && node.inherited.append.is_none() {
                    node.inherited = self.defaults.clone();
                    node.name = node.key.clone();
                }
                if pos == 0 || e.term(self.source, pos - 1) != Some(",") {
                    ids.push(vec![i]);
                } else {
                    ids.last_mut().unwrap().push(i);
                }
            } else if id != "," {
                connector(id).ok_or("Use Source for this connector.")?;
                arrows.push(r.clone());
            }
        }
        if e.terms.len().is_multiple_of(2) {
            return Err("Missing a node identifier.".into());
        }
        Ok(Chain { ids, arrows })
    }

    fn connect(
        &mut self,
        e: &Entry,
        ids: &[Vec<usize>],
        arrows: &[Range<usize>],
        props: Properties,
    ) -> Result<(), String> {
        let s = self.source;
        let single = e.terms.len() == 3;
        let span = props.label.as_ref().map(|r| content(s, r.clone()));
        let label = Properties::text(s, &props.label);
        for (r, pair) in arrows.iter().zip(ids.windows(2)) {
            let arrow = connector(&s[r.clone()]).unwrap();
            for &a in &pair[0] {
                for &b in &pair[1] {
                    let (from, to) = arrow.endpoints(a, b);
                    self.graph.links.push(Link {
                        from,
                        to,
                        arrow,
                        operator: Some(r.clone()),
                        props: props.clone(),
                        label: label.to_owned(),
                        span: span.clone(),
                        range: e.span.clone(),
                        line: single.then(|| e.removable(s)),
                        ..Default::default()
                    });
                    self.graph.enforce_limits()?;
                }
            }
        }
        Ok(())
    }
}

pub(super) fn parse(f: Format, s: &str) -> Result<Graph, String> {
    let mut model = Regions::read(s, f)?;
    let mut graph = Graph::blank(f, false, model.doc.sections[0].body.end);
    if model.lanes {
        graph.flow = Direction::Down;
    }
    let mut index = Index {
        graph,
        source: s,
        classes: HashMap::new(),
        defaults: Properties::default(),
    };
    for k in 0..model.doc.entries.len() {
        index.entry(&mut model, k)?;
    }
    let mut g = index.graph;
    if let Some(span) = index.defaults.shape {
        let shape = value(s, span);
        g.create.shape = g
            .shapes()
            .iter()
            .find(|(_, token)| *token == shape)
            .map_or("box", |(_, token)| token);
    }
    model.inherit_lanes(&g);
    model.index_artwork(&g);
    g.regions = Some(Box::new(model));
    g.decorate(s)?;
    Ok(g)
}

fn connector(token: &str) -> Option<Arrow> {
    match token {
        "-<" => Some(Arrow::Forward),
        ">-" => Some(Arrow::Reverse),
        ">-<" => Some(Arrow::Both),
        _ => Arrow::read(token),
    }
}

pub(super) fn style(s: &str, link: &Link, wire: &mut Wire) {
    let mark = |many| canvas::Tip::Cardinality {
        many,
        optional: false,
    };
    match link.operator.as_ref().map(|r| &s[r.clone()]) {
        Some(">-<") => wire.tips = [mark(true); 2],
        Some(">-") | Some("-<") => wire.tips = [mark(false), mark(true)],
        _ => link.arrow.style(wire),
    }
}

pub(super) fn choose(ui: &mut Ui, f: Format, s: &str, r: Range<usize>) -> Option<String> {
    let options = [
        ("->", "Forward"),
        ("<-", "Reverse"),
        ("<->", "Two-way"),
        ("--", "Line"),
        ("-<", "One to many"),
        (">-", "Many to one"),
        (">-<", "Many to many"),
    ];
    let token = &s[r.clone()];
    let current = options.iter().find(|(t, _)| *t == token)?.1;
    let mut selected = token;
    egui::ComboBox::from_id_salt("blockdiag_direction")
        .width(136.)
        .selected_text(current)
        .show_ui(ui, |ui| {
            for (t, name) in options
                .iter()
                .copied()
                .take(if f == Format::Actdiag { 4 } else { 7 })
            {
                ui.selectable_value(&mut selected, t, format!("{name}     {t}"));
            }
        });
    (selected != token).then(|| replace(s, r, selected))
}
