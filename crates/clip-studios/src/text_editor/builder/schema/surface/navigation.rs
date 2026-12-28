use super::*;

impl Schema {
    pub(super) fn keyboard(&mut self, s: &str, key: Key, view: &mut View) -> Option<String> {
        if self.mode != Mode::Inspect || self.draft != self.original {
            return None;
        }
        let pick = self.board.selected;
        match key {
            Key::F2 | Key::Enter => self.focus = pick.is_some(),
            Key::Insert => {
                if let Some(Pick::Port(p)) = pick {
                    self.start_member(p.node, false);
                } else {
                    self.begin(Mode::AddCard);
                }
            }
            Key::Delete => {
                if let Some(Pick::Port(Port { node, row: None })) = pick {
                    if self.document.groups[node].declaration.is_some() {
                        self.begin(Mode::RemoveCard(node));
                    } else {
                        self.notice =
                            Some("Only isolated declarations can be removed here.".into());
                    }
                } else {
                    return self.delete(s, view);
                }
            }
            _ => {
                if let Some(target) = self.step(key) {
                    self.select(s, Some(target));
                    self.board.reveal = true;
                }
            }
        }
        None
    }

    fn step(&self, key: Key) -> Option<Pick> {
        let doc = &self.document;
        if doc.groups.is_empty() {
            return None;
        }
        let Some(selection) = self.board.selected else {
            return Some(0.into());
        };
        let next = |i: usize, n: usize| {
            if matches!(key, Key::ArrowRight | Key::ArrowDown) {
                (i + 1) % n
            } else {
                (i + n - 1) % n
            }
        };
        Some(match selection {
            Pick::Link(i) => {
                let e = &doc.links[i];
                match key {
                    Key::ArrowLeft => Pick::Port(e.from),
                    Key::ArrowRight => Pick::Port(e.to),
                    _ => Pick::Link(next(i, doc.links.len())),
                }
            }
            Pick::Port(p) if matches!(key, Key::ArrowLeft | Key::ArrowRight) => {
                next(p.node, doc.groups.len()).into()
            }
            Pick::Port(p) => {
                let count = doc.groups[p.node].fields.len();
                let i = next(p.row.map_or(0, |n| n + 1), count + 1);
                Pick::Port(Port {
                    node: p.node,
                    row: i.checked_sub(1),
                })
            }
        })
    }

    pub(in super::super) fn start_member(&mut self, i: usize, method: bool) {
        if matches!(self.document.groups[i].insertion, Insertion::Locked) {
            self.notice = Some("Use Source for additions inside this declaration.".into());
            return;
        }
        self.begin(Mode::AddMember(i));
        self.draft.method = method;
        if method {
            self.draft.kind = "void".into();
        }
    }

    pub(super) fn removable(&self, p: Port) -> Option<Range<usize>> {
        let m = self.member(p)?;
        if m.flags.primary
            || !m.references.is_empty()
            || (self.language != Network && self.linked(p))
        {
            return None;
        }
        if !self.language.class() && self.document.groups[p.node].fields.len() <= 1 {
            return None;
        }
        m.remove.clone()
    }

    pub(super) fn delete(&self, s: &str, view: &mut View) -> Option<String> {
        match self.board.selected? {
            Pick::Link(i) => self.remove_link(s, i),
            Pick::Port(p) => {
                let span = self.removable(p)?;
                view.field_focus = Some(p.node.into());
                Some(replace(s, span, ""))
            }
        }
    }

    pub(super) fn move_row(
        &self,
        s: &str,
        view: &mut View,
        p: Port,
        step: isize,
    ) -> Option<String> {
        let next = self.move_member(s, p, step)?;
        view.field_focus = Some(row(p.node, p.row?.checked_add_signed(step)?));
        Some(next)
    }
}
