use super::*;

impl Metadata {
    pub(super) fn change(&self, s: &str, index: usize, text: &str) -> String {
        let text = text.trim();
        if let Some(span) = &self.fields[index] {
            let quoted =
                s[..span.start].ends_with(['\'', '"']) && s[span.end..].starts_with(['\'', '"']);
            let value = if quoted {
                text.to_owned()
            } else {
                format!("'{text}'")
            };
            return replace(s, span.clone(), &value);
        }
        let property = format!("{}: '{text}'", PROPS[index]);
        let extra = if !self.has_braces {
            format!("@{{ {property} }}")
        } else if s[..self.append].ends_with('{') {
            property
        } else {
            format!(", {property}")
        };
        replace(s, self.append..self.append, &extra)
    }
}

impl Feeling {
    pub(super) fn participants(&self, s: &str, remove: Option<usize>, name: &str) -> String {
        let mut actors = self.actors.clone();
        if let Some(i) = remove {
            actors.remove(i);
        } else {
            actors.push(name.trim().to_owned());
        }
        let prefix = if !self.has_colon {
            ": "
        } else if self.people.is_empty() {
            " "
        } else {
            ""
        };
        replace(
            s,
            self.people.clone(),
            &format!("{prefix}{}", actors.join(", ")),
        )
    }
}

impl Item {
    pub(super) fn events(&self) -> &[Label] {
        match &self.body {
            Details::Period(list) => list,
            _ => &[],
        }
    }

    fn event_offset(&self, slot: usize) -> usize {
        match slot.checked_sub(1) {
            None => self.head.label.span.end,
            Some(i) => self.events()[i].span.end,
        }
    }

    fn event_patch(&self, s: &str, slot: usize, name: &str) -> (Range<usize>, String) {
        let at = self.event_offset(slot);
        if slot == 0
            && let Some(line) = s[at..self.head.line.end].lines().next()
            && line.trim_start().starts_with('#')
        {
            // After a period name # starts a comment. After an event it
            // would become visible text, so place the event on its own line.
            let end = at + line.len();
            return (
                end..end,
                format!("{}{}    : {name}", newline(s), self.head.indent),
            );
        }
        (at..at, format!(" : {name}"))
    }

    fn removable_event(&self, s: &str, i: usize) -> Option<Range<usize>> {
        let start = self.event_offset(i);
        let end = self.events()[i].span.end;
        let gap = &s[start..self.events()[i].span.start];
        if gap.trim() == ":" {
            return Some(start..end);
        }
        // A standalone continuation can follow a comment. Never remove
        // the intervening comment together with the event.
        let colon = start + gap.rfind(':')?;
        let line = drawing::entry_line(s, colon..end)?;
        s[end..line.end].trim().is_empty().then_some(line)
    }
}

impl Board {
    pub(super) fn rename(&self, s: &str, pick: Pick, name: &str) -> Option<String> {
        let label = self.label(pick)?;
        let acquire = match pick {
            Pick::Link(i) => self.groups[i].heading.as_ref()?.implicit_id,
            Pick::Port(port) => self.items[port.node].head.implicit_id,
        };
        let name = name.trim();
        if acquire {
            let at = label.span.end;
            Some(replace(s, at..at, &format!("[{name}]")))
        } else {
            Some(replace(s, label.span.clone(), name))
        }
    }

    fn id(&self, prefix: &str) -> String {
        (1..)
            .map(|n| format!("{prefix}{n}"))
            .find(|id| !self.ids.contains(id))
            .unwrap()
    }
    pub(super) fn new_group(&self, s: &str, view: &mut View, name: &str) -> String {
        let indent = self
            .groups
            .iter()
            .find_map(|g| g.heading.as_ref())
            .map_or("    ", |h| h.indent.as_str());
        let name = name.trim();
        let line = if self.kind == Kind::Kanban {
            format!("{indent}{}[{name}]", self.id("column"))
        } else {
            format!("{indent}section {name}")
        };
        Self::remember(
            view,
            Pick::Link(self.groups.len() - usize::from(self.empty())),
        );
        insert(s, s.len(), &line)
    }

