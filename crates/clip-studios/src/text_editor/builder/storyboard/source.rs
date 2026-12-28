use super::*;
use clip_diagrams::diagram::mermaid_source::families::{
    journey::JourneyTask, kanban::KanbanNodeModel,
};

struct Symbol {
    detail: String,
    label: Range<usize>,
    span: Range<usize>,
}
impl Symbol {
    fn matches(&self, key: &str) -> bool {
        self.detail
            .split_once(' ')
            .is_some_and(|(_, what)| what == key)
    }
    fn within(&self, span: &Range<usize>) -> bool {
        span.start <= self.label.start && self.label.end <= span.end
    }
}

impl Label {
    fn read(s: &str, span: Range<usize>) -> Self {
        let span = trimmed(s, span);
        Self {
            text: s[span.clone()].into(),
            span,
        }
    }
}

impl Heading {
    fn read(s: &str, symbol: &Symbol) -> Result<Self, String> {
        let line = drawing::entry_line(s, symbol.span.clone())
            .ok_or("Use one line for each section or task.")?;
        let indent = &s[line.clone()];
        Ok(Self {
            label: Label::read(s, symbol.label.clone()),
            implicit_id: false,
            indent: indent[..indent.len() - indent.trim_start().len()].into(),
            line,
        })
    }
    fn kanban(s: &str, node: &KanbanNodeModel, facts: &[Symbol]) -> Result<Self, String> {
        // Model spans may be measured after newline normalization. Editor
        // symbols always refer to the original bytes, including CRLF.
        let id = facts
            .iter()
            .find(|f| (f.matches("item") || f.matches("section")) && s[f.label.clone()] == node.id)
            .ok_or("Cannot locate this Kanban ID.")?;
        let mut head = Self::read(s, id)?;
        let label = facts
            .iter()
            .find(|f| f.matches("label") && f.within(&head.line));
        if let Some(source) = label {
            head.label = Label::read(s, source.label.clone());
        }
        head.implicit_id = label.is_none();
        if node.label != head.label.text || head.label.text.contains('\n') {
            return Err("Use Source for a multi-line or formatted Kanban label.".into());
        }
        Ok(head)
    }
}

impl Metadata {
    fn read(
        s: &str,
        node: &KanbanNodeModel,
        head: &Heading,
        facts: &[Symbol],
    ) -> Result<Self, String> {
        let end = head.line.start + s[head.line.clone()].trim_end().len();
        let tail = &s[head.label.span.end..end];
        let start = tail.find("@{").map_or(end, |i| head.label.span.end + i);
        let suffix = &s[start..end];
        let has_braces = !suffix.is_empty();
        if has_braces != node.metadata.is_some() || has_braces && !suffix.ends_with('}') {
            return Err("Keep each card and its metadata on the same line.".into());
        }
        let mut fields = [None, None, None];
        for fact in facts.iter().filter(|f| f.within(&head.line)) {
            let Some(prop) = fact.detail.strip_prefix("kanban metadata ") else {
                continue;
            };
            if let Some(i) = PROPS.iter().position(|&v| v == prop)
                && fields[i].replace(fact.label.clone()).is_some()
            {
                return Err("Use a single value for each card property.".into());
            }
        }
        let append = if has_braces {
            start + suffix[..suffix.len() - 1].trim_end().len()
        } else {
            start
        };
        Ok(Self {
            assigned: node.assigned.clone().unwrap_or_default(),
            priority: node.priority.clone().unwrap_or_default(),
            ticket: node.ticket.clone().unwrap_or_default(),
            fields,
            append,
            has_braces,
        })
    }
}

impl Feeling {
    fn read(s: &str, head: &Heading, task: JourneyTask, facts: &[Symbol]) -> Result<Self, String> {
        let in_line = |key: &str| {
            facts
                .iter()
                .find(|f| f.matches(key) && f.within(&head.line))
                .map(|f| f.label.clone())
        };
        let number = in_line("score").ok_or("Give each journey task a score.")?;
        let score = s[number.clone()]
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|v| *v <= 5 && f64::from(*v) == task.score)
            .ok_or("The journey canvas uses whole scores from 0 to 5.")?;
        // An absent people field belongs beside the score. The end of
        // the physical line may already be inside a Mermaid comment.
        let after_colon = s[number.end..head.line.end].trim_start().strip_prefix(':');
        let has_colon = after_colon.is_some();
        let insert = after_colon.map_or(number.end, |tail| head.line.end - tail.len());
        let people = in_line("people").unwrap_or(insert..insert);
        let actors = task.people.into_iter().filter(|n| !n.is_empty()).collect();
        Ok(Self {
            score,
            number,
            actors,
            people,
            has_colon,
        })
    }
}

fn events(
    s: &str,
    head: &mut Heading,
    values: &[String],
    facts: &mut impl Iterator<Item = Range<usize>>,
) -> Result<Vec<Label>, String> {
    let mut list = Vec::new();
    for value in values {
        let span = facts.next().ok_or("Missing timeline event.")?;
        let label = Label::read(s, span);
        if label.text != value.trim() || label.text.is_empty() {
            return Err("Use plain text for individual events.".into());
        }
        let end = label.span.end;
        if end > head.line.end {
            head.line.end = s[end..].find('\n').map_or(s.len(), |n| end + n + 1);
        }
        list.push(label);
    }
    Ok(list)
}

