//! Split a contiguous range without moving its neighbors. Both children
//! inherit appearance from the one original statement.
use super::*;

pub(super) struct Partition {
    pub item: usize,
    pub left: usize,
    pub name: String,
}

impl Item {
    pub fn splittable(&self, book: &Book) -> bool {
        !book.rack()
            && self.place.size > 1
            && self.resizable()
            && self
                .field()
                .is_none_or(|f| !f.cells[0].numeric && f.attrs.borders.is_none())
    }
    fn piece(&self, s: &str, source: &Source, p: Place, form: Option<&Form>) -> Change<String> {
        if let Source::Blocks(doc) = source {
            let entry = self.entry().unwrap();
            return entry.rewrite(s, &doc.entries[entry.index], self, p, form, false);
        }
        let mut edits = vec![];
        self.patch_field(s, p, form.map(|f| (f, 0)), &mut edits)?;
        for (range, _) in &mut edits {
            *range = range.start - self.span.start..range.end - self.span.start;
        }
        Ok(patches(&s[self.span.clone()], edits))
    }
}

impl Partition {
    pub fn halves(&self, p: Place) -> (Place, Place) {
        (
            Place {
                size: self.left,
                ..p
            },
            Place {
                first: p.first + self.left,
                size: p.size - self.left,
                ..p
            },
        )
    }
    pub fn apply(&self, book: &Book, s: &str) -> Draft {
        let item = &book.items[self.item];
        if !item.splittable(book)
            || self.left == 0
            || self.left >= item.place.size
            || self.name.trim().is_empty()
        {
            return Err("Give both fields a name and at least one cell.");
        }
        let (left, right) = self.halves(item.place);
        let original = item.piece(s, &book.source, left, None)?;
        let mut form = Form::read(s, book, self.item, 0);
        form.name = self.name.trim().into();
        let new = item.piece(s, &book.source, right, Some(&form))?;
        let line = s[..item.span.start].rsplit('\n').next().unwrap_or("");
        let indent = &line[..line.len() - line.trim_start().len()];
        let sep = if book.stream() { "" } else { ";" };
        let text = format!("{original}{sep}{}{indent}{new}", newline(s));
        Ok((
            replace(s, item.span.clone(), &text),
            Some(Target::Item(self.item + 1, 0)),
        ))
    }
}
