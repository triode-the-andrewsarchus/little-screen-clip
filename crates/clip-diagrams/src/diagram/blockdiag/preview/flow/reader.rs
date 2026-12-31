use super::*;
use attributes::portrait;

type Options<'a> = Vec<(&'a str, Option<&'a str>)>;

impl<'a> Flow<'a> {
    pub(super) fn read(s: &'a str, doc: &'a Document) -> Option<Self> {
        let activity = doc.sections[0].heading.term(s, 0)? == "actdiag";
        let mut settings = Settings::default();
        let mut vertical = activity;
        for e in doc.entries.iter().filter(|e| e.owner == 0) {
            if let Some((k, v)) = assignment(s, e) {
                if k == "orientation" {
                    vertical = portrait(v)?;
                } else {
                    settings.set(k, v)?;
                }
            }
        }
        if activity && !vertical {
            return None;
        }
        let mut root = Block::group("", 0, &settings);
        root.portrait = vertical;
        let mut g = Self {
            settings,
            activity,
            blocks: vec![root],
            edges: vec![],
            lanes: vec![],
            classes: vec![],
            remaining_links: 1024,
        };
        g.section(s, doc, 0, 0, None)?;
        if activity && g.lanes.is_empty() {
            g.lane("");
        }
        (g.blocks.len() > 1).then_some(g)
    }

    fn section(
        &mut self,
        s: &'a str,
        doc: &'a Document,
        owner: usize,
        parent: usize,
        lane: Option<usize>,
    ) -> Option<()> {
        for item in statements(doc, owner) {
            match item {
                Statement::Block(i) if lane.is_none() => self.subsection(s, doc, i, parent)?,
                Statement::Block(_) => return None,
                Statement::Item(e) if e.assignment(s).is_some() => {
                    let (k, v) = assignment(s, e)?;
                    self.attribute(parent, lane, k, v)?;
                }
                Statement::Item(e) if e.term(s, 0) == Some("class") => self.class(s, e)?,
                Statement::Item(e) => self.statement(s, e, parent, lane)?,
            }
        }
        Some(())
    }

    fn attribute(&mut self, parent: usize, lane: Option<usize>, k: &str, v: &'a str) -> Option<()> {
        if let Some(i) = lane {
            match k {
                "label" => self.lanes[i].label = v,
                "color" => self.lanes[i].fill = color(v)?,
                _ => return None,
            }
        } else if parent != 0 {
            let b = &mut self.blocks[parent];
            match k {
                "label" | "color" => b.node.set(k, v)?,
                "orientation" => b.portrait = portrait(v)?,
                "shape" if v == "line" => b.border = true,
                _ => return None,
            }
        }
        Some(())
    }

    fn subsection(&mut self, s: &'a str, doc: &'a Document, i: usize, parent: usize) -> Option<()> {
        let head = &doc.sections[i].heading;
        if head.append.is_some() || head.terms.len() > 2 {
            return None;
        }
        let id = if head.terms.len() == 2 {
            name(s, head, 1)?
        } else {
            ""
        };
        match head.term(s, 0)? {
            "lane" if self.activity => {
                let lane = self.lane(id);
                self.section(s, doc, i, parent, Some(lane))
            }
            "group" if !self.activity => {
                if !doc
                    .entries
                    .iter()
                    .any(|e| doc.sections[i].body.contains(&e.span.start))
                {
                    return Some(());
                }
                let child = self.group(id, parent)?;
                self.section(s, doc, i, child, None)
            }
            _ => None,
        }
    }

    fn lane(&mut self, label: &'a str) -> usize {
        let i = self.lanes.len();
        self.lanes.push(Lane {
            label,
            fill: "#ffff99",
            area: Box2::default(),
        });
        i
    }

    fn group(&mut self, id: &'a str, parent: usize) -> Option<usize> {
        if !id.is_empty()
            && let Some(&i) = self.blocks[parent].members.iter().find(|&&i| {
                let b = &self.blocks[i];
                b.kind == Kind::Group && b.node.id == id
            })
        {
            return Some(i);
        }
        self.insert(Block::group(id, parent, &self.settings))
    }

    fn insert(&mut self, block: Block<'a>) -> Option<usize> {
        let i = self.blocks.len();
        if i > u128::BITS as usize {
            return None;
        }
        self.blocks[block.parent].members.push(i);
        self.blocks.push(block);
        Some(i)
    }