    fn indent(&self, group: usize) -> String {
        let target = &self.groups[group];
        if let Some(i) = target.items.clone().next() {
            return self.items[i].head.indent.clone();
        }
        if let Some(item) = self.items.first() {
            return item.head.indent.clone();
        }
        target
            .heading
            .as_ref()
            .map_or_else(|| "    ".into(), |h| format!("{}  ", h.indent))
    }
    fn at(&self, group: usize, slot: usize) -> usize {
        let section = &self.groups[group];
        if section.items.contains(&slot) {
            return self.items[slot].head.line.start;
        }
        if let Some(i) = section.items.clone().last() {
            return self.items[i].head.line.end;
        }
        section.heading.as_ref().unwrap().line.end
    }
    pub(super) fn new_item(
        &self,
        s: &str,
        group: usize,
        view: &mut View,
        name: &str,
        score: u8,
    ) -> String {
        let name = name.trim();
        let text = match self.kind {
            Kind::Kanban => format!("{}[{name}]", self.id("card")),
            Kind::Journey => format!("{name}: {score}"),
            Kind::Timeline => name.to_owned(),
        };
        let end = self.groups[group].items.end;
        let line = format!("{}{text}", self.indent(group));
        Self::remember(view, Pick::from(end));
        insert(s, self.at(group, end), &line)
    }

    pub(super) fn move_item(
        &mut self,
        s: &str,
        view: &mut View,
        from: usize,
        group: usize,
        slot: usize,
    ) -> Option<String> {
        if self.group(from) == group && (slot == from || slot == from + 1) {
            return None;
        }
        let item = &self.items[from].head;
        let pos = self.at(group, slot);
        let indent = self.indent(group);
        match drawing::move_lines(s, item.line.clone(), pos, &item.indent, &indent) {
            Ok(text) => {
                let new_index = slot - usize::from(from < slot);
                Self::remember(view, Pick::from(new_index));
                Some(text)
            }
            Err(msg) => {
                self.note = Some(msg.into());
                None
            }
        }
    }

    pub(super) fn group_span(&self, i: usize) -> Option<Range<usize>> {
        let group = &self.groups[i];
        let start = group.heading.as_ref()?.line.start;
        Some(start..self.at(i, group.items.end))
    }
    pub(super) fn move_group(
        &mut self,
        s: &str,
        view: &mut View,
        from: usize,
        to: usize,
    ) -> Option<String> {
        if from == to {
            return None;
        }
        let span = self.group_span(from)?;
        let other = self.group_span(to)?;
        let at = if from < to { other.end } else { other.start };
        let moved = drawing::move_lines(s, span, at, "", "").ok()?;
        Self::remember(view, Pick::Link(to));
        Some(moved)
    }

    pub(super) fn score(&self, s: &str, i: usize, n: u8, view: &mut View) -> Option<String> {
        let Details::Step(step) = &self.items[i].body else {
            return None;
        };
        if step.score == n {
            return None;
        }
        Self::remember(view, Pick::from(i));
        Some(replace(s, step.number.clone(), &n.to_string()))
    }

    pub(super) fn add_event(&self, s: &str, view: &mut View, i: usize, name: &str) -> String {
        let item = &self.items[i];
        let n = item.events().len();
        let (span, line) = item.event_patch(s, n, name.trim());
        Self::remember(view, event(i, n));
        replace(s, span, &line)
    }

    pub(super) fn move_event(
        &mut self,
        s: &str,
        view: &mut View,
        from: (usize, usize),
        to: Option<(usize, usize)>,
    ) -> Option<String> {
        let (i, j) = from;
        let item = &self.items[i];
        let Some(del) = item.removable_event(s, j) else {
            self.note = Some("Use Source for comments inside an event.".into());
            return None;
        };
        let Some((dest, slot)) = to else {
            Self::remember(view, Pick::from(i));
            return Some(replace(s, del, ""));
        };
        if i == dest {
            return self.reorder_events(s, view, i, j, slot);
        }
        let add = self.items[dest].event_patch(s, slot, &item.events()[j].text);
        Self::remember(view, event(dest, slot));
        Some(patches(s, vec![(del, String::new()), add]))
    }
    fn reorder_events(
        &self,
        s: &str,
        view: &mut View,
        i: usize,
        from: usize,
        slot: usize,
    ) -> Option<String> {
        let to = slot - usize::from(from < slot);
        if from == to {
            return None;
        }
        let events = self.items[i].events();
        let mut labels: Vec<_> = events.iter().map(|e| e.text.clone()).collect();
        let moved = labels.remove(from);
        labels.insert(to, moved);
        let changes = events
            .iter()
            .zip(labels)
            .filter(|(e, new)| e.text != *new)
            .map(|(e, new)| (e.span.clone(), new))
            .collect();
        Self::remember(view, event(i, to));
        Some(patches(s, changes))
    }
}
