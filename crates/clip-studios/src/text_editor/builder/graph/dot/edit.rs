//! All operations return one draft. Statement owners, default snapshots and
//! endpoint spans refer to the immutable source that produced the surface.
use super::*;
use labels::quoted;

pub(super) type Draft = Result<String, &'static str>;

// Keep Graphviz escapes (\n, \N etc.) while protecting the enclosing
// quotes. A typed record caption cannot create another field or port.
pub(super) fn escape(input: &str, field: bool) -> String {
    let mut out = String::new();
    let mut escaped = false;
    for ch in input.trim().chars() {
        if ch == '"' {
            if escaped {
                out.push('\\');
            }
            out.push('\\');
        } else if field && !escaped && "|<>{}".contains(ch) {
            out.push('\\');
        }
        out.push(ch);
        escaped = ch == '\\' && !escaped;
    }
    if escaped {
        out.push('\\');
    }
    out
}

impl Scope {
    fn indent<'a>(&self, s: &'a str) -> &'a str {
        let line = s[..self.close].rsplit('\n').next().unwrap_or("");
        &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
    }
    fn step(s: &str) -> &'static str {
        if s.contains("\n\t") {
            "\t"
        } else if s
            .lines()
            .any(|line| line.starts_with("  ") && !line.starts_with("   "))
        {
            "  "
        } else {
            "    "
        }
    }
    fn append(&self, s: &str, text: &str) -> (Span, String) {
        let nl = newline(s);
        let base = s[..self.close].trim_end_matches([' ', '\t']).len();
        let own_line = s[..base].ends_with('\n');
        let at = if own_line { base } else { self.close };
        let indent = self.indent(s);
        let step = Self::step(s);
        let lead = if own_line { "" } else { nl };
        let closing = if own_line { "" } else { indent };
        let statement = format!("{lead}{indent}{step}{text}{nl}{closing}");
        (at..at, statement)
    }
}

impl Editor {
    fn fresh_id(&self, g: &Graph, name: &str, group: bool) -> String {
        let words = name
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("_")
            .to_ascii_lowercase();
        let base = if group {
            format!("cluster_{words}")
        } else if simple_identifier(&words) {
            words
        } else {
            "step".into()
        };
        (1..)
            .map(|k| {
                if k == 1 {
                    base.clone()
                } else {
                    format!("{base}_{k}")
                }
            })
            .find(|id| !g.nodes.iter().any(|n| &n.key == id))
            .unwrap()
    }

