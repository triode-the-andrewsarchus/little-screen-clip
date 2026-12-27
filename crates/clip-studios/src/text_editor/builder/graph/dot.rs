//! DOT and BlockDiag both allow several statements per line. Retain the
//! statement and value ranges rather than splitting on every ';' or '->'.
use super::*;
use regex::Regex;

struct Grammar {
    node: Regex,
    chain: Regex,
    id: Regex,
    attribute: Regex,
    direction: Regex,
}

impl Grammar {
    fn new() -> Self {
        let id = r#"(?:[\w]+|"(?:[^"\\]|\\.)+")"#;
        Self {
            node: Regex::new(&format!(r"^({id})\s*(?:\[.*\])?$")).unwrap(),
            chain: Regex::new(&format!(
                r"^(?P<nodes>{id}(?:\s*(?:->|--)\s*{id})+)\s*(?:\[.*\])?$"
            ))
            .unwrap(),
            id: Regex::new(id).unwrap(),
            attribute: Regex::new(r#"(?i)(\w+)\s*=\s*("(?:[^"\\]|\\.)*"|[\w.#-]+)"#).unwrap(),
            direction: Regex::new(r#"(?i)^rankdir\s*=\s*"?([lrtb]{2})"?$"#).unwrap(),
        }
    }

    fn props(&self, s: &str, offset: usize, format: Format) -> Properties {
        let mut props = Properties::default();
        let Some(prefix) = s.find('[') else {
            props.append = Some(offset + s.len());
            return props;
        };
        props.brackets = true;
        props.append = Some(offset + s.len() - 1);
        for c in self.attribute.captures_iter(&s[prefix..]) {
            let value = c.get(2).unwrap();
            let range = offset + prefix + value.start()..offset + prefix + value.end();
            match c[1].to_ascii_lowercase().as_str() {
                "label" => props.label = Some(range),
                "shape" => props.shape = Some(range),
                "color" if format == Format::Graphviz => props.stroke = Some(range),
                "color" | "fillcolor" => props.fill = Some(range),
                "style" => props.style = Some(range),
                _ => {}
            }
        }
        props
    }
}

fn quote_body(source: &str, range: &Range<usize>) -> Range<usize> {
    if source[range.clone()].starts_with('"') {
        range.start + 1..range.end - 1
    } else {
        range.clone()
    }
}

impl Graph {
    pub(super) fn dot(&mut self, end: usize, s: &str) -> Result<(), String> {
        let header =
            Regex::new(r#"(?im)^\s*(?:strict\s+)?(digraph|graph|blockdiag|actdiag)\b[^{]*\{"#)
                .unwrap();
        let mut roots = header.captures_iter(s);
        let root = roots.next().ok_or("No diagram block found.")?;
        if roots.next().is_some() {
            return Err("Open a single diagram to edit it on the canvas.".into());
        }
        self.directed = !root[1].eq_ignore_ascii_case("graph");
        if self.format == Format::Graphviz {
            self.flow = Direction::Down;
        }
        let start = root.get(0).unwrap().end();
        if start > end {
            return Err("The diagram has no closing brace.".into());
        }
        let grammar = Grammar::new();
        let mut defaults = Properties::default();
        let mut parents = Vec::new();
        for raw in ranges(s, start, end)? {
            match &s[raw.clone()] {
                "{" => parents.push(defaults.clone()),
                "}" => defaults = parents.pop().ok_or("Unbalanced DOT block.")?,
                _ => {
                    let first = self.nodes.len();
                    self.dot_statement(s, raw, &grammar, &mut defaults);
                    for node in &mut self.nodes[first..] {
                        node.inherited = defaults.clone();
                    }
                }
            }
            self.enforce_limits()?;
        }
        if !parents.is_empty() {
            return Err("Unbalanced DOT block.".into());
        }
        Ok(())
    }

    fn dot_statement(
        &mut self,
        s: &str,
        raw: Range<usize>,
        grammar: &Grammar,
        defaults: &mut Properties,
    ) {
        let line = s[raw.clone()].trim().trim_end_matches(';').trim_end();
        let at = raw.start + s[raw.clone()].len() - s[raw.clone()].trim_start().len();
        if line.is_empty() {
            return;
        }
        if let Some(c) = grammar.direction.captures(line) {
            let token = c.get(1).unwrap();
            self.direction = Some(at + token.start()..at + token.end());
            self.flow = Direction::parse(token.as_str());
        } else if let Some(c) = grammar.node.captures(line) {
            let id = &c[1];
            if id.eq_ignore_ascii_case("node") {
                *defaults = grammar.props(line, at, self.format).inherit(defaults);
                return;
            }
            if ["edge", "graph"].iter().any(|n| n.eq_ignore_ascii_case(id)) {
                return;
            }
            let i = self.index(id);
            if self.nodes[i].line.is_some() && !line.contains('[') {
                return;
            }
            let props = grammar.props(line, at, self.format);
            let node = &mut self.nodes[i];
            let props = props.inherit(&node.props);
            node.name = id.trim_matches('"').to_owned();
            if let Some(span) = props.label.as_ref() {
                let value = quote_body(s, span);
                node.name = s[value.clone()].to_owned();
                node.span = Some(value);
            }
            node.props = props;
            node.line = Some(raw);
        } else if let Some(c) = grammar.chain.captures(line) {
            let ids: Vec<_> = grammar
                .id
                .find_iter(&c["nodes"])
                .take(66)
                .map(|m| self.index(m.as_str()))
                .collect();
            let props = grammar.props(line, at, self.format);
            let span = props.label.as_ref().map(|r| quote_body(s, r));
            let label = span.as_ref().map_or("", |r| &s[r.clone()]);
            let standalone = ids.len() == 2;
            for pair in ids.windows(2) {
                self.links.push(Link {
                    from: pair[0],
                    to: pair[1],
                    label: label.to_owned(),
                    range: raw.clone(),
                    line: standalone.then(|| raw.clone()),
                    span: span.clone().filter(|_| standalone),
                    props: props.clone(),
                    ..Default::default()
                });
            }
        }
    }
}

// Skip comments and quoted text as whole tokens. Only consume newlines for
// removal when the statement owns the whole line.
fn ranges(s: &str, start: usize, end: usize) -> Result<Vec<Range<usize>>, String> {
    let mut ranges = vec![];
    let mut pos = start;
    let mut first = start;
    let mut brackets = 0usize;
    let bytes = s.as_bytes();
    while pos < end {
        let b = bytes[pos];
        if b == b'"' {
            pos = quoted_end(bytes, pos + 1, end).ok_or("Unclosed quote")?;
            continue;
        }
        if let Some(after) = comment_end(s, pos, end) {
            if first < pos && brackets == 0 {
                ranges.push(first..pos);
            }
            first = after;
            pos = after;
            continue;
        }
        match b {
            b'[' => brackets += 1,
            b']' => brackets = brackets.saturating_sub(1),
            b'{' | b'}' | b'\n' | b';' if brackets == 0 => {
                let last = statement_end(s, pos, end);
                if b != b'{' && first < last {
                    ranges.push(first..last);
                }
                if matches!(b, b'{' | b'}') {
                    ranges.push(pos..pos + 1);
                }
                first = last.max(pos + 1);
                pos = first;
                continue;
            }
            _ => {}
        }
        pos += 1;
    }
    if first < end {
        ranges.push(first..end);
    }
    Ok(ranges)
}
fn quoted_end(bytes: &[u8], mut i: usize, end: usize) -> Option<usize> {
    while i < end {
        match bytes[i] {
            b'"' => return Some(i + 1),
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
    None
}

fn comment_end(s: &str, pos: usize, end: usize) -> Option<usize> {
    if !matches!(s.as_bytes()[pos], b'/' | b'#') {
        return None;
    }
    let tail = &s[pos..end];
    if tail.starts_with("//") || tail.starts_with('#') {
        return Some(tail.find('\n').map_or(end, |i| pos + i + 1));
    }
    tail.strip_prefix("/*")
        .map(|body| body.find("*/").map_or(end, |i| pos + i + 4))
}

fn statement_end(s: &str, pos: usize, end: usize) -> usize {
    match s.as_bytes()[pos] {
        b';' => {
            let tail = &s[pos + 1..end];
            let next = tail.trim_start_matches([' ', '\t', '\r']);
            if next.starts_with('\n') {
                end - next.len() + 1
            } else {
                pos + 1
            }
        }
        b'\n' => pos + 1,
        _ => pos,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_keep_comments_quotes_and_neighbours_in_compact_dot() {
        let s = "digraph G { a [color=\"#111222\", label=\"a; → }\"]; b; a->b [label=\"keep\"]; // café\r\n}";
        let graph = Graph::parse(Format::Graphviz, s).unwrap();
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.links.len(), 1);
        assert_eq!(graph.nodes[0].name, "a; → }");
        assert_eq!(
            graph.border(s, 0, "#990066"),
            s.replace("#111222", "#990066")
        );
        assert_eq!(
            graph.links[0].props.set_stroke(s, "#123456").unwrap(),
            s.replace("keep\"]", "keep\", color=\"#123456\"]")
        );
        let next = graph.label(s, 0, "مرحبا").unwrap();
        assert_eq!(next, s.replace("a; → }", "مرحبا"));
        assert_eq!(
            graph.label(s, 1, "Move").unwrap(),
            s.replace(" b;", " b [label=\"Move\"];")
        );
        assert_eq!(
            graph.links[0].props.set_label(s, "Send").unwrap(),
            s.replace("keep", "Send")
        );
        assert_eq!(
            replace(s, graph.links[0].line.clone().unwrap(), ""),
            s.replace(" a->b [label=\"keep\"];", "")
        );
        assert!(Graph::parse(Format::Graphviz, "digraph x {}\ndigraph y {}").is_err());
    }

    #[test]
    fn undirected_graphs_and_labelled_d2_preserve_their_link_operators() {
        let s = "graph G {\n a -- b;\n c;\n}";
        let graph = Graph::parse(Format::Graphviz, s).unwrap();
        assert_eq!(graph.links.len(), 1);
        let new = graph.connect(s, 0, 2);
        assert!(new.contains("a -- c;"));
        super::super::super::tests::render(Format::Graphviz, &new);
        let s = "a: Input\nb: Output\na -> b: Receive";
        let graph = Graph::parse(Format::D2, s).unwrap();
        assert_eq!(graph.links[0].label, "Receive");
        let next = graph.reshape(s, 0, "diamond").unwrap();
        let next = Graph::parse(Format::D2, &next)
            .unwrap()
            .reshape(&next, 0, "cylinder")
            .unwrap();
        assert_eq!(next.matches("a.shape").count(), 1);
        super::super::super::tests::render(Format::D2, &next);
    }

    #[test]
    fn moving_explicit_tikz_node_keeps_user_paths_and_other_nodes() {
        let s = include_str!("../../../../../../docs/examples/diagrams/native-tikz.tikz");
        let graph = Graph::parse(Format::Tikz, s).unwrap();
        let next = graph.move_node(s, 1, vec2(34., 68.)).unwrap();
        assert_eq!(next, s.replace("at (3.5,0)", "at (4,-1)"));
        super::super::super::tests::render(Format::Tikz, &next);
    }

    #[test]
    fn fill_writes_only_local_overrides_and_preserves_defaults() {
        let s = r#"digraph G {
  node [style="rounded",shape=box];
  one [label="One"];
  subgraph cluster { node [style="dashed,filled"]; two; }
  three [color="navy"]; three [label="Three"];
  one -> two -> three;
}"#;
        let graph = Graph::parse(Format::Graphviz, s).unwrap();
        assert_eq!(graph.nodes[2].name, "Three");
        assert_eq!(
            graph.fill(s, 1, "#123456").unwrap(),
            s.replace("two;", "two [fillcolor=\"#123456\"];")
        );
        let chain = graph.links[1].props.set_stroke(s, "#ff7755").unwrap();
        assert_eq!(
            chain,
            s.replace("two -> three;", "two -> three [color=\"#ff7755\"];")
        );
        let edited = Graph::parse(Format::Graphviz, &chain).unwrap();
        for link in edited.links {
            assert!(link.line.is_none());
            assert_eq!(Properties::text(&chain, &link.props.stroke), "#ff7755");
        }
        let next = graph.fill(s, 2, "#111222").unwrap();
        assert_eq!(
            next,
            s.replace(
                r#"label="Three""#,
                r##"label="Three", fillcolor="#111222", style="rounded,filled""##
            )
        );
        let again = Graph::parse(Format::Graphviz, &next)
            .unwrap()
            .fill(&next, 2, "#112233")
            .unwrap();
        assert_eq!(again, next.replace("#111222", "#112233"));
        super::super::super::tests::render(Format::Graphviz, &again);
    }

    #[test]
    fn preserves_the_direction_spelling_and_untouched_statements() {
        for (f, s) in [
            (Format::D2, "direction: left\na -> b"),
            (Format::Graphviz, "digraph { rankdir=\"RL\"; a -> b; }"),
        ] {
            let g = Graph::parse(f, s).unwrap();
            assert_eq!(g.flow, Direction::Left);
            for flow in Direction::ALL {
                let next = g.redirect(s, flow).unwrap();
                let parsed = Graph::parse(f, &next).unwrap();
                assert_eq!(parsed.flow, flow);
                assert_eq!(parsed.redirect(&next, Direction::Left).unwrap(), s);
            }
        }
    }
}
