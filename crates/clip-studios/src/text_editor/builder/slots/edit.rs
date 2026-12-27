//! An accepted gesture produces one source revision and a requested selection.
use super::*;

impl Form {
    pub(super) fn read(s: &str, book: &Book, i: usize, offset: usize) -> Self {
        let item = &book.items[i];
        let name = if let Some(field) = item.field() {
            field.cells[offset].label.clone()
        } else {
            item.label.clone()
        };
        let mut form = Self {
            name,
            fill: item.fill.clone(),
            place: item.place,
            ..Self::default()
        };
        if let Some(e) = item.entry() {
            form.amps = addressed::Entry::metric(s, &e.amps);
            form.kg = addressed::Entry::metric(s, &e.kg);
        }
        form
    }
}

impl Book {
    pub fn commit(&self, s: &str, plan: Plan, form: Option<(&Form, usize)>) -> Draft {
        match plan {
            Plan::Set(i, next) => self.change(s, i, next, form, None),
            Plan::Boundary(i, next, j, adjacent) => {
                self.change(s, i, next, form, Some((j, adjacent)))
            }
            Plan::Swap(a, b) if self.stream() => self.swap_calls(s, a, b),
            Plan::Swap(a, b) => {
                let x = self.items[a].place;
                let y = self.items[b].place;
                self.change_address(
                    s,
                    a,
                    Place { size: x.size, ..y },
                    None,
                    Some((b, Place { size: y.size, ..x })),
                )
            }
            Plan::Cells(i, a, b) => self.swap_bytes(s, i, a, b),
            Plan::Insert(place) => {
                let mut add = form.ok_or("Enter a name first.")?.0.clone();
                add.place = place;
                if add.name.trim().is_empty() {
                    return Err("Enter a name first.");
                }
                match &self.source {
                    Source::Blocks(doc) => self.insert_block(s, doc, &add),
                    Source::Stream(stream) => self.insert_field(s, stream, &add),
                }
            }
        }
    }
    fn change(
        &self,
        s: &str,
        i: usize,
        next: Place,
        form: Option<(&Form, usize)>,
        other: Option<(usize, Place)>,
    ) -> Draft {
        if !self.stream() {
            return self.change_address(s, i, next, form.map(|p| p.0), other);
        }
        let mut edits = vec![];
        self.items[i].patch_field(s, next, form, &mut edits)?;
        if let Some((j, adjacent)) = other {
            self.items[j].patch_field(s, adjacent, None, &mut edits)?;
        }
        let offset = form.map_or(0, |p| p.1);
        Ok((patches(s, edits), Some(Target::Item(i, offset))))
    }
    pub fn remove(&self, s: &str, i: usize) -> Draft {
        let mut edits = vec![];
        let span = match &self.source {
            Source::Blocks(doc) => {
                self.pin_next(i, None, &mut edits);
                doc.entries[self.items[i].entry().unwrap().index].removable(s)
            }
            Source::Stream(_) => line(s, self.items[i].span.clone()),
        };
        edits.push((span, String::new()));
        Ok((patches(s, edits), None))
    }

    pub fn adjust_run(&self, s: &str, i: usize, offset: usize, add: bool) -> Draft {
        let field = self.items[i].field().unwrap();
        let vector = field.vector.as_ref().ok_or("Select a byte run.")?;
        let mut n = field.cells.len();
        let (range, body) = if add {
            n += 1;
            let end = vector.end - 1;
            (end..end, " 0x00")
        } else {
            if n == 1 {
                return self.remove(s, i);
            }
            n -= 1;
            let mut r = field.cells[offset].token.clone();
            if s.as_bytes().get(r.end) == Some(&b' ') {
                r.end += 1
            }
            (r, "")
        };
        self.place(
            i,
            Place {
                size: n,
                ..self.items[i].place
            },
        )?;
        let keep = if add { n - 1 } else { offset.min(n - 1) };
        Ok((replace(s, range, body), Some(Target::Item(i, keep))))
    }