    fn member(&mut self, id: &'a str, parent: usize, lane: Option<usize>) -> Option<usize> {
        let existing = self
            .blocks
            .iter()
            .position(|b| b.kind != Kind::Group && b.node.id == id);
        let i = if let Some(i) = existing {
            self.adopt(i, parent)?;
            i
        } else {
            self.insert(Block::new(id, parent, &self.settings))?
        };
        if let Some(n) = lane
            && self.blocks[i].lane.replace(n).is_some_and(|old| old != n)
        {
            return None;
        }
        Some(i)
    }

    // A later declaration inside a group moves a previously referenced
    // node into it. Outer references never pull a node out again.
    fn adopt(&mut self, i: usize, parent: usize) -> Option<()> {
        let old = self.blocks[i].parent;
        if old == parent || self.child_of(parent, old).is_some() {
            return Some(());
        }
        let child = self.child_of(old, parent)?;
        let members = &mut self.blocks[old].members;
        members.retain(|&j| j != child);
        let slot = members.iter_mut().find(|j| **j == i)?;
        *slot = child;
        self.blocks[parent].members.push(i);
        self.blocks[i].parent = parent;
        Some(())
    }

    fn class(&mut self, s: &'a str, e: &'a Entry) -> Option<()> {
        if e.terms.len() != 2 || e.append.is_none() {
            return None;
        }
        attributes::validate_class(&options(s, e)?)?;
        self.classes.push((name(s, e, 1)?, e));
        Some(())
    }

    fn attributes(&self, s: &'a str, e: &Entry) -> Option<Options<'a>> {
        let mut attrs = Vec::new();
        for (k, v) in read_options(s, e, true)? {
            if k == "class" {
                let id = v?;
                let (_, class) = self.classes.iter().rev().find(|(name, _)| *name == id)?;
                attrs.extend(options(s, class)?);
            } else {
                attrs.push((k, v));
            }
        }
        (attrs.len() <= 32).then_some(attrs)
    }

    fn statement(
        &mut self,
        s: &'a str,
        e: &Entry,
        mut parent: usize,
        lane: Option<usize>,
    ) -> Option<()> {
        let mut attrs = self.attributes(s, e)?;
        if let Some(j) = attrs.iter().position(|a| a.0 == "group") {
            if self.activity || e.terms.len() != 1 {
                return None;
            }
            parent = self.group(attrs.remove(j).1?, parent)?;
        }
        let mut k = 0;
        let mut from = self.nodes(s, e, &mut k, parent, lane)?;
        if k == e.terms.len() {
            for i in from {
                self.blocks[i].apply(&attrs, self.settings.namespace)?;
            }
            return Some(());
        }
        while let Some(arrow) = e.term(s, k) {
            k += 1;
            let to = self.nodes(s, e, &mut k, parent, lane)?;
            self.link_sets(&from, &to, arrow, &attrs)?;
            from = to;
        }
        Some(())
    }

    fn link_sets(
        &mut self,
        from: &[usize],
        to: &[usize],
        arrow: &str,
        attrs: &Options<'a>,
    ) -> Option<()> {
        // Repeated endpoints can expand many more pairs than the
        // final edge count. Charge those even if they deduplicate.
        self.remaining_links = self.remaining_links.checked_sub(from.len() * to.len())?;
        for &a in from {
            for &b in to {
                self.link(a, b, arrow, attrs)?;
            }
        }
        Some(())
    }

    fn nodes(
        &mut self,
        s: &'a str,
        e: &Entry,
        k: &mut usize,
        parent: usize,
        lane: Option<usize>,
    ) -> Option<Vec<usize>> {
        let mut result = Vec::new();
        loop {
            result.push(self.member(name(s, e, *k)?, parent, lane)?);
            *k += 1;
            if e.term(s, *k) != Some(",") {
                return Some(result);
            }
            if result.len() >= 16 {
                return None;
            }
            *k += 1;
        }
    }

    fn link(&mut self, a: usize, b: usize, arrow: &str, attrs: &Options<'a>) -> Option<()> {
        let i = if let Some(i) = self.edges.iter().position(|e| e.a == a && e.b == b) {
            i
        } else {
            let i = self.edges.len();
            if i >= 256 {
                return None;
            }
            self.edges.push(Edge {
                a,
                b,
                heads: (false, false),
                folded: false,
                label: "",
                color: self.settings.line,
                dash: "none",
                thick: false,
                tip: Tip::Arrow,
                hidden: false,
            });
            i
        };
        let edge = &mut self.edges[i];
        edge.direction(arrow)?;
        for &(k, v) in attrs {
            edge.set(k, v)?;
        }
        Some(())
    }
}
