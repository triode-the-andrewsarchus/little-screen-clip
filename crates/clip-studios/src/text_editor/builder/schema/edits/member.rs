//! An inspector submission is one set of simultaneous changes. Positions
//! refer to the immutable source before any of the fields were edited.
use super::*;
use std::collections::HashSet;

const LOCKED: &str = "This field shares a definition or expression. Use Source to edit it.";
pub(super) const PARAMETERS: &str = "Use comma-separated names and types in the parameter list.";
pub(super) const TYPE: &str = "Enter a simple type, such as String, varchar(80) or decimal(10,2).";
const EXISTS: &str = "Choose a name that is not in use.";
type Changes = Result<(), &'static str>;

fn mentions<'a>(text: &'a str, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(name).filter_map(move |(index, word)| {
        let sides = [
            text[..index].chars().next_back(),
            text[index + word.len()..].chars().next(),
        ];
        (!sides
            .into_iter()
            .flatten()
            .any(|c| c.is_alphanumeric() || c == '_'))
        .then_some(index)
    })
}

impl Document {
    /// Permit a whole-card removal only for isolated declarations with
    /// clear ownership. Even an unrecognized external use of the name
    /// (a custom annotation or a type in a signature) keeps the card.
    pub(in super::super) fn protect_declarations(&mut self, lang: Language, s: &str) {
        let keep_all = self.groups.len() < 2 || self.warning.is_some();
        for (i, group) in self.groups.iter_mut().enumerate() {
            let linked = self
                .links
                .iter()
                .any(|e| e.from.node == i || e.to.node == i);
            if keep_all || linked || !group.isolated(lang, s) {
                group.declaration = None;
            }
        }
    }
}

impl Group {
    fn isolated(&self, lang: Language, s: &str) -> bool {
        let Some(block) = &self.declaration else {
            return false;
        };
        if self.references.len() != 1
            || !identifier(&self.key)
            || matches!(self.insertion, Insertion::Locked)
        {
            return false;
        }
        if self
            .fields
            .iter()
            .any(|m| m.inherited || !block.contains(&m.source.start) || m.identifier.is_none())
        {
            return false;
        }
        let body = &s[block.clone()];
        let comment = match lang {
            Plant => body.contains('\''),
            Er | Classes => body.contains("%%"),
            Entities => body.contains('#'),
            _ => body.contains("//") || body.contains("/*"),
        };
        !comment && mentions(s, &self.key).all(|i| block.contains(&i))
    }
}

fn rename(
    s: &str,
    refs: impl Iterator<Item = Range<usize>>,
    name: &str,
    edits: &mut Vec<Patch>,
) -> Changes {
    if !identifier(name) {
        return Err("Use a letter or underscore first, then letters, numbers or underscores.");
    }
    for r in refs {
        let slot = inner(s, r);
        edits.push((slot, name.to_owned()));
    }
    Ok(())
}

impl Schema {
    pub(in super::super) fn revise_group(&self, s: &str, i: usize) -> Revision {
        let group = &self.document.groups[i];
        let mut edits = vec![];
        let name = self.draft.name.trim();
        if let Some(first) = group.references.first()
            && name != &s[inner(s, first.clone())]
        {
            if self
                .document
                .groups
                .iter()
                .enumerate()
                .any(|(j, g)| i != j && (g.key == name || g.name == name))
            {
                return Err(EXISTS);
            }
            rename(s, group.references.iter().cloned(), name, &mut edits)?;
            if self.language.class() {
                self.type_references(s, group, name, &mut edits);
            }
        }
        if let Some(alias) = &group.alias
            && self.draft.alias != s[alias.clone()]
        {
            ensure_text(&self.draft.alias)?;
            edits.push((alias.clone(), self.draft.alias.clone()));
        }
        if self.language == Network && self.draft.address != group.description {
            edits.push(self.network_address(s, group)?);
        }
        apply(s, edits)
    }