    pub(super) fn add(
        &self,
        g: &Graph,
        s: &str,
        shape: &str,
        parent: Option<usize>,
        after: Option<Port>,
    ) -> Result<(String, String), &'static str> {
        let i = self.scope(parent);
        let region = &self.scopes[i];
        if region.compound {
            return Err(
                "A subgraph used as an endpoint also creates connections. Edit it in Source.",
            );
        }
        let cluster = shape == "cluster";
        let name = g.name.trim();
        let key = self.fresh_id(g, name, cluster);
        let text = escape(name, shape == "record");
        let id = quoted(&key);
        let (focus, line) = if cluster {
            let index = self
                .scopes
                .iter()
                .filter(|r| r.span.start < region.close)
                .count();
            let nl = newline(s);
            let step = Scope::step(s);
            let align = format!("{nl}{}{step}", region.indent(s));
            let line = format!(
                "subgraph {id} {{{align}{step}label=\"{text}\";{align}{step}style=rounded;{align}}}"
            );
            (format!("#scope{index}"), line)
        } else {
            let body = match shape {
                "" => format!("label=\"{text}\""),
                "record" => format!("shape=Mrecord, label=\"{{{text}|{{<in> In|<out> Out}}}}\""),
                _ => format!("shape={shape}, label=\"{text}\""),
            };
            (id.clone(), format!("{id} [{body}];"))
        };
        let mut changes = vec![region.append(s, &line)];
        if let Some(port) = after.filter(|_| !cluster) {
            let edge = g.relation(&g.endpoint(port).id, &id);
            changes.push(self.scopes[0].append(s, edge.trim()));
            // At a shared insertion offset, install the declaration first
            // in the final text so its scoped defaults still apply.
            changes.reverse();
        }
        Ok((focus, patches(s, changes)))
    }

    pub(super) fn move_to(&self, s: &str, g: &Graph, i: usize, target: Option<usize>) -> Draft {
        let place = self.places.get(i).ok_or("Choose a node to assign.")?;
        let node = &g.nodes[i];
        let current = node.parent;
        let to = &self.scopes[self.scope(target)];
        if target == current {
            return Err("This node already belongs here.");
        }
        if to.compound || self.scopes[self.scope(current)].compound {
            return Err("This subgraph is used as an endpoint. Edit it in Source.");
        }
        if place.shared || place.declarations.len() > 1 {
            return Err("Use Source for a node with shared or repeated declarations.");
        }
        if current.is_some()
            && place
                .references
                .iter()
                .any(|&scope| self.owner(scope) == current)
        {
            return Err(
                "A connection inside the group pins this node. Move that statement in Source.",
            );
        }
        let mut changes = vec![];
        let text = if let Some((scope, line)) = place.declarations.first() {
            if *scope != self.scope(current) {
                return Err("A rank or nested block also owns this node. Use Source.");
            }
            changes.push((line.clone(), String::new()));
            s[line.clone()].trim().into()
        } else {
            format!("{};", node.id)
        };
        changes.push(to.append(s, &text));
        Ok(patches(s, changes))
    }

    pub(super) fn rename(&self, s: &str, g: &Graph, pick: Pick, value: &str) -> Option<String> {
        match pick {
            Pick::Link(i) if self.link_label(s, i) => {
                g.links[i].props.set_label(s, &escape(value, false))
            }
            Pick::Port(port) if self.can_name(g, port) => {
                let n = g.endpoint(port);
                let cell = port.row.is_some() || n.fixed_label;
                let text = escape(value, cell);
                if cell {
                    Some(replace(s, n.span.clone()?, &text))
                } else {
                    self.node_attr(s, g, port.node, "label", &n.props.label, &text)
                }
            }
            _ => None,
        }
    }

    pub(super) fn can_name(&self, g: &Graph, port: Port) -> bool {
        let node = g.endpoint(port);
        if node.fixed_label || port.row.is_some() {
            node.span.is_some() && !self.places[port.node].shared
        } else {
            true
        }
    }

    pub(super) fn link_label(&self, s: &str, i: usize) -> bool {
        let statement = &self.statements[self.segments[i].statement];
        !statement
            .style
            .props
            .label
            .as_ref()
            .is_some_and(|r| s[r.clone()].starts_with('<'))
    }

    pub(super) fn node_attr(
        &self,
        s: &str,
        g: &Graph,
        i: usize,
        key: &str,
        span: &Option<Span>,
        value: &str,
    ) -> Option<String> {
        let node = &g.nodes[i];
        let statement = format!("{key}=\"{value}\"");
        if i >= self.places.len() {
            return Some(if let Some(r) = span {
                replace(s, r.clone(), &format!("\"{value}\""))
            } else {
                let scope = &self.scopes[self.scope(Some(i))];
                patches(s, vec![scope.append(s, &format!("{statement};"))])
            });
        }
        if self.places[i].shared || node.props.append.is_none() {
            let line = format!("{} [{statement}];", node.id);
            return Some(patches(s, vec![self.scopes[0].append(s, &line)]));
        }
        node.props.set(s, span, key, value)
    }

    pub(super) fn fill(&self, s: &str, g: &Graph, i: usize, color: &str) -> Option<String> {
        let node = &g.nodes[i];
        let style = Properties::text(s, &node.effective().style);
        if self.places.get(i).is_some_and(|p| !p.shared) {
            return g.fill(s, i, color);
        }
        if i >= self.places.len() && styles::has(style, "filled") && node.props.fill.is_some() {
            return self.node_attr(s, g, i, "fillcolor", &node.props.fill, color);
        }
        let mut options = format!("fillcolor=\"{color}\"");
        if !styles::has(style, "filled") {
            let extra = if style.is_empty() {
                String::new()
            } else {
                format!("{style},")
            };
            options.push_str(&format!(", style=\"{extra}filled\""));
        }
        let change = if i >= self.places.len() {
            self.scopes[self.scope(Some(i))].append(s, &format!("graph [{options}];"))
        } else {
            self.scopes[0].append(s, &format!("{} [{options}];", node.id))
        };
        Some(patches(s, vec![change]))
    }

    pub(super) fn connect(&self, s: &str, g: &Graph, a: Port, b: Port) -> Draft {
        if g.links.len() >= 256 {
            return Err("Design supports 256 connections.");
        }
        if self.strict
            && g.links.iter().any(|l| {
                (a.node == l.from && b.node == l.to)
                    || (!g.directed && a.node == l.to && b.node == l.from)
            })
        {
            return Err("Strict graphs allow just one link between these nodes.");
        }
        let text = g.relation(&g.endpoint(a).id, &g.endpoint(b).id);
        Ok(patches(s, vec![self.scopes[0].append(s, text.trim())]))
    }

    pub(super) fn removable(s: &str, edge: &Link) -> Option<Span> {
        edge.line.clone().filter(|r| !comments(&s[r.clone()]))
    }

    fn keep(&self, scope: usize, node: usize, line: &Span, count: usize) -> bool {
        let p = &self.places[node];
        line.contains(&p.first.start)
            || (p.references.iter().filter(|&&k| k == scope).count() == count
                && !p.declarations.iter().any(|d| d.0 == scope))
    }

    pub(super) fn remove_edge(&self, s: &str, g: &Graph, i: usize) -> Option<String> {
        let edge = &g.links[i];
        let line = Self::removable(s, edge)?;
        // Deleting an implicit node's last reference should not delete
        // that node or move its declaration outside the original scope.
        let scope = self.statements[self.segments[i].statement].scope;
        let mut keep = Vec::new();
        let here = if edge.from == edge.to { 2 } else { 1 };
        for j in [edge.from, edge.to] {
            if self.keep(scope, j, &line, here) && !keep.contains(&j) {
                keep.push(j);
            }
        }
        if keep.is_empty() {
            return Some(replace(s, line, ""));
        }
        let declarations = keep
            .iter()
            .map(|&i| format!("{};", g.nodes[i].id))
            .collect::<Vec<_>>()
            .join(" ");
        let start = line.end - s[line.clone()].trim_start().len();
        let stop = line.start + s[line].trim_end().len();
        Some(replace(s, start..stop, &declarations))
    }
}

