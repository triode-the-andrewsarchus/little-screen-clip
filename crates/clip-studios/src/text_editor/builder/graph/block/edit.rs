use super::*;

impl Area {
    // Copy the identifier's authored quoting and escaping. Inserting the
    // unquoted display key into another double-quoted literal is unsafe.
    fn spelling(&self, s: &str) -> Option<String> {
        let raw = &s[self.token.clone()?];
        Some(if raw.starts_with(['"', '\'']) {
            raw.to_owned()
        } else {
            format!("\"{raw}\"")
        })
    }
}

impl Regions {
    pub(super) fn kind(&self) -> &'static str {
        if self.lanes { "lane" } else { "group" }
    }

    pub(super) fn append(
        &self,
        s: &str,
        target: Option<usize>,
        text: &str,
    ) -> (Range<usize>, String) {
        let root = &self.doc.sections[0];
        let Some(i) = target else {
            return root.insertion(s, text);
        };
        let area = &self.areas[i];
        match area.section {
            Some(k) => self.doc.sections[k].insertion(s, text),
            None => {
                let id = area.spelling(s).expect("attribute-backed group");
                root.insertion(s, &format!("group {id} {{ {text} }}"))
            }
        }
    }

    pub(super) fn set(&self, s: &str, i: usize, key: &str, body: &str) -> String {
        match self.areas[i].section {
            Some(k) => self.doc.set(s, k, key, body),
            None => patches(
                s,
                vec![self.append(s, Some(i), &format!("{key} = \"{body}\";"))],
            ),
        }
    }

    fn membership(&self, s: &str, id: &str, k: usize, target: Option<usize>) -> String {
        let e = &self.doc.entries[k];
        let remove = (e.removable(s), String::new());
        if target.is_none()
            && e.append.is_none()
            && self.doc.entries.iter().any(|other| {
                other.owner == 0
                    && other.assignment(s).is_none()
                    && other.terms.iter().any(|r| &s[r.clone()] == id)
            })
        {
            return patches(s, vec![remove]);
        }
        let text = format!("{};", &s[e.span.clone()]);
        patches(s, vec![remove, self.append(s, target, &text)])
    }

    pub(super) fn move_to(
        &self,
        s: &str,
        id: &str,
        node: usize,
        target: Option<usize>,
    ) -> Result<String, &'static str> {
        let owner = &self.owners[node];
        if owner.area == target && !matches!(owner.origin, Origin::Inferred) {
            return Err("Already assigned here.");
        }
        match &owner.origin {
            Origin::Shared => Err("Use Source to split this shared declaration first."),
            Origin::Inferred if target.is_none() => {
                Err("This node already follows the default placement.")
            }
            Origin::Inferred => Ok(patches(s, vec![self.append(s, target, &format!("{id};"))])),
            Origin::Declaration(k) => Ok(self.membership(s, id, *k, target)),
            Origin::Attribute(span) => {
                let key = target
                    .and_then(|i| self.areas[i].spelling(s))
                    .ok_or("A group attribute needs a named group.")?;
                Ok(replace(s, span.clone(), &key))
            }
        }
    }

    pub(super) fn create(&self, s: &str, title: &str) -> (usize, String) {
        let tag = self.kind();
        let key = (1..)
            .map(|n| format!("{tag}{n}"))
            .find(|k| !s.contains(k))
            .unwrap();
        let nl = newline(s);
        let body = format!("{tag} {key} {{{nl}  label = \"{}\";{nl}}}", title.trim());
        let parent = self
            .active
            .filter(|&i| !self.lanes && self.areas[i].section.is_some());
        let edit = self.append(s, parent, &body);
        let new = self
            .doc
            .sections
            .iter()
            .skip(1)
            .take_while(|section| section.heading.span.start < edit.0.start)
            .count();
        (new, patches(s, vec![edit]))
    }

    pub(super) fn sibling(&self, i: usize, offset: isize) -> Option<usize> {
        self.areas[i].section?;
        let same = |&j: &usize| {
            self.areas[j].parent == self.areas[i].parent && self.areas[j].section.is_some()
        };
        if offset < 0 {
            (0..i).rev().find(same)
        } else {
            (i + 1..self.areas.len()).find(same)
        }
    }

    pub(super) fn exchange(&self, s: &str, i: usize, j: usize) -> String {
        let block = |k: usize| self.doc.sections[self.areas[k].section.unwrap()].span();
        swap(s, [block(i), block(j)])
    }

    // Offer destructive removal only for empty blocks with simple properties.
    // Keep custom declarations and comments intact.
    pub(super) fn empty(&self, s: &str, i: usize) -> Option<Range<usize>> {
        let key = self.areas[i].section?;
        if self.owners.iter().any(|o| o.area == Some(i)) {
            return None;
        }
        let section = &self.doc.sections[key];
        let mut cursor = section.body.start;
        let clear = |r: Range<usize>| s[r].chars().all(|c| c.is_whitespace() || c == ';');
        for entry in self.doc.entries.iter().filter(|e| e.owner == key) {
            if !clear(cursor..entry.span.start)
                || !matches!(entry.assignment(s)?.0, "label" | "color" | "shape")
            {
                return None;
            }
            cursor = entry.span.end;
        }
        if !clear(cursor..section.body.end) {
            return None;
        }
        let r = section.span();
        if ["/*", "//", "# "].iter().any(|v| s[r.clone()].contains(v)) {
            return None;
        }
        Some(
            Entry {
                span: r,
                ..Default::default()
            }
            .removable(s),
        )
    }
}

impl Graph {
    pub(in crate::text_editor::builder::graph) fn add_member(
        &self,
        s: &str,
        m: &Regions,
        id: &str,
        after: Option<usize>,
    ) -> String {
        let target = m.active.or_else(|| after.and_then(|i| m.owners[i].area));
        let node = self.declare(id, self.name.trim());
        let mut edits = vec![m.append(s, target, node.trim())];
        if let Some(i) = after {
            let link = self.relation(&self.nodes[i].id, id);
            edits.insert(0, m.append(s, None, link.trim()));
        }
        patches(s, edits)
    }
}
