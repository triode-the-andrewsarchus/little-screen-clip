//! Ordered walk of the bundled SeqDiag grammar. Forward arrows enter a
//! statement in source order, reverse arrows leave it in reverse order.
use super::*;
use blocks::{Document, Entry, content, value};

struct Index<'a> {
    s: &'a str,
    doc: &'a Document,
    graph: Graph,
}

/// Implicit SeqDiag activations depend on the actual endpoints. Retain
/// their origins so moving a grip can preview a whole activation stack.
pub(super) enum Trigger {
    FirstSender {
        reversed: bool,
    },
    Declared(usize),
    Message {
        index: usize,
        row: usize,
        closing: bool,
    },
}

impl Trigger {
    pub(super) fn resolve(
        &self,
        graph: &Graph,
        column: Option<usize>,
    ) -> Option<(usize, usize, bool)> {
        match *self {
            Self::FirstSender { reversed } => {
                let ends = graph.preview_ends(0, column);
                Some((0, ends[usize::from(reversed)], true))
            }
            Self::Declared(node) => Some((0, node, true)),
            Self::Message {
                index,
                row,
                closing,
            } => {
                let [from, to] = graph.preview_ends(index, column);
                if from == to && graph.lanes.messages[index].mate.is_none() {
                    None
                } else if closing {
                    Some((row + 1, from, false))
                } else {
                    Some((row, to, true))
                }
            }
        }
    }
}

type Sent = (Link, Message, bool);

pub(in crate::text_editor::builder::graph) fn parse(s: &str) -> Result<Graph, String> {
    let doc = Document::read(s)?;
    let mut index = Index {
        graph: Graph::blank(Format::Seqdiag, true, doc.sections[0].body.end),
        s,
        doc: &doc,
    };
    index.visit(0)?;
    let mut g = index.graph;
    if let Some(first) = g.links.first() {
        let reversed = first
            .operator
            .as_ref()
            .is_some_and(|r| s[r.clone()].starts_with('<'));
        g.lanes
            .triggers
            .insert(0, Trigger::FirstSender { reversed });
    }
    if doc
        .property(s, 0, "activation")
        .is_some_and(|r| matches!(value(s, r), "none" | "off" | "false"))
    {
        g.lanes.triggers.clear();
    }
    g.finish_timeline(vec![]);
    g.lanes.index = Some(doc);
    Ok(g)
}