fn comments(text: &str) -> bool {
    text.contains("/*")
        || text.contains("//")
        || text.lines().any(|line| line.trim_start().starts_with('#'))
}

impl Statement {
    pub(super) fn split(&self, s: &str) -> Result<String, &'static str> {
        if self.chain.len() < 3 {
            return Err("Edit an endpoint set in Source to preserve its membership.");
        }
        let mut suffix = String::new();
        if self.attrs.props.brackets {
            let from = self.chain.last().unwrap().end;
            let end = self.attrs.props.append.unwrap() + 1;
            let options = &s[from..end];
            if comments(options) {
                return Err("Split this chain in Source to place its attribute comments.");
            }
            if options.len().saturating_mul(self.count) > 256 * 1024 {
                return Err("Splitting would exceed the editable size limit.");
            }
            suffix.push_str(options);
        }
        let changes = self.chain[1..self.count]
            .iter()
            .map(|r| {
                let middle = &s[r.clone()];
                (r.end..r.end, format!("{suffix}; {middle}"))
            })
            .collect();
        Ok(patches(s, changes))
    }

    pub(super) fn set(&self, s: &str, key: &str, value: &str) -> Option<String> {
        self.attrs
            .props
            .set(s, &self.attrs.other.get(key).cloned(), key, value)
    }

    pub(super) fn attach(&self, s: &str, end: &Endpoint, side: usize, port: &str) -> Draft {
        if self.chain.len() != 2 {
            return Err("Split the chain before changing one endpoint.");
        }
        let key = ["tailport", "headport"][side];
        if self.attrs.other.contains_key(key)
            || end.suffix.is_empty() && !self.style.read(s, key).is_empty()
        {
            return self.set(s, key, port).ok_or("Check the port attribute.");
        }
        let raw = &s[end.span.clone()];
        if comments(raw) {
            return Err("Use Source for an endpoint containing comments.");
        }
        let suffix = if port.is_empty() {
            String::new()
        } else {
            port.split(':')
                .map(|v| format!(":{}", quoted(v)))
                .collect::<String>()
        };
        Ok(replace(
            s,
            end.span.start + end.name_len..end.span.end,
            &suffix,
        ))
    }
}

