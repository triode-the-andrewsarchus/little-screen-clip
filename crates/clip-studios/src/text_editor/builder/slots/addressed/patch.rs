//! Patch the original statement, including unknown option keys. A
//! positional edit never silently relocates a following automatic entry.
use super::*;

impl Place {
    pub(in super::super) fn address(self, rack: bool) -> String {
        if rack {
            (self.first + 1).to_string()
        } else if self.size == 1 {
            self.first.to_string()
        } else {
            format!("{}-{}", self.first, self.end() - 1)
        }
    }
}

pub(in super::super) fn label(text: &str) -> Change<String> {
    let text = text.trim();
    if text.is_empty() || text.len() > 256 || text.contains(['\\', '"', '\r', '\n']) {
        return Err("Enter a name without quotes, backslashes or line breaks.");
    }
    if simple_identifier(text) {
        Ok(text.into())
    } else {
        Ok(format!("\"{text}\""))
    }
}

impl Form {
    pub(in super::super) fn statement(&self, rack: bool) -> Change<String> {
        let mut options = vec![];
        if rack {
            if self.place.size > 1 {
                options.push(format!("{}U", self.place.size))
            }
            if self.amps > 0. {
                options.push(format!("{}A", self.amps))
            }
            if self.kg > 0. {
                options.push(format!("{}kg", self.kg))
            }
        }
        if !self.fill.is_empty() {
            options.push(format!("color = \"{}\"", self.fill))
        }
        let extra = if options.is_empty() {
            String::new()
        } else {
            format!(" [{}]", options.join(", "))
        };
        Ok(format!(
            "{}: {}{extra};",
            self.place.address(rack),
            label(&self.name)?
        ))
    }
}

struct Options {
    edits: Vec<Patch>,
    add: Vec<String>,
}

impl Options {
    fn metric(&mut self, s: &str, span: &Option<Span>, unit: &str, value: f32) {
        if value == Entry::metric(s, span) {
            return;
        }
        if let Some(r) = span {
            self.edits.push((r.clone(), value.to_string()))
        } else if value > 0. {
            self.add.push(format!("{value}{unit}"))
        }
    }
    fn apply(mut self, s: &str, row: &blocks::Entry) -> String {
        if !self.add.is_empty() {
            let text = self.add.join(", ");
            let patch = if let Some(at) = row.append {
                let comma = if row.options.is_empty() { "" } else { ", " };
                (at..at, format!("{comma}{text}"))
            } else {
                (row.span.end..row.span.end, format!(" [{text}]"))
            };
            self.edits.push(patch);
        }
        for (r, _) in &mut self.edits {
            *r = r.start - row.span.start..r.end - row.span.start;
        }
        patches(&s[row.span.clone()], self.edits)
    }
}

impl Entry {
    fn props(
        &self,
        s: &str,
        row: &blocks::Entry,
        item: &Item,
        form: &Form,
        opts: &mut Options,
    ) -> Change<()> {
        if item.label != form.name.trim() {
            let name = label(&form.name)?;
            let raw = blocks::content(s, self.name.clone());
            let quoted = raw != self.name;
            let text = if quoted && !form.name.contains('\'') {
                form.name.trim().to_owned()
            } else {
                name
            };
            let range = if quoted && !form.name.contains('\'') {
                raw
            } else {
                self.name.clone()
            };
            opts.edits.push((range, text))
        }
        if item.fill != form.fill {
            if let Some(r) = row.option(s, "color") {
                opts.edits.push((r, format!("\"{}\"", form.fill)));
            } else {
                opts.add.push(format!("color = \"{}\"", form.fill))
            }
        }
        opts.metric(s, &self.amps, "A", form.amps);
        opts.metric(s, &self.kg, "kg", form.kg);
        Ok(())
    }

