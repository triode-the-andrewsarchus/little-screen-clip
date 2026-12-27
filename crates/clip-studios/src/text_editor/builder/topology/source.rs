//! Match only Merman's complete semantic facts to editable source tokens.
//! All references, including align directives and forward references, use
//! the resolved identifiers. Display strings never participate in renames.
use super::*;
use clip_diagrams::diagram::mermaid_source::families::architecture::ArchitectureEdgeModel;
use std::collections::HashMap;

const UNSAFE: &str = "Use Source for architecture statements without unambiguous field spans.";
const MISMATCH: &str =
    "Architecture source and renderer model disagree. Check the declarations in Source.";

struct Fact {
    tag: String,
    span: Span,
}

impl Fact {
    fn checked(s: &str, tag: Option<String>, span: Span) -> Result<Option<Self>, String> {
        let tag = tag.ok_or(UNSAFE)?;
        if tag == "architecture title" || tag.starts_with("architecture accessibility") {
            return Ok(None);
        }
        if span.is_empty() || s.get(span.clone()).is_none() {
            return Err(UNSAFE.into());
        }
        Ok(Some(Self { tag, span }))
    }
}

struct Record<'a> {
    line: Span,
    fields: &'a [Fact],
}

impl Record<'_> {
    fn span(&self, suffix: &str) -> Option<Span> {
        self.fields
            .iter()
            .find(|f| f.tag.ends_with(suffix))
            .map(|f| f.span.clone())
    }

    fn link(&self, s: &str, net: &Network, data: &ArchitectureEdgeModel) -> Result<Link, String> {
        let ids = [
            self.fields[0].span.clone(),
            self.fields.last().ok_or(UNSAFE)?.span.clone(),
        ];
        let sides = [
            self.span(" lhs direction").ok_or(UNSAFE)?,
            self.span(" rhs direction").ok_or(UNSAFE)?,
        ];
        let ends = [
            net.resolve(s, &ids[0], &data.lhs_id, data.lhs_dir)?,
            net.resolve(s, &ids[1], &data.rhs_id, data.rhs_dir)?,
        ];
        let arrows = [data.lhs_into == Some(true), data.rhs_into == Some(true)];
        let boundary = [data.lhs_group == Some(true), data.rhs_group == Some(true)];
        let flags = [
            modifier(s, ids[0].end, sides[0].start, boundary[0])?,
            modifier(s, ids[1].end, self.line.end, boundary[1])?,
        ];
        let statement = self.statement(s, flags[1].end)?;
        let stroke = trimmed(s, sides[0].end..sides[1].start);
        let title = self.span(" title");
        if title.is_some() != data.title.is_some() {
            return Err(UNSAFE.into());
        }
        let connection = Connection {
            ends,
            arrows,
            boundary,
            title: data.title.clone().unwrap_or_default(),
        };
        Ok(Link {
            connection,
            statement,
            ids,
            sides,
            flags,
            stroke,
            title,
        })
    }

    fn statement(&self, s: &str, end: usize) -> Result<Statement, String> {
        let line = self.line.clone();
        let tail = s.get(end..line.end).ok_or(UNSAFE)?.trim();
        let remove = if tail.is_empty() {
            line.clone()
        } else if tail.starts_with("%%") {
            trimmed(s, line.clone()).start..end
        } else {
            return Err(UNSAFE.into());
        };
        Ok(Statement { line, remove })
    }

    fn declaration(&self, s: &str) -> Result<Declaration, String> {
        let id = self.fields[0].span.clone();
        let badge = self.span(" icon").or_else(|| self.span(" icon text"));
        let title = self.span(" title");
        let parent = self.span(" parent");
        let end = parent
            .as_ref()
            .or(title.as_ref())
            .or(badge.as_ref())
            .unwrap_or(&id)
            .end;
        Ok(Declaration {
            statement: self.statement(s, end)?,
            id,
            badge,
            title,
            parent,
        })
    }
}

