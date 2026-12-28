//! Layout-free source indexing. Edges materialize in statement order after
//! parsing all their endpoints, just like graphviz-pure's endedge.
use super::*;
use tokens::{Kind, Tokens};

struct Index<'a> {
    s: &'a str,
    tokens: Tokens<'a>,
    g: Graph,
    editor: Editor,
}

pub(in super::super) fn parse(s: &str) -> Result<Graph, String> {
    let mut tokens = Tokens::scan(s)?;
    let strict = tokens.eat(Kind::Strict);
    let mut g = Graph::blank(Format::Graphviz, false, 0);
    g.directed = tokens.eat(Kind::Digraph);
    if !g.directed {
        tokens.need(Kind::Graph)?;
    }
    let mut index = Index {
        s,
        tokens,
        g,
        editor: Editor {
            strict,
            ..Editor::default()
        },
    };
    index.block(0, 0)?;
    if *index.tokens.peek() != Kind::Eof {
        return Err("Open a single diagram to edit it on the canvas.".into());
    }
    let Index {
        mut g, mut editor, ..
    } = index;
    let root = &editor.scopes[0];
    g.end = root.close;
    g.flow = Direction::parse(root.graph.read(s, "rankdir"));
    g.direction = root.graph.other.get("rankdir").map(|r| body(s, r));
    editor.finish(s, &mut g)?;
    g.dot = Some(Box::new(editor));
    Ok(g)
}

struct Set {
    points: Vec<Endpoint>,
    group: Option<usize>,
}

