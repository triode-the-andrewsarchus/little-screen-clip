use super::*;

impl<'a> Sequence<'a> {
    pub(super) fn read(s: &'a str, doc: &'a Document) -> Option<Self> {
        let mut seq = Self {
            people: Vec::new(),
            events: Vec::new(),
            groups: Vec::new(),
            fragments: Vec::new(),
            classes: Vec::new(),
            size: 11,
            spacing: 192,
            activation: true,
        };
        seq.section(s, doc, 0, 0)?;
        (!seq.people.is_empty()).then_some(seq)
    }

    fn section(&mut self, s: &'a str, doc: &'a Document, owner: usize, depth: i32) -> Option<()> {
        for item in statements(doc, owner) {
            match item {
                Statement::Block(i) => self.block(s, doc, i, depth)?,
                Statement::Item(e) if e.terms.len() == 1 => self.single(s, e)?,
                Statement::Item(e) if owner == 0 && e.term(s, 0) == Some("class") => {
                    self.class(s, e)?
                }
                Statement::Item(e) if e.assignment(s).is_some() => {
                    let (key, v) = assignment(s, e)?;
                    self.setting(key, v, owner)?;
                }
                Statement::Item(e) => self.messages(s, doc, e, None, depth)?,
            }
            if self.events.len() > 256 {
                return None;
            }
        }
        Some(())
    }

    // Validate definitions even when the diagram never applies the class.
    fn class(&mut self, s: &'a str, e: &'a Entry) -> Option<()> {
        if e.terms.len() != 2 || e.append.is_none() {
            return None;
        }
        for (key, v) in options(s, e)? {
            match (key, v?) {
                ("color", c) => {
                    color(c)?;
                }
                ("fontsize", size) => {
                    number(size, 6, 28)?;
                }
                ("style", "dashed") => {}
                _ => return None,
            }
        }
        self.classes.push((name(s, e, 1)?, e));
        Some(())
    }

    fn setting(&mut self, key: &str, v: &'a str, owner: usize) -> Option<()> {
        match (owner, key, v) {
            (0, "default_fontsize", v) => self.size = number(v, 6, 28)?,
            (0, "edge_length", v) => self.spacing = number(v, 128, 512)?,
            (0, "activation", "none") => self.activation = false,
            (_, "color", v) => {
                self.fragments
                    .iter_mut()
                    .find(|f| f.section == owner)?
                    .color = color(v)?
            }
            _ => return None,
        }
        Some(())
    }

    fn single(&mut self, s: &'a str, e: &Entry) -> Option<()> {
        let term = e.term(s, 0)?;
        if term.starts_with("===") || term.starts_with("...") {
            if e.append.is_some() || term.len() < 6 {
                return None;
            }
            let label = term[3..term.len() - 3].trim();
            let label = literal(value(label, 0..label.len()))?;
            self.events.push(Event::Separator {
                label,
                delay: term.starts_with("..."),
            });
            return Some(());
        }
        self.participant(s, e)?;
        Some(())
    }

    fn person(&mut self, id: &'a str) -> Option<usize> {
        let index = self.people.len();
        if let Some(i) = self.people.iter().position(|p| p.node.id == id) {
            return Some(i);
        }
        if index >= 48 {
            return None;
        }
        self.people.push(Participant {
            node: Node::new(id),
            active: false,
            size: None,
            header: Box2 {
                x: 0,
                y: 40,
                w: 128,
                h: 40,
            },
        });
        Some(index)
    }

    fn participant(&mut self, s: &'a str, e: &Entry) -> Option<usize> {
        if e.terms.len() != 1 {
            return None;
        }
        let i = self.person(name(s, e, 0)?)?;
        let p = &mut self.people[i];
        for (key, val) in options(s, e)? {
            match key {
                "activated" if val.is_none() => p.active = true,
                "width" => p.header.w = number(val?, 128, 512)?,
                "fontsize" => p.size = Some(number(val?, 6, 28)?),
                _ => p.node.set(key, val?)?,
            }
        }
        Some(i)
    }

    fn block(&mut self, s: &'a str, doc: &'a Document, i: usize, depth: i32) -> Option<()> {
        let head = &doc.sections[i].heading;
        match head.term(s, 0)? {
            "group" if depth == 0 && head.append.is_none() && head.terms.len() == 1 => {
                self.group(s, doc, i)
            }
            kind @ ("loop" | "alt") if head.append.is_none() && head.terms.len() <= 2 => {
                if head.terms.len() == 2 {
                    name(s, head, 1)?;
                }
                self.fragment(s, doc, i, kind, depth)
            }
            _ => self.messages(s, doc, head, Some(i), depth),
        }
    }

