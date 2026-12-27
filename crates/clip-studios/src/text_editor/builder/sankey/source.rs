//! Pair each CSV field with the Merman source span for its decoded value.
//! Keep quotes, spacing, comments and line terminators around those spans.
use super::*;
use clip_diagrams::diagram::mermaid_source::{Model, families::sankey::SankeyLink};
use std::collections::BTreeMap;

const CSV: &str = "Keep one flow per line with a source, destination and numeric amount. Use Source for custom fields.";
const LIMIT: &str = "Use Source for diagrams above 96 nodes or 192 flows.";
const CYCLE: &str = "A Sankey cannot flow back into itself. Choose a downstream destination.";

struct Field {
    raw: Range<usize>,
    payload: Range<usize>,
    quoted: bool,
}

impl Field {
    fn read(s: &str, raw: Range<usize>, payload: Range<usize>) -> Result<Self, String> {
        let token = s.get(raw.clone()).ok_or(CSV)?;
        let quoted = token.starts_with('"');
        let trim = if quoted {
            if token.len() < 2 || !token.ends_with('"') {
                return Err(CSV.into());
            }
            raw.start + 1..raw.end - 1
        } else {
            raw.clone()
        };
        if payload.is_empty() || trimmed(s, trim) != payload {
            return Err(CSV.into());
        }
        Ok(Self {
            raw,
            payload,
            quoted,
        })
    }

    fn change(&self, s: &str, value: &str) -> (Range<usize>, String) {
        let escaped = value.replace('"', "\"\"");
        if self.quoted || !value.contains([',', '"']) {
            return (self.payload.clone(), escaped);
        }
        // Mermaid requires delimiters immediately outside the quotes.
        // Move any padding inside, where it still trims to the same value.
        let left = &s[self.raw.start..self.payload.start];
        let right = &s[self.payload.end..self.raw.end];
        (self.raw.clone(), format!("\"{left}{escaped}{right}\""))
    }
}

fn fields(
    s: &str,
    line: &Range<usize>,
    [a, b, c]: [Range<usize>; 3],
) -> Result<[Field; 3], String> {
    let end = line.start + s[line.clone()].trim_end_matches(['\r', '\n']).len();
    let comma = |a: &Range<usize>, b: &Range<usize>| {
        let sep = s.get(a.end..b.start)?.find(',')?;
        Some(a.end + sep)
    };
    let left = comma(&a, &b).ok_or(CSV)?;
    let right = comma(&b, &c).ok_or(CSV)?;
    Ok([
        Field::read(s, line.start..left, a)?,
        Field::read(s, left + 1..right, b)?,
        Field::read(s, right + 1..end, c)?,
    ])
}

fn rows(s: &str) -> Result<impl Iterator<Item = Range<usize>> + '_, String> {
    let (_, header) = mermaid_header(s).ok_or(CSV)?;
    Ok(statements(s).filter_map(move |(text, _, line)| {
        (line.start >= header.end && !text.is_empty() && !text.starts_with("%%")).then_some(line)
    }))
}

fn payloads(
    s: &str,
    spans: &mut impl Iterator<Item = (String, Range<usize>)>,
) -> Result<[Range<usize>; 3], String> {
    let mut next = |key: &str| {
        let (detail, range) = spans.next().ok_or(CSV)?;
        (detail == key && s.get(range.clone()).is_some())
            .then_some(range)
            .ok_or(CSV)
    };
    Ok([
        next("sankey source")?,
        next("sankey target")?,
        next("sankey link value")?,
    ])
}

fn amount(text: &str) -> Result<f64, String> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| *v == 0. || (1e-12..=1e12).contains(v))
        .ok_or_else(|| {
            "Use a nonnegative number from 0.000000000001 to 1000000000000, or zero.".into()
        })
}

fn label(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 180
        || !name.bytes().all(|c| (b' '..=b'~').contains(&c))
        || name.contains("%%")
        || name.contains(['<', '>'])
    {
        return Err(
            "Use a printable ASCII name without angle brackets or %% (up to 180 characters)."
                .into(),
        );
    }
    Ok(())
}

fn quoted(name: &str) -> String {
    if name.contains([',', '"']) {
        format!("\"{}\"", name.replace('"', "\"\""))
    } else {
        name.to_owned()
    }
}

pub(super) struct Flow {
    pub ends: [usize; 2],
    pub value: f64,
    pub line: Range<usize>,
    fields: [Field; 3],
}