    pub(in super::super) fn rewrite(
        &self,
        s: &str,
        row: &blocks::Entry,
        item: &Item,
        next: Place,
        form: Option<&Form>,
        rack: bool,
    ) -> Change<String> {
        let mut opts = Options {
            edits: vec![],
            add: vec![],
        };
        if item.place != next {
            let mut address = next.address(rack);
            if self.automatic {
                address.push(':')
            }
            opts.edits.push((self.position.clone(), address));
        }
        if item.place.size != next.size {
            if let Some(key) = &self.height {
                opts.edits.push((key.clone(), next.size.to_string()))
            } else if rack {
                opts.add.push(format!("{}U", next.size))
            }
        }
        if let Some(props) = form {
            self.props(s, row, item, props, &mut opts)?;
        }
        Ok(opts.apply(s, row))
    }
}

impl Book {
    pub(in super::super) fn pin_next(&self, i: usize, skip: Option<usize>, edits: &mut Vec<Patch>) {
        if let Some(item) = self.items.get(i + 1)
            && skip != Some(i + 1)
            && item.place.track == self.items[i].place.track
            && let Some(entry) = item.entry().filter(|e| e.automatic)
        {
            edits.push((
                entry.position.clone(),
                format!("{}:", item.place.address(self.rack())),
            ))
        }
    }

    pub(in super::super) fn change_address(
        &self,
        s: &str,
        index: usize,
        at: Place,
        form: Option<&Form>,
        other: Option<(usize, Place)>,
    ) -> Draft {
        let Source::Blocks(doc) = &self.source else {
            unreachable!()
        };
        let mut edits = vec![];
        let it = std::iter::once((index, at)).chain(other);
        let mut focus = index;
        for (i, next) in it {
            let item = &self.items[i];
            let entry = item.entry().unwrap();
            let row = &doc.entries[entry.index];
            let props = if i == index { form } else { None };
            let text = entry.rewrite(s, row, item, next, props, self.rack())?;
            if next.track == item.place.track {
                edits.push((item.span.clone(), text));
            } else {
                let track = &self.tracks[next.track];
                edits.push((row.removable(s), String::new()));
                edits.push(doc.sections[track.owner].insertion(s, &format!("{text};")));
                if index == i {
                    focus = self.moved_index(i, next.track, other);
                }
            }
            if next != item.place {
                let skip = if i == index {
                    other.map(|(j, _)| j)
                } else {
                    Some(index)
                };
                self.pin_next(i, skip, &mut edits);
            }
        }
        Ok((patches(s, edits), Some(Target::Item(focus, 0))))
    }

    fn moved_index(&self, i: usize, track: usize, other: Option<(usize, Place)>) -> usize {
        self.items
            .iter()
            .enumerate()
            .filter(|(k, item)| {
                if *k == i {
                    return false;
                }
                let dest = other
                    .filter(|(j, _)| *j == *k)
                    .map_or(item.place.track, |(_, p)| p.track);
                dest <= track
            })
            .count()
    }

    pub(in super::super) fn insert_block(&self, s: &str, doc: &Document, form: &Form) -> Draft {
        let track = form.place.track;
        let statement = form.statement(self.rack())?;
        let patch = doc.sections[self.tracks[track].owner].insertion(s, &statement);
        let i = self
            .items
            .iter()
            .filter(|item| item.place.track <= track)
            .count();
        Ok((patches(s, vec![patch]), Some(Target::Item(i, 0))))
    }
}

impl Book {
    pub(in super::super) fn duplicate(&self, s: &str, i: usize) -> Draft {
        let item = &self.items[i];
        let old = item.place;
        let next = i + 1;
        match &self.source {
            Source::Blocks(doc) => {
                let at = self
                    .first_free(old.track, old.size)
                    .ok_or("No free range of this size.")?;
                let entry = item.entry().unwrap();
                let row = &doc.entries[entry.index];
                let body = entry.rewrite(s, row, item, at, None, self.rack())?;
                let patch = doc.sections[row.owner].insertion(s, &format!("{body};"));
                let index = self
                    .items
                    .iter()
                    .filter(|p| p.place.track <= old.track)
                    .count();
                Ok((patches(s, vec![patch]), Some(Target::Item(index, 0))))
            }
            Source::Stream(stream) => {
                self.insert_at(Place {
                    first: old.end(),
                    ..old
                })?;
                let at = self.items.get(next).map_or(stream.insert, |i| i.span.start);
                Ok((
                    insert(s, at, &s[item.span.clone()]),
                    Some(Target::Item(next, 0)),
                ))
            }
        }
    }
}
