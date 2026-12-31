//! Bounded index of one Part 21 DATA section. Keep record slices borrowed,
//! only interpreting fields that are reachable from a shape representation.
use std::{
    cell::Cell,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) type Id = usize;
pub(super) struct Index<'a> {
    records: Vec<&'a str>,
    pub shapes: Vec<Id>,
    pub links: Vec<Id>,
    remaining: Cell<usize>,
    cancel: &'a AtomicBool,
}

#[derive(Clone, Copy)]
pub(super) struct Entity<'a> {
    pub kind: &'a str,
    pub args: &'a str,
}

impl<'a> Entity<'a> {
    pub fn new(record: &'a str) -> Option<Self> {
        let (kind, rest) = record.split_once('(')?;
        Some(Self {
            kind: kind.trim_end(),
            args: rest.strip_suffix(')')?.trim(),
        })
    }
    pub fn expect(self, kind: &str) -> Option<&'a str> {
        (self.kind == kind).then_some(self.args)
    }
    // Complex entities group several named attributes inside a single record.
    pub fn field(self, name: &str) -> Option<&'a str> {
        let mut s = self.expect("")?;
        while !s.is_empty() {
            let (tag, body) = s.split_once('(')?;
            let i = closing(body)?;
            if tag.trim() == name {
                return Some(body[..i].trim());
            }
            s = body[i + 1..].trim_start();
        }
        None
    }
    pub fn first(self) -> Option<Id> {
        refs(self.args).next()
    }
    pub fn forward(self) -> Option<bool> {
        match self.args.rsplit_once(',')?.1.trim() {
            ".T." => Some(true),
            ".F." => Some(false),
            _ => None,
        }
    }
}

// Ignore label contents, including escaped apostrophes and embedded '#'.
pub(super) fn refs(mut s: &str) -> impl Iterator<Item = Id> + '_ {
    std::iter::from_fn(move || {
        loop {
            let i = s
                .as_bytes()
                .iter()
                .position(|b| matches!(b, b'#' | b'\''))?;
            let quote = s.as_bytes()[i] == b'\'';
            s = &s[i + 1..];
            if quote {
                s = &s[s.find('\'')? + 1..];
                continue;
            }
            let n = s
                .as_bytes()
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            // An invalid reference must fail lookup, not terminate a list
            // early and make an incomplete shell appear self-contained.
            let id = s[..n].parse().unwrap_or(0);
            s = &s[n..];
            return Some(id);
        }
    })
}

fn closing(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote = false;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'\'' => quote = !quote,
            b'(' if !quote => depth += 1,
            b')' if !quote && depth == 0 => return Some(i),
            b')' if !quote => depth -= 1,
            _ => {}
        }
    }
    None
}

fn statement<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let mut s = rest.trim_start();
    while let Some(comment) = s.strip_prefix("/*") {
        s = comment.split_once("*/")?.1.trim_start();
    }
    let mut quote = false;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'\'' => quote = !quote,
            b';' if !quote => {
                *rest = &s[i + 1..];
                return Some(s[..i].trim_end());
            }
            b'/' if !quote => return None,
            _ => {}
        }
    }
    None
}

impl<'a> Index<'a> {
    pub fn read(bytes: &'a [u8], cancel: &'a AtomicBool) -> Option<Self> {
        let mut rest = data_section(bytes)?;
        let max_id = (bytes.len() / 4).clamp(4096, 800_000);
        let mut db = Self {
            records: Vec::with_capacity((bytes.len() / 40).min(max_id)),
            shapes: Vec::new(),
            links: Vec::new(),
            remaining: Cell::new(64 << 20),
            cancel,
        };
        loop {
            let text = statement(&mut rest)?;
            if text == "ENDSEC" {
                break;
            }
            let (key, record) = text.strip_prefix('#')?.split_once('=')?;
            let id = key.trim().parse::<Id>().ok()?;
            db.add(id, record.trim_start(), max_id)?;
        }
        (statement(&mut rest)? == "END-ISO-10303-21"
            && !db.shapes.is_empty()
            && rest.trim().is_empty())
        .then_some(db)
    }

    fn add(&mut self, id: Id, record: &'a str, limit: usize) -> Option<()> {
        if id == 0 || id > limit || self.cancel.load(Ordering::Relaxed) {
            return None;
        }
        if id >= self.records.len() {
            self.records.resize(id + 1, "")
        }
        if !self.records[id].is_empty() {
            return None;
        }
        if record.len() > 1 << 20 || self.shapes.len() > 4096 || self.links.len() > 4096 {
            return None;
        }
        self.records[id] = record;
        let item = Entity::new(record)?;
        match item.kind {
            "SHAPE_REPRESENTATION"
            | "ADVANCED_BREP_SHAPE_REPRESENTATION"
            | "MANIFOLD_SURFACE_SHAPE_REPRESENTATION"
            | "FACETED_BREP_SHAPE_REPRESENTATION" => self.shapes.push(id),
            "SHAPE_REPRESENTATION_RELATIONSHIP" => self.links.push(id),
            "" if item.args.starts_with("REPRESENTATION_RELATIONSHIP") => self.links.push(id),
            // Do not display instances without their positioning transform.
            "MAPPED_ITEM" | "REPRESENTATION_MAP" => return None,
            "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION" => {}
            kind if kind.ends_with("_SHAPE_REPRESENTATION") => return None,
            _ => {}
        }
        Some(())
    }

    pub fn get(&self, id: Id) -> Option<Entity<'a>> {
        let record = *self.records.get(id)?;
        // Charge repeated visits too. Aliased references can otherwise amplify
        // a small input into a graph requiring unbounded traversal.
        self.remaining
            .set(self.remaining.get().checked_sub(record.len() + 32)?);
        if self.cancel.load(Ordering::Relaxed) {
            return None;
        }
        Entity::new(record)
    }
}

fn data_section(bytes: &[u8]) -> Option<&str> {
    let mut rest = std::str::from_utf8(bytes)
        .ok()?
        .trim_start_matches('\u{feff}');
    if statement(&mut rest)? != "ISO-10303-21" || statement(&mut rest)? != "HEADER" {
        return None;
    }
    while statement(&mut rest)? != "ENDSEC" {}
    if statement(&mut rest)? != "DATA" {
        return None;
    }
    Some(rest)
}