impl Index<'_> {
    fn block(&mut self, parent: usize, depth: usize) -> Result<usize, String> {
        if depth > 16 || self.editor.scopes.len() == 128 {
            return Err("Design supports 16 levels and 127 subgraphs.".into());
        }
        let start = self.tokens.start();
        let named = depth == 0 || self.tokens.eat(Kind::Subgraph);
        let mut scope = Scope {
            parent,
            ..Default::default()
        };
        if named && *self.tokens.peek() != Kind::LBrace {
            scope.name = self.tokens.atom()?.1;
        }
        self.tokens.need(Kind::LBrace)?;
        if depth != 0 {
            let outer = &self.editor.scopes[parent];
            scope.node = outer.node.clone();
            scope.edge = outer.edge.clone();
        }
        let i = self.editor.scopes.len();
        self.editor.scopes.push(scope);
        while *self.tokens.peek() != Kind::RBrace {
            self.statement(i, depth)?;
            self.tokens.eat(Kind::Semi);
        }
        let scope = &mut self.editor.scopes[i];
        scope.close = self.tokens.start();
        self.tokens.need(Kind::RBrace)?;
        scope.span = start..self.tokens.end;
        scope.members.sort_unstable();
        scope.members.dedup();
        Ok(i)
    }

    fn statement(&mut self, scope: usize, depth: usize) -> Result<(), String> {
        let default = match self.tokens.peek() {
            Kind::Graph | Kind::Node | Kind::Edge => self.tokens.peek().clone(),
            _ => return self.compound(scope, depth),
        };
        self.tokens.eat(default.clone());
        if *self.tokens.peek() != Kind::LBracket {
            return Err("Check the graph, node or edge default attributes.".into());
        }
        let attrs = self.attrs()?;
        let group = &mut self.editor.scopes[scope];
        let base = match default {
            Kind::Node => &mut group.node,
            Kind::Edge => &mut group.edge,
            _ => &mut group.graph,
        };
        *base = attrs.over(base);
        Ok(())
    }

    fn value(&mut self, key: &str) -> Result<Span, String> {
        self.tokens.need(Kind::Equals)?;
        if matches!(key, "id" | "layer" | "layers" | "layerselect" | "packmode") {
            self.editor.custom_ids = true;
        }
        let span = self.tokens.atom()?.0;
        if key == "label" && span.len() > 16 * 1024 {
            return Err("Use Source for labels over 16 KiB.".into());
        }
        Ok(span)
    }

    fn attrs(&mut self) -> Result<Attrs, String> {
        let mut attrs = Attrs::default();
        attrs.props.append = Some(self.tokens.end);
        while self.tokens.eat(Kind::LBracket) {
            attrs.props.brackets = true;
            while *self.tokens.peek() != Kind::RBracket {
                let (_, key) = self.tokens.atom()?;
                attrs.put(&key, self.value(&key)?);
                if !self.tokens.eat(Kind::Comma) {
                    self.tokens.eat(Kind::Semi);
                }
            }
            attrs.props.append = Some(self.tokens.start());
            self.tokens.need(Kind::RBracket)?;
        }
        Ok(attrs)
    }

    fn compound(&mut self, scope: usize, depth: usize) -> Result<(), String> {
        let start = self.tokens.start();
        let mut sets = Vec::new();
        loop {
            let set = if matches!(self.tokens.peek(), Kind::LBrace | Kind::Subgraph) {
                self.subgraph(scope, depth)?
            } else {
                let atom = self.tokens.atom()?;
                if sets.is_empty() && *self.tokens.peek() == Kind::Equals {
                    let value = self.value(&atom.1)?;
                    self.editor.scopes[scope].graph.put(&atom.1, value);
                    return Ok(());
                }
                self.nodes(scope, atom)?
            };
            sets.push(set);
            let operator = if self.g.directed {
                Kind::Arrow
            } else {
                Kind::DashDash
            };
            if !self.tokens.eat(operator) {
                break;
            }
        }
        let attrs = self.attrs()?;
        let line = statement(
            self.s,
            start,
            self.tokens.end,
            self.tokens.peek() == &Kind::Semi,
            self.tokens.start(),
        );
        if sets.len() == 1 {
            if sets[0].group.is_none() {
                self.declare(scope, &sets[0].points, attrs, line);
            }
            Ok(())
        } else {
            self.edges(scope, sets, attrs, line)
        }
    }

    fn subgraph(&mut self, scope: usize, depth: usize) -> Result<Set, String> {
        let child = self.block(scope, depth + 1)?;
        let nodes = self.editor.scopes[child].members.clone();
        self.editor.scopes[scope].members.extend(&nodes);
        let points = nodes
            .into_iter()
            .map(|node| Endpoint {
                node,
                ..Default::default()
            })
            .collect();
        Ok(Set {
            points,
            group: Some(child),
        })
    }

    fn nodes(&mut self, scope: usize, mut atom: (Span, String)) -> Result<Set, String> {
        let mut points = vec![];
        loop {
            let node = self.node(scope, &atom)?;
            let mut port = String::new();
            if self.tokens.eat(Kind::Colon) {
                port = self.tokens.atom()?.1;
                if self.tokens.eat(Kind::Colon) {
                    port.push(':');
                    port.push_str(&self.tokens.atom()?.1);
                }
            }
            if port.len() > 512 {
                return Err("Use Source for ports over 512 bytes.".into());
            }
            points.push(Endpoint {
                node,
                span: atom.0.start..self.tokens.end,
                suffix: port,
                name_len: atom.0.len(),
            });
            if !self.tokens.eat(Kind::Comma) {
                break;
            }
            atom = self.tokens.atom()?;
        }
        Ok(Set {
            points,
            group: None,
        })
    }

    fn node(&mut self, scope: usize, (span, key): &(Span, String)) -> Result<usize, String> {
        if key.len() > 512 || self.s[span.clone()].starts_with('<') {
            return Err("Use Source for HTML node IDs or IDs longer than 512 bytes.".into());
        }
        let i = if let Some(i) = self.g.nodes.iter().position(|n| n.key == *key) {
            i
        } else {
            let i = self.g.nodes.len();
            self.g.nodes.push(Node {
                id: self.s[span.clone()].into(),
                key: key.clone(),
                inherited: self.editor.scopes[scope].node.props.clone(),
                ..Default::default()
            });
            self.g.enforce_limits()?;
            self.editor.places.push(Place {
                first: span.clone(),
                ..Default::default()
            });
            i
        };
        self.editor.scopes[scope].members.push(i);
        Ok(i)
    }

    fn declare(&mut self, scope: usize, points: &[Endpoint], attrs: Attrs, line: Span) {
        for point in points {
            let place = &mut self.editor.places[point.node];
            let node = &mut self.g.nodes[point.node];
            if points.len() == 1 {
                place.declarations.push((scope, line.clone()));
                node.line = Some(line.clone());
            } else {
                place.shared = true;
                place.references.push(scope);
            }
            node.props = attrs.props.clone().inherit(&node.props);
        }
    }

    fn edges(
        &mut self,
        scope: usize,
        sets: Vec<Set>,
        attrs: Attrs,
        line: Span,
    ) -> Result<(), String> {
        let chain = sets
            .iter()
            .all(|set| set.group.is_none() && set.points.len() == 1);
        let mut ids = vec![];
        for set in &sets {
            if let Some(child) = set.group {
                let area = self.editor.scopes[child].span.clone();
                for scope in &mut self.editor.scopes[child..] {
                    if area.contains(&scope.span.start) {
                        scope.compound = true;
                    }
                }
            }
            for p in &set.points {
                self.editor.places[p.node].references.push(scope);
                if chain {
                    ids.push(p.span.clone());
                }
            }
        }
        let first = self.g.links.len();
        let style = attrs.clone().over(&self.editor.scopes[scope].edge);
        for pair in sets.windows(2) {
            for a in &pair[0].points {
                for b in &pair[1].points {
                    self.edge(
                        [a.clone(), b.clone()],
                        &attrs,
                        &line,
                        chain && sets.len() == 2,
                    )?;
                }
            }
        }
        self.editor.statements.push(Statement {
            attrs,
            style,
            count: self.g.links.len() - first,
            chain: ids,
            scope,
        });
        Ok(())
    }

    fn edge(
        &mut self,
        ends: [Endpoint; 2],
        attrs: &Attrs,
        line: &Span,
        single: bool,
    ) -> Result<(), String> {
        let [from, to] = ends.each_ref().map(|p| p.node);
        if self.editor.strict
            && self.g.links.iter().any(|e| {
                (from == e.from && to == e.to) || (!self.g.directed && from == e.to && to == e.from)
            })
        {
            return Err("Edit repeated edges in a strict graph in Source.".into());
        }
        if attrs.other.contains_key("key") {
            return Err("Edit named edge keys in Source.".into());
        }
        self.g.links.push(Link {
            from,
            to,
            range: line.clone(),
            line: single.then(|| line.clone()),
            span: attrs
                .props
                .label
                .as_ref()
                .filter(|_| single)
                .map(|r| body(self.s, r)),
            props: attrs.props.clone(),
            ..Default::default()
        });
        self.g.enforce_limits()?;
        self.editor.segments.push(Segment {
            statement: self.editor.statements.len(),
            ends,
        });
        Ok(())
    }
}

// Remove a whole line only if no sibling or comment shares it.
fn statement(s: &str, from: usize, end: usize, semi: bool, next: usize) -> Span {
    let before = s[..from].trim_end_matches([' ', '\t']).len();
    let last = if semi && s[end..next].trim().is_empty() {
        next + 1
    } else {
        end
    };
    let tail = s[last..].trim_start_matches([' ', '\t', '\r']);
    let start = if s[..before].ends_with('\n') && !tail.starts_with('\n') {
        from
    } else {
        before
    };
    let stop = if s[..before].ends_with('\n') && tail.starts_with('\n') {
        s.len() - tail.len() + 1
    } else {
        last
    };
    start..stop
}