// Merman reports service, port and label tokens. The optional {group}
// modifiers are flags in the model, immediately following the endpoint IDs.
fn modifier(s: &str, after: usize, limit: usize, present: bool) -> Result<Span, String> {
    if !present {
        return Ok(after..after);
    }
    let flag = trimmed(s, after..limit).start;
    if !s[flag..limit].starts_with("{group}") {
        return Err(MISMATCH.into());
    }
    Ok(flag..flag + 7)
}

impl Declaration {
    fn resolve_owner(
        &self,
        s: &str,
        model: &ArchitectureDiagramModel,
        owner: Option<&str>,
    ) -> Result<Option<usize>, String> {
        if self.parent.as_ref().map(|r| &s[r.clone()]) != owner {
            return Err(MISMATCH.into());
        }
        owner
            .map(|id| {
                model
                    .groups
                    .iter()
                    .position(|g| g.id == id)
                    .ok_or_else(|| MISMATCH.to_string())
            })
            .transpose()
    }
}

impl Network {
    pub(super) fn read(s: &str) -> Result<(drawing::Title, Self), String> {
        let (model, facts) = little_clip_core::diagram::mermaid::capture(s, "architecture")?;
        let Model::Architecture(model) = model else {
            return Err(MISMATCH.into());
        };
        if model.nodes.len() + model.groups.len() > MAX_PARTS
            || model.edges.len() > MAX_LINKS
            || facts.symbols.len() > 4096
        {
            return Err(
                "Use Source for diagrams with over 64 elements, 128 links or 4096 fields.".into(),
            );
        }

        let mut fields = facts
            .symbols
            .into_iter()
            .filter_map(|sym| {
                Fact::checked(s, sym.detail, sym.span.start..sym.span.end).transpose()
            })
            .collect::<Result<Vec<_>, _>>()?;
        fields.sort_by_key(|f| f.span.start);
        let mut index = Index::collect(s, &fields)?;
        let mut net = index.assemble(s, &model)?;
        net.resolve_edges(s, &index.edges, &model)?;
        net.resolve_hints(&model)?;
        Ok((drawing::Title::read(s, model.title), net))
    }
}

#[derive(Default)]
struct Index<'a> {
    declarations: HashMap<&'a str, Declaration>,
    refs: HashMap<&'a str, Vec<Span>>,
    edges: Vec<Record<'a>>,
    indent: Option<&'a str>,
}

impl<'a> Index<'a> {
    fn collect(s: &'a str, fields: &'a [Fact]) -> Result<Self, String> {
        let mut index = Self::default();
        let mut remaining = fields;
        for (_, _, line) in statements(s) {
            let (here, rest) =
                remaining.split_at(remaining.partition_point(|f| f.span.start < line.end));
            remaining = rest;
            if !here.is_empty() {
                index.push(s, Record { line, fields: here })?;
            }
        }
        Ok(index)
    }

    fn push(&mut self, s: &'a str, row: Record<'a>) -> Result<(), String> {
        let mut end = row.line.start;
        for field in row.fields {
            if field.span.start < end || field.span.end > row.line.end {
                return Err(UNSAFE.into());
            }
            end = field.span.end;
            if field.tag.ends_with(" parent")
                || matches!(
                    field.tag.as_str(),
                    "architecture edge endpoint" | "architecture alignment member"
                )
            {
                self.refs
                    .entry(&s[field.span.clone()])
                    .or_default()
                    .push(field.span.clone());
            }
        }
        match row.fields[0].tag.as_str() {
            "architecture service" | "architecture group" | "architecture junction" => {
                self.indent
                    .get_or_insert(&s[row.line.start..trimmed(s, row.line.clone()).start]);
                let decl = row.declaration(s)?;
                if self
                    .declarations
                    .insert(&s[decl.id.clone()], decl)
                    .is_some()
                {
                    return Err(MISMATCH.into());
                }
            }
            "architecture edge endpoint" => self.edges.push(row),
            "architecture alignment direction" => {}
            _ => return Err(UNSAFE.into()),
        }
        Ok(())
    }