impl Index<'_> {
    fn visit(&mut self, owner: usize) -> Result<(), String> {
        let entries = self
            .doc
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.owner == owner)
            .map(|(i, e)| (e.span.start, i, false));
        let sections = self
            .doc
            .sections
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, sec)| sec.parent == owner)
            .map(|(i, sec)| (sec.heading.span.start, i, true));
        let mut items: Vec<_> = entries.chain(sections).collect();
        items.sort_by_key(|item| item.0);
        for (_, i, nested) in items {
            if nested {
                self.section(i)?;
            } else {
                self.entry(&self.doc.entries[i])?;
            }
            self.graph.enforce_limits()?;
            if self.graph.lanes.events.len() > 512 {
                return Err("Design view fits 512 timeline rows.".into());
            }
        }
        Ok(())
    }

    fn section(&mut self, i: usize) -> Result<(), String> {
        let sec = &self.doc.sections[i];
        let header = &sec.heading;
        let label = self
            .doc
            .property(self.s, i, "label")
            .or_else(|| header.terms.get(1).cloned());
        let text = label.as_ref().map_or("", |r| value(self.s, r.clone()));
        match header.term(self.s, 0) {
            Some("group") => {
                let title = if text.is_empty() { "Group" } else { text };
                self.graph.lanes.teams.push(Team {
                    section: i,
                    name: title.into(),
                    color: self.doc.property(self.s, i, "color"),
                    members: vec![],
                });
                self.visit(i)?;
            }
            Some(kind @ ("loop" | "alt")) => {
                self.graph.lanes.band(Band {
                    kind: BandKind::Begin,
                    title: format!("{kind}   {text}"),
                    body: label.map(|r| content(self.s, r)),
                    range: header.span.clone(),
                    line: None,
                });
                self.visit(i)?;
                self.graph.lanes.band(Band {
                    kind: BandKind::End,
                    title: kind.to_owned(),
                    body: None,
                    range: sec.body.end..sec.body.end + 1,
                    line: None,
                });
            }
            _ => self.chain(header, Some(i))?,
        }
        Ok(())
    }

    fn entry(&mut self, e: &Entry) -> Result<(), String> {
        let Some(word) = e.term(self.s, 0) else {
            return Ok(());
        };
        if e.assignment(self.s).is_some() || word == "class" {
            return Ok(());
        }
        if word == "plugin" {
            return Err("Plugins are disabled in local previews.".to_owned());
        }
        if word.len() >= 6 && (word.starts_with("===") || word.starts_with("...")) {
            let body = trimmed(self.s, e.span.start + 3..e.span.end - 3);
            self.graph.lanes.band(Band {
                kind: BandKind::Divider,
                title: self.s[body.clone()].into(),
                range: e.span.clone(),
                body: Some(body),
                line: Some(e.removable(self.s)),
            });
        } else if e.terms.len() == 1 || e.term(self.s, 1) == Some(",") {
            self.declare(e)?;
        } else {
            self.chain(e, None)?;
        }
        Ok(())
    }

    fn participant(&mut self, r: Range<usize>) -> Result<usize, String> {
        let raw = &self.s[r.clone()];
        let key = block::literal(raw);
        let i = self
            .graph
            .nodes
            .iter()
            .position(|node| node.key == key)
            .unwrap_or_else(|| self.graph.index(raw));
        self.graph.nodes[i].key = key;
        self.graph.enforce_limits()?;
        let node = &mut self.graph.nodes[i];
        if node.span.is_none() {
            node.name.clone_from(&node.key);
        }
        Ok(i)
    }

    fn declare(&mut self, e: &Entry) -> Result<(), String> {
        let group = self.doc.sections[e.owner].heading.term(self.s, 0) == Some("group");
        let style = block::properties(self.s, e, false);
        let active = flag(self.s, e, "activated");
        for r in e.terms.iter().step_by(2) {
            let i = self.participant(r.clone())?;
            block::declaration(
                self.s,
                &mut self.graph.nodes[i],
                e,
                style.clone(),
                e.terms.len() > 1,
            );
            if group && let Some(team) = self.graph.lanes.teams.last_mut() {
                team.members.push(i);
            }
            if active {
                self.graph.lanes.triggers.push(Trigger::Declared(i));
            }
        }
        Ok(())
    }

    fn chain(&mut self, e: &Entry, section: Option<usize>) -> Result<(), String> {
        if e.terms.len() < 3 || e.terms.len().is_multiple_of(2) {
            return Err("Check both ends of this message.".into());
        }
        let mut pending = vec![];
        let mut from = self.participant(e.terms[0].clone())?;
        for pos in (1..e.terms.len()).step_by(2) {
            let token = &self.s[e.terms[pos].clone()];
            if !matches!(
                token,
                "->" | "->>" | "-->" | "-->>" | "<-" | "<<-" | "<--" | "<<--" | "=>"
            ) {
                return Err("Use Source to edit this SeqDiag statement.".into());
            }
            let to = self.participant(e.terms[pos + 1].clone())?;
            let arrow = ArrowPart {
                entry: e,
                pos,
                from,
                to,
                scoped: section.is_some(),
            };
            let call = (token == "=>").then_some(self.graph.links.len());
            if !token.starts_with('<') {
                self.send(arrow.build(self.s, false));
            }
            if token.starts_with('<') || token == "=>" {
                let mut reply = arrow.build(self.s, true);
                reply.1.mate = call;
                pending.push(reply);
            }
            if self.graph.links.len() + pending.len() > 256 {
                return Err("Design view fits 256 messages.".into());
            }
            from = to;
        }
        if let Some(k) = section {
            self.visit(k)?;
        }
        for message in pending.into_iter().rev() {
            self.send(message);
        }
        Ok(())
    }

    fn send(&mut self, (edge, message, active): Sent) {
        let lanes = &mut self.graph.lanes;
        let row = lanes.events.len();
        if let Some(call) = message.mate {
            lanes.messages[call].mate = Some(lanes.messages.len());
        }
        if active {
            let back = message.kind == Delivery::Return
                || edge
                    .operator
                    .as_ref()
                    .is_some_and(|r| self.s[r.clone()].starts_with('<'));
            lanes.triggers.push(Trigger::Message {
                index: lanes.messages.len(),
                row,
                closing: back,
            });
        }
        self.graph.links.push(edge);
        lanes.message(message);
    }
}

struct ArrowPart<'a> {
    entry: &'a Entry,
    pos: usize,
    from: usize,
    to: usize,
    scoped: bool,
}

impl ArrowPart<'_> {
    fn build(&self, s: &str, reverse: bool) -> Sent {
        let e = self.entry;
        let op = e.terms[self.pos].clone();
        let token = &s[op.clone()];
        let paired = token == "=>";
        let grouped = self.scoped || e.terms.len() > 3;
        let mut props = block::properties(s, e, true);
        let returning = paired && reverse;
        if returning {
            props.label = e.option(s, "return");
        }
        let span = props.label.clone().map(|r| content(s, r));
        let label = span.as_ref().map_or("", |r| &s[r.clone()]).to_owned();
        let mut ends = [e.terms[self.pos - 1].clone(), e.terms[self.pos + 1].clone()];
        let (from, to) = if reverse {
            ends.swap(0, 1);
            (self.to, self.from)
        } else {
            (self.from, self.to)
        };
        let reply = returning || token.contains("--") || props.dashed(s);
        let kind = match (returning, paired, grouped) {
            (true, ..) => Delivery::Return,
            (_, true, _) => Delivery::Call,
            (_, _, true) => Delivery::Grouped,
            _ => Delivery::Plain,
        };
        let edge = Link {
            from,
            to,
            range: e.span.clone(),
            props,
            reply,
            label,
            span,
            operator: Some(op),
            line: (kind == Delivery::Plain && block::clean(e, s)).then(|| e.removable(s)),
            ..Default::default()
        };
        let message = Message {
            ends: (!grouped).then_some(ends),
            mate: None,
            kind,
            asynchronous: token.contains(">>") || token.contains("<<"),
            note: (!returning)
                .then(|| e.option(s, "note").or_else(|| e.option(s, "rightnote")))
                .flatten(),
        };
        let active = !flag(s, e, "failed") && !flag(s, e, "noactivate");
        (edge, message, active)
    }
}
fn flag(s: &str, e: &Entry, name: &str) -> bool {
    e.options
        .iter()
        .enumerate()
        .any(|(i, r)| (i == 0 || &s[e.options[i - 1].clone()] == ",") && &s[r.clone()] == name)
}