    fn network_address(&self, s: &str, group: &Group) -> Result<Patch, &'static str> {
        let value = &self.draft.address;
        if !valid_address(value) {
            return Err("Enter a network address or range.");
        }
        let Insertion::Section(section) = group.insertion else {
            return Err(LOCKED);
        };
        let net = self.document.network.as_ref().ok_or(LOCKED)?;
        let patch = if let Some(r) = &group.address {
            (r.clone(), value.clone())
        } else {
            net.sections[section].insertion(s, &format!("address = \"{value}\";"))
        };
        Ok(patch)
    }

    fn type_references(&self, s: &str, g: &Group, name: &str, edits: &mut Vec<Patch>) {
        // Type positions come from signature parsing. Keep prose, method
        // names, parameter names and unrelated identifiers untouched.
        for m in self.document.groups.iter().flat_map(|c| &c.fields) {
            for range in m.type_spans(s) {
                let text = &s[range.clone()];
                for index in mentions(text, &g.key) {
                    let start = range.start + index;
                    edits.push((start..start + g.key.len(), name.to_owned()));
                }
            }
        }
    }

    pub(in super::super) fn revise_member(&self, s: &str, port: Port) -> Revision {
        let m = self.member(port).ok_or(LOCKED)?;
        let d = &self.draft;
        let mut edits = Vec::new();
        if d.member != m.name {
            self.rename_member(s, port, m, &mut edits)?;
        }
        if self.language == Network {
            if d.host_address != m.kind {
                edits.push(m.host_address(s, &d.host_address)?);
            }
        } else if d.kind != m.kind {
            self.retype(s, port, m, &mut edits)?;
        }
        if let Some(sig) = &m.signature {
            sig.edit(s, self.language, d, &mut edits)?;
        }
        m.options_edits(s, d, &mut edits)?;
        apply(s, edits)
    }

    fn rename_member(
        &self,
        s: &str,
        port: Port,
        field: &Member,
        edits: &mut Vec<Patch>,
    ) -> Changes {
        let name = self.draft.member.trim();
        if self.document.groups[port.node].name_conflict(name, field.is_method(), port.row) {
            return Err(EXISTS);
        }
        if self.language == Network {
            let hosts = self.document.groups.iter().flat_map(|g| &g.fields);
            if hosts.clone().any(|h| h.name == name) {
                return Err("Another machine has that name. Use Connect to share a host.");
            }
            return rename(
                s,
                hosts
                    .filter(|h| h.name == field.name)
                    .filter_map(|h| h.identifier.clone()),
                name,
                edits,
            );
        }
        let first = field.identifier.clone().ok_or(LOCKED)?;
        rename(
            s,
            std::iter::once(first).chain(field.references.iter().cloned()),
            name,
            edits,
        )
    }

    fn retype(&self, s: &str, port: Port, field: &Member, edits: &mut Vec<Patch>) -> Changes {
        let kind = self.draft.kind.trim();
        if !valid_type(self.language, kind) {
            return Err(TYPE);
        }
        match self.language {
            Db => {
                for target in self.column_family(port) {
                    let Some(slot) = self.member(target).and_then(|field| field.typed.clone())
                    else {
                        return Err(
                            "A linked column is defined by a partial or has sample records. Change the type in Source.",
                        );
                    };
                    edits.push((slot, kind.to_owned()));
                }
            }
            Entities => edits.push(erd_label(s, field.typed.clone(), field.source.end, kind)),
            _ if field.signature.is_some() => {
                edits.push(field.signature_type(s, self.language, kind)?)
            }
            _ => edits.push((field.typed.clone().ok_or(LOCKED)?, kind.to_owned())),
        }
        Ok(())
    }

    /// Column types must match across all paths through a reference chain.
    pub(in super::super) fn column_family(&self, first: Port) -> HashSet<Port> {
        let mut ports = HashSet::from([first]);
        let mut next = vec![first];
        while let Some(port) = next.pop() {
            for link in &self.document.links {
                if let Some(other) = link.other(port)
                    && ports.insert(other)
                {
                    next.push(other);
                }
            }
        }
        ports
    }

    // Every token in the interval must belong to one editable compartment.
    // Keep statement separators, line endings and comments at their slots.
    pub(in super::super) fn movable_rows(
        &self,
        p: Port,
        delta: isize,
    ) -> Option<Vec<Range<usize>>> {
        let group = &self.document.groups[p.node];
        let i = p.row?;
        let j = i.checked_add_signed(delta)?;
        let range = group.fields.get(i.min(j)..=i.max(j))?;
        let mut spans = Vec::with_capacity(range.len());
        for m in range {
            let span = if self.language == Nomnoml {
                if m.is_method() != range[0].is_method() {
                    return None;
                }
                m.source.clone()
            } else {
                m.remove.clone()?
            };
            if spans
                .last()
                .is_some_and(|r: &Range<usize>| r.end > span.start)
            {
                return None;
            }
            spans.push(span);
        }
        Some(spans)
    }
    pub(in super::super) fn move_member(&self, s: &str, p: Port, step: isize) -> Option<String> {
        let mut spans = self.movable_rows(p, step)?;
        if let [a, b] = spans.as_slice() {
            return Some(swap(s, [a.clone(), b.clone()]));
        }
        for r in &mut spans {
            r.end = r.start + s[r.clone()].trim_end_matches(['\r', '\n']).len();
        }
        let mut values = spans
            .iter()
            .map(|r| s[r.clone()].to_owned())
            .collect::<Vec<_>>();
        if step > 0 {
            values.rotate_left(1);
        } else {
            values.rotate_right(1);
        }
        Some(patches(s, spans.into_iter().zip(values).collect()))
    }
}