#[derive(Default)]
pub(super) struct Node {
    pub name: String,
    pub incoming: Vec<usize>,
    pub outgoing: Vec<usize>,
    pub input: f64,
    pub output: f64,
}

impl Node {
    pub fn balanced(&self) -> bool {
        self.imbalance(self.input, self.output).is_none()
    }

    pub fn imbalance(&self, input: f64, output: f64) -> Option<f64> {
        let difference = input - output;
        (!self.incoming.is_empty()
            && !self.outgoing.is_empty()
            && difference.abs() > input.max(output) * 1e-10)
            .then_some(difference)
    }
}

pub(super) struct Diagram {
    source: String,
    names: BTreeMap<String, usize>,
    pub nodes: Vec<Node>,
    pub flows: Vec<Flow>,
}

impl Diagram {
    pub fn read(s: &str) -> Result<Self, String> {
        let (model, facts) = little_clip_core::diagram::mermaid::capture(s, "sankey")?;
        let Model::Sankey(data) = model else {
            return Err(CSV.into());
        };
        if data.graph.nodes.len() > 96 || data.graph.links.len() > 192 {
            return Err(LIMIT.into());
        }
        let mut nodes = vec![];
        let mut names = BTreeMap::new();
        for entry in data.graph.nodes {
            label(&entry.id)?;
            names.insert(entry.id.clone(), nodes.len());
            nodes.push(Node {
                name: entry.id,
                ..Default::default()
            });
        }
        let mut diagram = Self {
            source: s.into(),
            names,
            nodes,
            flows: vec![],
        };
        let spans = facts.symbols.into_iter().filter_map(|sym| {
            let detail = sym.detail?;
            detail
                .starts_with("sankey ")
                .then_some((detail, sym.selection.start..sym.selection.end))
        });
        diagram.read_links(s, data.graph.links, spans)?;
        Ok(diagram)
    }

    // Consume all three projections together. A misplaced comment or an
    // unsupported multiline record cannot shift later edits onto another row.
    fn read_links(
        &mut self,
        s: &str,
        links: Vec<SankeyLink>,
        mut spans: impl Iterator<Item = (String, Range<usize>)>,
    ) -> Result<(), String> {
        let mut lines = rows(s)?;
        for link in links {
            let line = lines.next().ok_or(CSV)?;
            let values = fields(s, &line, payloads(s, &mut spans)?)?;
            self.push(line, values, link)?;
        }
        if self.flows.is_empty() || lines.next().is_some() || spans.next().is_some() {
            return Err(CSV.into());
        }
        Ok(())
    }

    fn push(
        &mut self,
        line: Range<usize>,
        fields: [Field; 3],
        link: SankeyLink,
    ) -> Result<(), String> {
        let labels = [link.source, link.target];
        let value = link.value.as_f64().ok_or(CSV)?;
        let mut ends = [0; 2];
        for (side, name) in labels.iter().enumerate() {
            let raw = &self.source[fields[side].payload.clone()];
            if raw.replace("\"\"", "\"") != *name {
                return Err("Use Source for normalized or formatted Sankey names.".into());
            }
            ends[side] = *self.names.get(name).ok_or(CSV)?;
        }
        if amount(&self.source[fields[2].payload.clone()])? != value {
            return Err(CSV.into());
        }
        let i = self.flows.len();
        self.nodes[ends[0]].outgoing.push(i);
        self.nodes[ends[0]].output += value;
        self.nodes[ends[1]].incoming.push(i);
        self.nodes[ends[1]].input += value;
        self.flows.push(Flow {
            ends,
            value,
            line,
            fields,
        });
        Ok(())
    }

    pub fn ends(&self, i: usize) -> [String; 2] {
        self.flows[i].ends.map(|node| self.nodes[node].name.clone())
    }

    fn check_ends(&self, ends: &[String; 2], ignore: Option<usize>) -> Result<(), String> {
        let [from, to] = ends;
        label(from)?;
        label(to)?;
        if from == to {
            return Err(CYCLE.into());
        }
        let (Some(start), Some(stop)) = (self.names.get(to), self.names.get(from)) else {
            return Ok(());
        };
        let mut visited = vec![false; self.nodes.len()];
        let mut next = vec![*start];
        while let Some(node) = next.pop() {
            if node == *stop {
                return Err(CYCLE.into());
            }
            if std::mem::replace(&mut visited[node], true) {
                continue;
            }
            next.extend(
                self.nodes[node]
                    .outgoing
                    .iter()
                    .filter(|&&i| Some(i) != ignore)
                    .map(|&i| self.flows[i].ends[1]),
            );
        }
        Ok(())
    }