impl Board {
    pub(super) fn read(s: &str) -> Result<Self, String> {
        let family = mermaid_family(s);
        let (model, facts) = little_clip_core::diagram::mermaid::capture(s, family)?;
        let symbols: Vec<_> = facts
            .symbols
            .into_iter()
            .filter_map(|f| {
                Some(Symbol {
                    detail: f.detail?,
                    span: f.span.start..f.span.end,
                    label: f.selection.start..f.selection.end,
                })
            })
            .collect();
        if symbols.len() > LIMIT * 12 {
            return Err("This board has too many labels to edit.".into());
        }
        let mut board = Self {
            kind: Kind::Kanban,
            title: None,
            items: Vec::new(),
            groups: Vec::new(),
            ids: BTreeSet::new(),
            actors: Vec::new(),
            selected: Pick::Link(0),
            reveal: false,
            draft: Draft {
                score: 3,
                ..Default::default()
            },
            drag: None,
            form: None,
            note: None,
        };
        board.populate(s, model, &symbols)?;
        if board.groups.len() > 64 || board.items.len() > LIMIT {
            return Err("Use up to 64 sections and 256 cards or tasks.".into());
        }
        // Keep the empty canvas addressable. Its first named section
        // replaces this placeholder without creating a synthetic source ID.
        if board.groups.is_empty() {
            board.section(None);
        }
        if !board.groups[0].items.is_empty() {
            board.select(Pick::from(0));
        } else {
            board.select(Pick::Link(0));
        }
        Ok(board)
    }

    fn populate(&mut self, s: &str, model: Model, symbols: &[Symbol]) -> Result<(), String> {
        match model {
            Model::Kanban(data) => self.kanban(s, data.nodes, symbols)?,
            Model::Journey(data) => {
                self.kind = Kind::Journey;
                self.title = Some(drawing::Title::read(s, data.title));
                self.chapters(s, symbols, data.tasks.into_iter(), |head, task| {
                    let section = task.section_index;
                    Ok((
                        section,
                        Details::Step(Feeling::read(s, head, task, symbols)?),
                    ))
                })?;
                self.actors = self.people();
            }
            Model::Timeline(data) => {
                self.kind = Kind::Timeline;
                self.title = Some(drawing::Title::read(s, data.title));
                let mut events_src = symbols
                    .iter()
                    .filter(|f| f.matches("event"))
                    .map(|f| f.label.clone());
                self.chapters(s, symbols, data.tasks.into_iter(), |head, task| {
                    Ok((
                        task.section_index,
                        Details::Period(events(s, head, &task.events, &mut events_src)?),
                    ))
                })?;
            }
            _ => return Err("Expected a Kanban board, journey, or timeline.".into()),
        }
        Ok(())
    }

    fn people(&self) -> Vec<String> {
        let mut actors = Vec::new();
        for item in &self.items {
            if let Details::Step(step) = &item.body {
                for name in &step.actors {
                    if !actors.contains(name) {
                        actors.push(name.clone());
                    }
                }
            }
        }
        actors
    }

    fn section(&mut self, head: Option<Heading>) {
        let at = self.items.len();
        self.groups.push(Section {
            heading: head,
            items: at..at,
        });
    }

    fn add(&mut self, head: Heading, body: Details) -> Result<(), String> {
        let Some(group) = self.groups.last_mut() else {
            return Err("Add a section before its cards.".into());
        };
        group.items.end += 1;
        self.items.push(Item { head, body });
        Ok(())
    }

    fn kanban(
        &mut self,
        s: &str,
        nodes: Vec<KanbanNodeModel>,
        symbols: &[Symbol],
    ) -> Result<(), String> {
        let mut parent = None;
        for node in &nodes {
            if !self.ids.insert(node.id.clone()) {
                return Err("Give each card a distinct ID in Source.".into());
            }
            let head = Heading::kanban(s, node, symbols)?;
            if node.is_group {
                parent = Some(node.id.as_str());
                self.section(Some(head));
            } else {
                if node.parent_id.as_deref() != parent {
                    return Err("Use one column level for Kanban cards.".into());
                }
                let meta = Metadata::read(s, node, &head, symbols)?;
                self.add(head, Details::Card(meta))?;
            }
        }
        Ok(())
    }

    fn chapters<T>(
        &mut self,
        s: &str,
        symbols: &[Symbol],
        mut tasks: impl Iterator<Item = T>,
        mut entry: impl FnMut(&mut Heading, T) -> Result<(Option<usize>, Details), String>,
    ) -> Result<(), String> {
        let mut section = None;
        let mut count = 0;
        for fact in symbols {
            if fact.matches("section") {
                section = Some(count);
                count += 1;
                self.section(Some(Heading::read(s, fact)?));
            } else if fact.matches("task") {
                let mut head = Heading::read(s, fact)?;
                let (owner, body) = entry(&mut head, tasks.next().ok_or("Missing task.")?)?;
                if owner != section {
                    return Err("Task does not match its section.".into());
                }
                if self.groups.is_empty() {
                    self.section(None);
                }
                self.add(head, body)?;
            }
        }
        if tasks.next().is_some() {
            return Err("Some tasks do not have source locations.".into());
        }
        Ok(())
    }
}