impl Member {
    fn options_edits(&self, s: &str, d: &Draft, edits: &mut Vec<Patch>) -> Changes {
        if let Options::Db(column) = &self.options {
            edits.extend(column.patch(s, self, d)?);
        } else if d.flags != self.flags {
            edits.push(self.key_edit(d.flags).ok_or(LOCKED)?);
        }
        if let Options::Er { note, .. } = &self.options {
            let current = note.as_ref().map_or("", |v| &s[v.clone()]);
            if d.note != current {
                ensure_text(&d.note)?;
                match note {
                    Some(v) => edits.push((v.clone(), d.note.clone())),
                    None => edits.insert(
                        0,
                        (self.source.end..self.source.end, format!(" \"{}\"", d.note)),
                    ),
                }
            }
        }
        Ok(())
    }
    fn signature_type(
        &self,
        s: &str,
        language: Language,
        kind: &str,
    ) -> Result<Patch, &'static str> {
        let id = self.identifier.as_ref().ok_or(LOCKED)?;
        let sig = self.signature.as_ref().ok_or(LOCKED)?;
        let end = sig.parameters.as_ref().map_or(id.end, |p| p.end + 1);
        if let Some(ty) = &self.typed {
            let slot = if !kind.is_empty() {
                ty.clone()
            } else if ty.start < id.start {
                ty.start..id.start
            } else {
                end..ty.end
            };
            return Ok((slot, kind.to_owned()));
        }
        if language == Classes && sig.parameters.is_none() {
            return Ok((id.start..id.start, format!("{kind} ")));
        }
        let slot = sig.end..sig.end;
        let join = if language == Classes || s[..sig.end].trim_end().ends_with(':') {
            " "
        } else {
            ": "
        };
        Ok((slot, format!("{join}{kind}")))
    }
    fn host_address(&self, s: &str, value: &str) -> Result<Patch, &'static str> {
        if !valid_address(value) {
            return Err("Enter a valid network address.");
        }
        if let Some(slot) = &self.typed {
            return Ok((slot.clone(), value.to_owned()));
        }
        if let Options::Host(Some(at)) = self.options {
            let sep = if s[..at].trim_end().ends_with('[') {
                ""
            } else {
                ", "
            };
            return Ok((at..at, format!("{sep}address = \"{value}\"")));
        }
        let end = self.source.end;
        Ok((end..end, address_setting(value)))
    }
}

impl signature::Signature {
    fn edit(&self, s: &str, language: Language, d: &Draft, out: &mut Vec<Patch>) -> Changes {
        if self.marker.kind != d.modifier {
            // Insert the suffix before adding a new return type at the
            // same offset. The type then lands to the left of it.
            out.insert(
                0,
                (self.marker.span.clone(), d.modifier.token(language).into()),
            );
        }
        if self.access != d.visibility {
            out.push((self.visibility.clone(), d.visibility.into()));
        }
        if let Some(args) = &self.parameters
            && s[args.clone()] != d.parameters
        {
            if !valid_parameters(language, &d.parameters) {
                return Err(PARAMETERS);
            }
            out.push((args.clone(), d.parameters.clone()));
        }
        Ok(())
    }
}
