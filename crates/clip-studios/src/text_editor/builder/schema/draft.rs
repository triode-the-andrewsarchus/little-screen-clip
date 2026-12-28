//! Editable inspector state lives for a single selection. Cancelling or
//! rejecting a proposal never discards source text or changes the canvas.
use super::*;

impl Draft {
    pub(super) fn new(language: Language) -> Self {
        Self {
            style: language.relations()[0].1.into(),
            kind: language.types()[0].into(),
            group_kind: "class",
            visibility: "+",
            ..Self::default()
        }
    }

    fn group(&mut self, s: &str, g: &Group) {
        self.name = g.references.first().map_or_else(
            || g.key.clone(),
            |r| s[edits::inner(s, r.clone())].to_owned(),
        );
        if let Some(slot) = &g.alias {
            self.alias = s[slot.clone()].into();
        }
        if g.address.is_some() {
            self.address.clone_from(&g.description);
        }
    }

    fn field(&mut self, s: &str, m: &Member) {
        self.member.clone_from(&m.name);
        self.kind.clone_from(&m.kind);
        self.host_address.clone_from(&m.kind);
        self.flags = m.flags;
        if let Options::Db(info) = &m.options {
            self.column.clone_from(&info.values);
        }
        self.method = m.is_method();
        if let Some(sig) = &m.signature {
            self.visibility = sig.access;
            self.modifier = sig.marker.kind;
            if let Some(range) = &sig.parameters {
                self.parameters = s[range.clone()].into();
            }
        }
        if let Options::Er {
            note: Some(range), ..
        } = &m.options
        {
            self.note = s[range.clone()].into();
        }
    }
    fn link(&mut self, e: &Link) {
        self.style.clone_from(&e.style);
        self.label.clone_from(&e.label);
        self.values.clone_from(&e.values);
        self.targets = [Some(e.from), Some(e.to)];
    }
}

impl Schema {
    pub(super) fn select(&mut self, s: &str, pick: Option<Pick>) {
        self.mode = Mode::Inspect;
        self.choosing = None;
        self.notice = None;
        self.focus = false;
        self.board.connect = None;
        self.board.selected = pick;
        let mut draft = Draft::new(self.language);
        match pick {
            Some(Pick::Port(port)) => {
                draft.group(s, &self.document.groups[port.node]);
                if let Some(m) = self.member(port) {
                    draft.field(s, m);
                }
            }
            Some(Pick::Link(i)) => draft.link(&self.document.links[i]),
            None => (),
        }
        self.original = draft.clone();
        self.draft = draft;
    }
    pub(super) fn begin(&mut self, mode: Mode) {
        self.board.cancel();
        self.choosing = None;
        self.notice = None;
        self.mode = mode;
        self.focus = mode != Mode::AddLink;
        self.draft = Draft::new(self.language);
        self.draft.style.clone_from(&self.drag_style);
        if mode == Mode::Find {
            self.query.clear();
        }
        if mode == Mode::AddLink {
            self.layout.moving = false;
            if let Some(Pick::Port(p)) = self.board.selected {
                self.pick_target(0, p);
            }
        }
    }
    pub(super) fn pick_target(&mut self, side: usize, mut p: Port) {
        if !self.language.needs_field(side) {
            p.row = None;
        }
        self.draft.targets[side] = Some(p);
        self.choosing = None;
        self.notice = None;
    }

    pub(super) fn submit(&mut self, next: Revision) -> Option<String> {
        match next {
            Ok(next) => {
                self.notice = None;
                Some(next)
            }
            Err(msg) => {
                self.notice = Some(msg.into());
                None
            }
        }
    }
}

impl Language {
    pub(super) fn needs_field(self, side: usize) -> bool {
        self == Db || (self == Network && side == 0)
    }
}
impl Schema {
    /// Dropping a key on a table header prepares a new referencing column.
    /// The user can change its name and options before either is committed.
    pub(super) fn reference_field(&mut self, reference: Port, target: usize) {
        self.start_member(target, false);
        if self.mode != Mode::AddMember(target) {
            return;
        }
        let parent = &self.document.groups[reference.node];
        let table = parent
            .name
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .trim_matches('"');
        let Some(field) = self.member(reference) else {
            return;
        };
        let prefix = format!("{table}_{}", field.name.trim_matches('"')).replace(' ', "_");
        let taken = &self.document.groups[target].fields;
        let mut name = prefix.clone();
        let mut next = 2;
        while taken.iter().any(|m| m.name == name) {
            name = format!("{prefix}_{next}");
            next += 1;
        }
        self.draft.kind = field.kind.clone();
        self.draft.member = name;
        self.draft.reference = Some(reference);
    }
}