// The caption and port key are separate. Renaming a field never breaks
// edges already attached to it. A new field receives a fresh key.
impl Editor {
    pub(super) fn record_end(&self, s: &str, g: &Graph, i: usize) -> Option<usize> {
        let node = &g.nodes[i];
        let label = node.props.label.as_ref()?;
        let shape = Properties::text(s, &node.effective().shape);
        (matches!(shape, "record" | "Mrecord")
            && s[label.clone()].starts_with('"')
            && !self.places[i].shared
            && node.members.len() < 64)
            .then_some(label.end - 1)
    }

    pub(super) fn add_port(&self, s: &str, g: &Graph, i: usize, name: &str) -> Option<String> {
        let at = self.record_end(s, g, i)?;
        let fields = &g.nodes[i].members;
        let key = (1..)
            .map(|n| format!("p{n}"))
            .find(|id| !fields.iter().any(|f| f.key == *id))?;
        let text = escape(name, true);
        Some(replace(s, at..at, &format!("|<{key}> {text}")))
    }

    pub(super) fn remove_node(&self, s: &str, g: &Graph, i: usize) -> Option<Span> {
        let line = g.nodes[i].line.clone()?;
        if comments(&s[line.clone()]) {
            return None;
        }
        if let Some(place) = self.places.get(i) {
            return (!place.shared && place.references.is_empty() && place.declarations.len() == 1)
                .then_some(line);
        }
        let id = self.scope(Some(i));
        let area = &self.scopes[id];
        if area.compound
            || !area.members.is_empty()
            || self.scopes.iter().any(|r| r.parent == id)
            || !area.name.is_empty() && !surface::unreferenced(s, &area.name, &line)
        {
            return None;
        }
        let end = if s[line.end..].starts_with(';') {
            line.end + 1
        } else {
            line.end
        };
        let exact = line.start..end;
        Some(
            drawing::entry_line(s, exact.clone())
                .filter(|r| s[exact.end..r.end].trim().is_empty())
                .unwrap_or(exact),
        )
    }

    pub(super) fn rewire(&self, s: &str, g: &Graph, i: usize, side: usize, to: usize) -> Draft {
        let segment = &self.segments[i];
        let statement = &self.statements[segment.statement];
        let end = &segment.ends[side];
        if statement.chain.len() != 2 || comments(&s[end.span.clone()]) {
            return Err("Edit a shared endpoint or its comments in Source.");
        }
        let key = ["tailport", "headport"][side];
        if !statement.style.read(s, key).is_empty() {
            return Err("First clear the port attribute on this endpoint.");
        }
        let target = &g.nodes[to];
        if statement.scope != 0 && self.scope(target.parent) != statement.scope {
            return Err("This edge also assigns group membership. Choose a node in that group.");
        }
        let mut changes = vec![(end.span.clone(), target.id.clone())];
        if self.keep(statement.scope, end.node, &end.span, 1) {
            let at = segment.ends[0].span.start;
            changes.push((at..at, format!("{}; ", g.nodes[end.node].id)));
        }
        Ok(patches(s, changes))
    }
}

// Change just the chosen stroke property. DOT styles such as "rounded"
// and "bold", and any authored options, must survive a dash change.
pub(super) fn style_with(current: &str, remove: &[&str], add: Option<&str>) -> String {
    let mut parts = current
        .split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty() && !remove.contains(v))
        .collect::<Vec<_>>();
    parts.extend(add);
    if parts.is_empty() {
        "solid".into()
    } else {
        parts.join(",")
    }
}
