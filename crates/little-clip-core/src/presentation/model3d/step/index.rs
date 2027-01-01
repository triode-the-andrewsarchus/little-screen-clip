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
        let i = memchr::memchr(b'(', record.as_bytes())?;
        let (kind, rest) = (&record[..i], &record[i + 1..]);
        Some(Self {
            kind: kind.trim_ascii_end(),
            args: rest.strip_suffix(')')?.trim_ascii(),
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
            if tag.trim_ascii() == name {
                return Some(body[..i].trim_ascii());
            }
            s = body[i + 1..].trim_ascii_start();
        }
        None
    }
    pub fn first(self) -> Option<Id> {
        refs(self.args).next()
    }
    pub fn forward(self) -> Option<bool> {
        match self.args.rsplit_once(',')?.1.trim_ascii() {
            ".T." => Some(true),
            ".F." => Some(false),
            _ => None,
        }
    }
}

// Ignore label contents, including escaped apostrophes and embedded '#'.
pub(super) fn refs(mut s: &str) -> impl Iterator<Item = Id> + '_ {
    // Most topology records start with an empty label.
    s = s.strip_prefix("'',").unwrap_or(s);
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

fn statement<'a>(rest: &mut &'a str, header: bool) -> Option<&'a str> {
    let mut s = rest.trim_ascii_start();
    while let Some(comment) = s.strip_prefix("/*") {
        s = comment.split_once("*/")?.1.trim_ascii_start();
    }
    // Each delimiter is ASCII and therefore a UTF-8 boundary. Skip quoted
    // text in pairs, including the two adjacent quotes of an escaped quote.
    let mut start = 0;
    loop {
        let i = start + memchr::memchr3(b';', b'\'', b'/', &s.as_bytes()[start..])?;
        match s.as_bytes()[i] {
            b';' => {
                *rest = &s[i + 1..];
                return Some(s[..i].trim_ascii_end());
            }
            b'\'' => {
                start = i + 1;
                start += memchr::memchr(b'\'', &s.as_bytes()[start..])? + 1;
            }
            // STEP Tools inserts field descriptions between arguments.
            // Only skip these in the header, whose fields are not consumed
            // here. Topology references must never see comment contents.
            b'/' if header => {
                let body = s[i..].strip_prefix("/*")?;
                start = i + 2 + body.find("*/")? + 2;
            }
            _ => return None,
        }
    }
}

/// Only report totals for a complete, single physical DATA section.
pub(super) fn visit<'a>(
    bytes: &'a [u8],
    mut record: impl FnMut(Id, &'a str) -> Option<()>,
) -> Option<()> {
    let mut rest = data_section(bytes)?;
    loop {
        let text = statement(&mut rest, false)?;
        if text == "ENDSEC" {
            return (statement(&mut rest, false)? == "END-ISO-10303-21"
                && rest.trim_ascii().is_empty())
            .then_some(());
        }
        let (id, value) = text.strip_prefix('#')?.split_once('=')?;
        record(id.trim_ascii().parse().ok()?, value.trim_ascii_start())?;
    }
}

impl<'a> Index<'a> {
    pub fn read(bytes: &'a [u8], cancel: &'a AtomicBool) -> Option<Self> {
        let max_id = (bytes.len() / 4).clamp(4096, 800_000);
        let mut db = Self {
            records: Vec::with_capacity((bytes.len() / 40).min(max_id)),
            shapes: Vec::new(),
            links: Vec::new(),
            remaining: Cell::new(64 << 20),
            cancel,
        };
        visit(bytes, |id, record| db.add(id, record, max_id))?;
        (!db.shapes.is_empty()).then_some(db)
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
    if statement(&mut rest, false)? != "ISO-10303-21" || statement(&mut rest, false)? != "HEADER" {
        return None;
    }
    while statement(&mut rest, true)? != "ENDSEC" {}
    if statement(&mut rest, false)? != "DATA" {
        return None;
    }
    Some(rest)
}

#[test]
fn scan_ignores_string_punctuation_but_never_crosses_unclosed_quotes() {
    let mut input = "/*;*/#1=LABEL('α''β;#2027/γ',#3);#2=FOO('');";
    let label = statement(&mut input, false).unwrap();
    assert_eq!(refs(label).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(statement(&mut input, false), Some("#2=FOO('')"));
    assert!(input.is_empty());
    assert!(statement(&mut "#3=LABEL('never closes);", false).is_none());
    assert!(statement(&mut "#3=LABEL(/* hidden */'x');", false).is_none());
}

#[test]
fn commented_header_skips_fake_delimiters_without_admitting_commented_data() {
    let input = b"ISO-10303-21; HEADER;
        FILE_DESCRIPTION(/* ENDSEC; DATA; #41 = ' */('A/*;*/B'), /* level */'2;1');
        ENDSEC; DATA; #7=SHAPE_REPRESENTATION('',(),#20); ENDSEC; END-ISO-10303-21;";
    let cancel = AtomicBool::new(false);
    let db = Index::read(input, &cancel).unwrap();
    assert_eq!(db.shapes, [7]);
    assert!(data_section(b"ISO-10303-21; HEADER; FILE_NAME(/* unclosed); ENDSEC; DATA;").is_none());
    let commented = b"ISO-10303-21; HEADER; ENDSEC; DATA;
        #7=SHAPE_REPRESENTATION('',(/* #8 */),#20); ENDSEC; END-ISO-10303-21;";
    assert!(Index::read(commented, &cancel).is_none());
}