    fn assemble(&mut self, s: &str, model: &ArchitectureDiagramModel) -> Result<Network, String> {
        let mut nodes = Vec::new();
        let groups = model
            .groups
            .iter()
            .map(|g| (Kind::Group, &g.id, &g.icon, None, &g.title, &g.in_group));
        let items = model.nodes.iter().map(|n| {
            let kind = if n.node_type == ArchitectureNodeKind::Service {
                Kind::Service
            } else {
                Kind::Junction
            };
            (
                kind,
                &n.id,
                &n.icon,
                n.icon_text.as_ref(),
                &n.title,
                &n.in_group,
            )
        });
        for (kind, id, icon, lettering, title, owner) in groups.chain(items) {
            let decl = self.declarations.remove(id.as_str()).ok_or(MISMATCH)?;
            let parent = decl.resolve_owner(s, model, owner.as_deref())?;
            let name = lettering.or(icon.as_ref());
            if decl.badge.is_some() != name.is_some() || decl.title.is_some() != title.is_some() {
                return Err(UNSAFE.into());
            }
            let badge = Badge {
                name: name.cloned().unwrap_or_default(),
                text: lettering.is_some(),
            };
            let part = Part {
                kind,
                id: id.clone(),
                badge,
                title: title.clone().unwrap_or_default(),
                parent,
            };
            let refs = self.refs.remove(id.as_str()).unwrap_or_default();
            nodes.push(Node {
                part,
                decl,
                refs,
                sockets: Default::default(),
            });
        }
        if !self.declarations.is_empty()
            || !self.refs.is_empty()
            || model.edges.len() != self.edges.len()
        {
            return Err(MISMATCH.into());
        }
        let net = Network {
            nodes,
            links: Vec::new(),
            align: Vec::new(),
            indent: self.indent.unwrap_or("    ").into(),
        };
        if net
            .nodes
            .iter()
            .enumerate()
            .any(|(i, n)| net.inside(n.part.parent, i))
        {
            return Err("Remove the cycle in group membership in Source.".into());
        }
        Ok(net)
    }
}

impl Network {
    fn resolve_hints(&mut self, model: &ArchitectureDiagramModel) -> Result<(), String> {
        for hint in &model.layout_hints {
            let side = if hint.direction.as_str() == "row" {
                Side::Right
            } else {
                Side::Bottom
            };
            for ids in hint.members.windows(2) {
                let from = self.find(&ids[0]).ok_or(UNSAFE)?;
                let to = self.find(&ids[1]).ok_or(UNSAFE)?;
                self.align.push([
                    Socket { node: from, side },
                    Socket {
                        node: to,
                        side: side.opposite(),
                    },
                ]);
            }
        }
        Ok(())
    }

    fn resolve_edges(
        &mut self,
        s: &str,
        rows: &[Record<'_>],
        model: &ArchitectureDiagramModel,
    ) -> Result<(), String> {
        for (i, (row, data)) in rows.iter().zip(&model.edges).enumerate() {
            let link = row.link(s, self, data)?;
            for pin in link.connection.ends {
                self.nodes[pin.node].sockets[pin.side as usize].push(i);
            }
            self.links.push(link);
        }
        Ok(())
    }
    fn resolve(&self, s: &str, span: &Span, id: &str, code: char) -> Result<Socket, String> {
        if &s[span.clone()] != id {
            return Err(MISMATCH.into());
        }
        let node = self.find(id).ok_or(MISMATCH)?;
        let side = SIDES
            .into_iter()
            .find(|side| side.code() == code)
            .ok_or(MISMATCH)?;
        Ok(Socket { node, side })
    }
}