    pub fn settings(&self, s: &str, k: usize, form: &Form) -> Draft {
        let track = &self.tracks[k];
        let size = form.place.size;
        if !(1..=MAX_COLUMNS).contains(&size) || self.rack() && size < self.extent(k) {
            return Err("Keep all occupied units within the rack.");
        }
        let mut changes = vec![];
        if size != track.count
            && let Some(r) = track.count_span.clone()
        {
            changes.push((r, size.to_string()))
        }
        match &self.source {
            Source::Stream(stream) => {
                self.stream_valid(size, None)?;
                stream.settings(s, track, form, &mut changes);
            }
            Source::Blocks(doc) => self.block_settings(s, doc, track, form, &mut changes)?,
        }
        Ok((patches(s, changes), Some(Target::Settings(k))))
    }
    fn block_settings(
        &self,
        s: &str,
        doc: &blocks::Document,
        t: &Track,
        form: &Form,
        edits: &mut Vec<Patch>,
    ) -> Change<()> {
        let mut extra = vec![];
        if form.place.size != t.count && t.count_span.is_none() {
            let n = form.place.size;
            extra.push(if self.rack() {
                format!("{n}U;")
            } else {
                format!("colwidth = {n};")
            })
        }
        if self.rack() && form.name != t.title {
            if form.name.contains(['"', '\\', '\n']) {
                return Err("Use a plain rack title.");
            }
            let quoted = format!("\"{}\"", form.name.trim());
            if let Some(r) = doc.property(s, t.owner, "description") {
                edits.push((r, quoted));
            } else {
                extra.push(format!("description = {quoted};"))
            }
        }
        if form.reversed != t.reverse {
            let value = if form.reversed { "rtl" } else { "ltr" };
            match (self.rack(), &t.direction) {
                (true, Some(r)) => edits.push((r.clone(), String::new())),
                (true, None) => extra.push(
                    if t.owner == 0 {
                        "ascending;"
                    } else {
                        "ascending = true;"
                    }
                    .into(),
                ),
                (false, Some(r)) => edits.push((r.clone(), value.into())),
                (false, None) => extra.push(format!("scale_direction = {value};")),
            }
        }
        if !extra.is_empty() {
            edits.push(doc.sections[t.owner].insertion(s, &extra.join(newline(s))))
        }
        Ok(())
    }
}

fn line(s: &str, r: Span) -> Span {
    drawing::entry_line(s, r.clone())
        .filter(|full| s[r.end..full.end].trim().is_empty())
        .unwrap_or(r)
}

impl Book {
    pub fn add_rack(&self, s: &str, k: usize) -> Draft {
        let Source::Blocks(doc) = &self.source else {
            unreachable!()
        };
        if self.tracks.len() >= 16 {
            return Err("Edit up to sixteen racks at once.");
        }
        let height = self.tracks[k].count;
        let index = self.tracks.len();
        let nl = newline(s);
        let body = format!(
            "rack {{{nl}  {height}U;{nl}  description = \"Rack {}\";{nl}}}",
            index + 1
        );
        let patch = doc.sections[0].insertion(s, &body);
        Ok((patches(s, vec![patch]), Some(Target::Settings(index))))
    }
    pub fn remove_empty_rack(&self, s: &str, k: usize) -> Draft {
        let Source::Blocks(doc) = &self.source else {
            unreachable!()
        };
        let owner = self.tracks[k].owner;
        if owner == 0 || self.tracks.len() <= 1 || self.extent(k) != 0 {
            return Err("Move the equipment before removing a rack.");
        }
        let r = line(s, doc.sections[owner].span());
        Ok((replace(s, r, ""), None))
    }
}

impl bytes::Stream {
    fn settings(&self, s: &str, track: &Track, form: &Form, changes: &mut Vec<Patch>) {
        let size = form.place.size;
        let mut before = String::new();
        if size != track.count {
            if let Some(r) = &self.width_expr {
                changes.push((r.clone(), size.to_string()));
            }
            if track.count_span.is_none() {
                before.push_str(&format!("(def boxes-per-row {size}){}", newline(s)));
            }
        }
        if form.reversed != self.headers.is_some() {
            if let Some(span) = &self.headers {
                changes.push((line(s, span.clone()), String::new()))
            } else {
                before.push_str(&format!("(draw-column-headers){}", newline(s)))
            }
        }
        if !before.is_empty() {
            // New widths must be known when the header is rendered.
            // If removing the header, insert after that deletion.
            let at = self
                .headers
                .as_ref()
                .map_or(self.margin, |r| line(s, r.clone()).start);
            changes.push((at..at, before))
        }
    }
}