    pub fn edit(&self, s: &str, change: Change) -> Result<(String, Pick), String> {
        if self.source != s {
            return Err("Source changed. Wait for the flows to refresh.".into());
        }
        let mut edits = vec![];
        let focus = match change {
            Change::Rename(i, name) => {
                self.rename(i, name.trim(), &mut edits)?;
                Pick::from(i)
            }
            Change::Value(i, v) => {
                self.set_amount(i, &v.to_string(), &mut edits)?;
                Pick::Link(i)
            }
            Change::Write(i, names, v) => {
                let ends = names.map(|n| n.trim().to_owned());
                self.check_ends(&ends, i)?;
                let row = self.write(i, ends, v.trim(), &mut edits)?;
                Pick::Link(row)
            }
            Change::Via(i, name) => {
                self.via(i, name.trim(), &mut edits)?;
                Pick::Link(i + 1)
            }
            Change::Balance(i) => {
                self.balance(i, &mut edits)?;
                Pick::from(i)
            }
            Change::Remove(i) => {
                if self.flows.len() < 2 {
                    return Err("Keep one flow in the diagram.".into());
                }
                edits.push((self.flows[i].line.clone(), String::new()));
                Pick::Link(i.min(self.flows.len() - 2))
            }
        };
        Ok((patches(s, edits), focus))
    }

    fn rename(&self, i: usize, name: &str, edits: &mut Edits) -> Result<(), String> {
        label(name)?;
        let node = &self.nodes[i];
        if self.names.contains_key(name) && node.name != name {
            return Err(
                "That name is in use. Edit an individual flow to change its destination.".into(),
            );
        }
        for (side, rows) in [&node.outgoing, &node.incoming].into_iter().enumerate() {
            edits.extend(
                rows.iter()
                    .map(|&j| self.flows[j].fields[side].change(&self.source, name)),
            );
        }
        Ok(())
    }

    fn set_amount(&self, i: usize, text: &str, edits: &mut Edits) -> Result<(), String> {
        let flow = &self.flows[i];
        if amount(text)? != flow.value {
            edits.push(flow.fields[2].change(&self.source, text));
        }
        Ok(())
    }

    fn write(
        &self,
        i: Option<usize>,
        ends: [String; 2],
        value: &str,
        edits: &mut Edits,
    ) -> Result<usize, String> {
        if let Some(i) = i {
            let flow = &self.flows[i];
            self.set_amount(i, value, edits)?;
            for (side, name) in ends.iter().enumerate() {
                if self.nodes[flow.ends[side]].name != *name {
                    edits.push(flow.fields[side].change(&self.source, name));
                }
            }
            return Ok(i);
        }
        amount(value)?;
        let [from, to] = ends.map(|name| quoted(&name));
        let last = self.flows.len() - 1;
        self.after(last, format!("{from},{to},{value}"), edits)?;
        Ok(last + 1)
    }

    fn via(&self, i: usize, name: &str, edits: &mut Edits) -> Result<(), String> {
        label(name)?;
        if self.names.contains_key(name) {
            return Err("Use a new name for the intermediate node.".into());
        }
        let flow = &self.flows[i];
        let [_, target, value] = &flow.fields;
        edits.push(target.change(&self.source, name));
        let target = &self.source[target.raw.clone()];
        let value = &self.source[value.raw.clone()];
        self.after(i, format!("{},{target},{value}", quoted(name)), edits)
    }

    fn after(&self, i: usize, row: String, edits: &mut Edits) -> Result<(), String> {
        if self.flows.len() >= 192 {
            return Err(LIMIT.into());
        }
        let s = &self.source;
        let at = self.flows[i].line.end;
        let nl = newline(s);
        let text = if s[..at].ends_with('\n') {
            format!("{row}{nl}")
        } else {
            format!("{nl}{row}")
        };
        edits.push((at..at, text));
        Ok(())
    }

    fn balance(&self, i: usize, edits: &mut Edits) -> Result<(), String> {
        let node = &self.nodes[i];
        if node.balanced() || node.output == 0. {
            return Err("Set an outgoing amount before scaling this node.".into());
        }
        for &row in &node.outgoing {
            let v = self.flows[row].value;
            self.set_amount(
                row,
                &rounded(v / node.output * node.input).to_string(),
                edits,
            )?;
        }
        Ok(())
    }
}
type Edits = Vec<(Range<usize>, String)>;