    fn group(&mut self, s: &'a str, doc: &'a Document, i: usize) -> Option<()> {
        let mut g = Group {
            members: self.people.len()..self.people.len(),
            label: "",
            fill: "#f39800",
        };
        for stmt in statements(doc, i) {
            let Statement::Item(e) = stmt else {
                return None;
            };
            if let Some((key, v)) = assignment(s, e) {
                match key {
                    "color" => g.fill = color(v)?,
                    "label" => g.label = v,
                    _ => return None,
                }
            } else {
                let next = self.people.len();
                if self.participant(s, e)? != next {
                    return None;
                }
            }
        }
        g.members.end = self.people.len();
        if g.members.is_empty() {
            return None;
        }
        self.groups.push(g);
        Some(())
    }

    fn fragment(
        &mut self,
        s: &'a str,
        doc: &'a Document,
        i: usize,
        kind: &'a str,
        depth: i32,
    ) -> Option<()> {
        if depth >= 4 {
            return None;
        }
        let start = self.events.len();
        let index = self.fragments.len();
        self.fragments.push(Fragment {
            section: i,
            kind,
            events: start..start,
            color: "black",
            left: usize::MAX,
            right: 0,
            depth,
        });
        self.section(s, doc, i, depth + 1)?;
        if start == self.events.len() {
            return None;
        }
        let block = &mut self.fragments[index];
        block.events.end = self.events.len();
        for e in &self.events[start..] {
            let Event::Message(m) = e else {
                return None;
            };
            block.left = block.left.min(m.left());
            block.right = block.right.max(m.right());
        }
        Some(())
    }

    fn messages(
        &mut self,
        s: &'a str,
        doc: &'a Document,
        e: &Entry,
        body: Option<usize>,
        depth: i32,
    ) -> Option<()> {
        if !(3..=129).contains(&e.terms.len()) || e.terms.len().is_multiple_of(2) {
            return None;
        }
        let mut a = self.person(name(s, e, 0)?)?;
        let mut replies = Vec::new();
        for k in (1..e.terms.len()).step_by(2) {
            let b = self.person(name(s, e, k + 1)?)?;
            let arrow = e.term(s, k)?;
            let mut m = Message::new(a, b, arrow, s, e, &self.classes)?;
            if !m.back {
                self.events.push(Event::Message(m));
            }
            if arrow == "=>" {
                m.back = true;
                m.dashed = true;
                m.label = m.reply;
                m.notes = ["", ""];
            }
            if m.back {
                replies.push(Event::Message(m));
            }
            a = b;
        }
        if let Some(i) = body {
            self.section(s, doc, i, depth)?;
        }
        self.events.extend(replies.into_iter().rev());
        Some(())
    }
}

impl<'a> Message<'a> {
    fn new(
        a: usize,
        b: usize,
        arrow: &str,
        s: &'a str,
        e: &Entry,
        classes: &[(&'a str, &Entry)],
    ) -> Option<Self> {
        if !matches!(
            arrow,
            "=>" | "->" | "-->" | "->>" | "-->>" | "<-" | "<--" | "<<-" | "<<--"
        ) {
            return None;
        }
        let mut m = Self {
            a,
            b,
            back: arrow.starts_with('<'),
            dashed: arrow.contains("--"),
            open: arrow.contains(">>") || arrow.contains("<<"),
            label: "",
            reply: "",
            color: "black",
            notes: ["", ""],
            size: None,
            activate: a != b || arrow == "=>",
            diagonal: false,
            failed: false,
        };
        m.configure(s, e, classes)?;
        Some(m)
    }

    fn configure(&mut self, s: &'a str, e: &Entry, classes: &[(&'a str, &Entry)]) -> Option<()> {
        for (key, val) in read_options(s, e, true)? {
            if key == "class" {
                let name = val?;
                let (_, entry) = classes.iter().rev().find(|(id, _)| *id == name)?;
                for (k, v) in read_options(s, entry, true)? {
                    self.set(k, v)?;
                }
            } else {
                self.set(key, val)?;
            }
        }
        if self.a == self.b && (self.diagonal || self.failed)
            || self.failed && self.notes != ["", ""]
        {
            return None;
        }
        Some(())
    }

    fn set(&mut self, k: &str, v: Option<&'a str>) -> Option<()> {
        match (k, v) {
            ("label", Some(text)) => self.label = text,
            ("return", Some(text)) => self.reply = text,
            ("leftnote", Some(text)) => self.notes[0] = text,
            ("note" | "rightnote", Some(text)) => self.notes[1] = text,
            ("color", Some(text)) => self.color = color(text)?,
            ("fontsize", Some(text)) => self.size = Some(number(text, 6, 28)?),
            ("style", Some("dashed")) => self.dashed = true,
            ("diagonal", None) => self.diagonal = true,
            ("activate", None) => self.activate = true,
            ("noactivate", None) => self.activate = false,
            ("failed", None) => {
                self.failed = true;
                self.activate = false;
            }
            _ => return None,
        }
        Some(())
    }
}
