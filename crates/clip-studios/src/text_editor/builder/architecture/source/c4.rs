//! Join the native C4 model to Merman's declaration, endpoint and style
//! spans. Only a completely addressable projection can propose edits.
use super::super::mermaid::{Native, scope};
use super::*;
use clip_diagrams::diagram::mermaid_source::{
    Model as MermaidModel,
    families::c4::{C4DiagramModel, C4Relation, C4Text},
};

const UNCLEAR: &str = "Use Source for C4 calls without a single unambiguous argument list.";
const MISMATCH: &str = "Check C4 aliases, boundaries and relationship endpoints in Source.";
const ORPHAN_STYLE: &str =
    "Put each C4 style directive after the item or relationship it styles in Source.";
const REPEATED: &str =
    "Use Source for repeated C4 declarations or relationships between the same ordered pair.";

type Span = Range<usize>;
struct Symbol {
    tag: String,
    span: Span,
}

struct Call<'a> {
    id: &'a str,
    name: &'a str,
    operator: Span,
    header: Span,
    fields: &'a [Symbol],
}

impl<'a> Call<'a> {
    fn read(s: &'a str, start: usize, end: usize, fields: &'a [Symbol]) -> Result<Self, String> {
        let fields = if fields.first().is_some_and(|p| p.tag == "c4 relation index") {
            &fields[1..]
        } else {
            fields
        };
        let first = fields.first().ok_or(UNCLEAR)?;
        let last = fields.last().ok_or(UNCLEAR)?;
        let prefix = s.get(start..first.span.start).ok_or(UNCLEAR)?;
        let (kind, _) = prefix.split_once('(').ok_or(UNCLEAR)?;
        let name = kind.trim_end();
        let suffix = s.get(last.span.end..end).ok_or(UNCLEAR)?;
        let close = suffix
            .split("%%")
            .next()
            .and_then(|t| t.rfind(')'))
            .ok_or(UNCLEAR)?;
        let header = start..last.span.end + close + 1;
        let tail = s[header.end..end].split("%%").next().unwrap_or("").trim();
        if !matches!(tail, "" | "{") || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(UNCLEAR.into());
        }
        Ok(Self {
            id: &s[first.span.clone()],
            name,
            operator: start..start + name.len(),
            header,
            fields,
        })
    }

    fn options(&self, skip: usize) -> impl Iterator<Item = (&str, Span)> {
        self.fields
            .iter()
            .skip(skip)
            .map(|f| (f.tag.as_str(), f.span.clone()))
    }

    fn argument(&self, tag: &str) -> Result<Span, String> {
        self.fields
            .iter()
            .find(|f| f.tag == tag)
            .map(|f| f.span.clone())
            .ok_or_else(|| UNCLEAR.into())
    }

    fn label(&self, s: &str, tag: &str) -> Result<(String, Span, Fields), String> {
        let label = self.argument(tag)?;
        let end = self.header.end - 1;
        if label.start == 0 || !s[..label.start].ends_with('"') || !s[label.end..].starts_with('"')
        {
            return Err("Use quoted C4 display labels to edit this diagram graphically.".into());
        }
        let fields = optional_fields(s, label.end + 1, end, self.name)?;
        Ok((s[label.clone()].into(), label, fields))
    }

    fn element(&self, s: &str) -> Result<Element, String> {
        let (name, label, fields) = self.label(s, "c4 label")?;
        Ok(Element {
            kind: self.name.into(),
            id: Some(self.id.into()),
            name,
            label: Some(label),
            fields,
            header: self.header.clone(),
            body: None,
            parent: None,
        })
    }

    fn ends(&self) -> Result<[Span; 2], String> {
        let target = match self.fields[0].tag.as_str() {
            "c4 relation source" => "c4 relation target",
            "c4 relation style source" => "c4 relation style target",
            _ => return Err(UNCLEAR.into()),
        };
        Ok([self.fields[0].span.clone(), self.argument(target)?])
    }

    fn relation(
        &self,
        s: &str,
        ids: &BTreeMap<String, usize>,
        native: &C4Relation,
    ) -> Result<Relation, String> {
        let (name, label, fields) = self.label(s, "c4 relation label")?;
        let ends = self.ends()?;
        if s[ends[0].clone()] != native.from_alias || s[ends[1].clone()] != native.to_alias {
            return Err(MISMATCH.into());
        }
        fields.verify(s, &name, &native.label, &native.techn, &native.descr)?;
        let [a, b] = ends.each_ref().map(|r| ids.get(&s[r.clone()]).copied());
        Ok(Relation {
            from: a.ok_or(MISMATCH)?,
            to: b.ok_or(MISMATCH)?,
            ends,
            operator: self.operator.clone(),
            name,
            label: Some(label),
            header: self.header.clone(),
            body: None,
            fields,
        })
    }
}

// Empty quoted arguments have no symbol in Merman. Retain their positions
// alongside named parameters so edits never shift a sprite, tag or link.
static ARG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\A\s*,\s*(?:\$(?<key>[\w]+)\s*=\s*)?"(?<text>(?:[^"\\]|\\.)*)""#).unwrap()
});

pub(super) fn optional_fields(
    s: &str,
    mut at: usize,
    end: usize,
    kind: &str,
) -> Result<Fields, String> {
    let keys: &[&str] = if kind.ends_with("Boundary") {
        &["type"]
    } else if scope(kind) {
        &["type", "descr"]
    } else if kind.starts_with("Person") || kind.starts_with("System") {
        &["descr"]
    } else {
        &["techn", "descr"]
    };
    let mut fields = Fields {
        end: at,
        type_field: scope(kind),
        ..Fields::default()
    };
    let mut seen = BTreeMap::new();
    while !s.get(at..end).ok_or(UNCLEAR)?.trim().is_empty() {
        let Some(args) = ARG.captures(&s[at..end]) else {
            // Keep extra metadata as authored. An opaque argument in the
            // editable positions could change the meaning of an insertion.
            if fields.values.len() >= keys.len() {
                break;
            }
            return Err(UNCLEAR.into());
        };
        let index = fields.values.len();
        fields.named |= args.name("key").is_some();
        let key = args
            .name("key")
            .map(|k| k.as_str())
            .or_else(|| keys.get(index).copied());
        if let Some(key) = key
            && keys.contains(&key)
            && seen.insert(key, index).is_some()
        {
            return Err(UNCLEAR.into());
        }
        fields
            .values
            .push(span(args.name("text").ok_or(UNCLEAR)?, at));
        at += args.get(0).ok_or(UNCLEAR)?.end();
        fields.end = at;
    }
    fields.assign_metadata(keys, &seen);
    Ok(fields)
}

impl Fields {
    fn assign_metadata(&mut self, keys: &[&str], seen: &BTreeMap<&str, usize>) {
        // Mermaid accepts $techn and $descr when either position is missing.
        // Appending is safe only when there is space in the macro's signature.
        let room = self.values.len() < keys.len() + 3;
        let slot = |key: &str| {
            // An unnamed PlantUML macro needs any missing earlier positions
            // padded before inserting a description. Named arguments append.
            if !self.named {
                return keys.iter().position(|k| *k == key);
            }
            seen.get(key)
                .copied()
                .or_else(|| (keys.contains(&key) && room).then_some(self.values.len()))
        };
        let technology = slot(if self.type_field { "type" } else { "techn" });
        self.description = slot("descr");
        self.technology = technology;
    }

    // Named arguments on an unrelated style call can overwrite labels and
    // metadata in this dialect. Reject ambiguous source ownership instead of
    // offering a field whose edit cannot update the native result.
    fn verify(
        &self,
        s: &str,
        label: &str,
        model: &C4Text,
        tech: &Option<C4Text>,
        description: &Option<C4Text>,
    ) -> Result<(), String> {
        let value = |k: Option<usize>| self.read(s, k);
        let matches = |k: Option<usize>, actual: &Option<C4Text>| {
            k.is_none() || value(k) == actual.as_ref().map_or("", C4Text::as_str)
        };
        let default_type =
            self.type_field && self.technology.is_some_and(|i| i >= self.values.len());
        if label != model.as_str()
            || !default_type && !matches(self.technology, tech)
            || !matches(self.description, description)
        {
            return Err(
                "Use Source to resolve C4 labels or attributes overridden by other arguments."
                    .into(),
            );
        }
        Ok(())
    }
}

struct Source<'a> {
    native: Native,
    elements: BTreeMap<&'a str, Element>,
    links: Vec<Call<'a>>,
    opened: Vec<&'a str>,
}

impl<'a> Source<'a> {
    fn track(&mut self, s: &str, span: Span) {
        self.native
            .references
            .entry(s[span.clone()].into())
            .or_default()
            .push(span);
    }

    fn accept(&mut self, s: &'a str, row: Call<'a>) -> Result<(), String> {
        match row.fields[0].tag.as_str() {
            _ if row.name == "UpdateLayoutConfig" => {
                self.native
                    .output
                    .register(Target::Layout, row.header.clone(), row.options(0));
            }
            "c4 relation source" => {
                for r in row.ends()? {
                    self.track(s, r);
                }
                self.links.push(row);
            }
            "c4 relation style source" => {
                let spans = row.ends()?;
                let [a, b] = spans.each_ref().map(|r| s[r.clone()].to_owned());
                // Earlier style updates are ignored by the renderer. Don't
                // offer to recolor a statement that cannot affect the target.
                if !self.links.iter().any(|call| {
                    call.id == a && call.fields.get(1).is_some_and(|t| s[t.span.clone()] == b)
                }) {
                    return Err(ORPHAN_STYLE.into());
                }
                for r in &spans {
                    self.track(s, r.clone());
                }
                self.native.output.register(
                    Target::Link(a.clone(), b.clone()),
                    row.header.clone(),
                    row.options(2),
                );
                self.native.styles.entry((a, b)).or_default().push(spans);
            }
            "c4 style target" => {
                if !self.elements.contains_key(row.id) {
                    return Err(ORPHAN_STYLE.into());
                }
                self.track(s, row.fields[0].span.clone());
                self.native.output.register(
                    Target::Element(row.id.into()),
                    row.header.clone(),
                    row.options(1),
                );
            }
            _ => {
                let item = row.element(s)?;
                if scope(&item.kind) {
                    self.opened.push(row.id);
                }
                self.track(s, row.fields[0].span.clone());
                if self.elements.insert(row.id, item).is_some() {
                    return Err(REPEATED.into());
                }
            }
        }
        Ok(())
    }

    fn close(&mut self, s: &str, end: usize) -> Result<(), String> {
        let id = self.opened.pop().ok_or(UNCLEAR)?;
        let item = self.elements.get_mut(id).ok_or(MISMATCH)?;
        let start = item.header.end;
        let brace = s.get(start..end).and_then(|t| t.find('{')).ok_or(UNCLEAR)?;
        if s[start..start + brace].contains("%%") {
            return Err(UNCLEAR.into());
        }
        item.body = Some(start + brace + 1..end);
        Ok(())
    }

    fn order(mut self, s: &str, model: C4DiagramModel) -> Result<(Index, Native), String> {
        if !self.opened.is_empty() || model.rels.len() != self.links.len() {
            return Err(REPEATED.into());
        }
        let mut index = Index::default();
        // Matrix axes and connectable cards precede the layout-only headings.
        let shapes = model.shapes.iter().map(|n| {
            (
                &n.alias,
                &n.parent_boundary,
                false,
                &n.label,
                &n.techn,
                &n.descr,
            )
        });
        let groups = model
            .boundaries
            .iter()
            .filter(|b| b.alias != "global")
            .map(|b| {
                (
                    &b.alias,
                    &b.parent_boundary,
                    true,
                    &b.label,
                    &b.ty,
                    &b.descr,
                )
            });
        let mut parents = Vec::new();
        for (id, parent, boundary, label, tech, desc) in shapes.chain(groups) {
            let item = self.elements.remove(id.as_str()).ok_or(MISMATCH)?;
            if item.body.is_some() != boundary {
                return Err(MISMATCH.into());
            }
            item.fields.verify(s, &item.name, label, tech, desc)?;
            parents.push(parent);
            index.add(item)?;
        }
        if !self.elements.is_empty()
            || self
                .native
                .references
                .keys()
                .any(|id| !index.ids.contains_key(id))
        {
            return Err(MISMATCH.into());
        }
        index.assign_c4_parents(&parents)?;
        for (call, native) in self.links.into_iter().zip(model.rels) {
            index.links.push(call.relation(s, &index.ids, &native)?);
        }
        Ok((index, self.native))
    }
}

impl Index {
    fn assign_c4_parents(&mut self, parents: &[&String]) -> Result<(), String> {
        for (i, id) in parents.iter().enumerate() {
            let parent = if id.as_str() == "global" {
                None
            } else {
                Some(*self.ids.get(id.as_str()).ok_or(MISMATCH)?)
            };
            if owner(&self.elements, self.elements[i].header.start) != parent {
                return Err(MISMATCH.into());
            }
            self.elements[i].parent = parent;
        }
        Ok(())
    }
}

fn structural(tag: &str) -> bool {
    matches!(
        tag,
        "c4 person"
            | "c4 system"
            | "c4 container"
            | "c4 component"
            | "c4 deployment node"
            | "c4 boundary"
            | "c4 relation source"
            | "c4 relation index"
            | "c4 relation style source"
            | "c4 style target"
            | "c4 layout value"
            | "c4 c4ShapeInRow"
            | "c4 c4BoundaryInRow"
    )
}

fn scan<'a>(s: &'a str, fields: &'a [Symbol], source: &mut Source<'a>) -> Result<(), String> {
    let mut remaining = fields;
    for (text, start, line) in statements(s) {
        let (here, rest) =
            remaining.split_at(remaining.partition_point(|f| f.span.start < line.end));
        remaining = rest;
        if here.first().is_some_and(|f| structural(&f.tag)) {
            let call = Call::read(s, start, line.end, here)?;
            source.accept(s, call)?;
        } else if text.starts_with('}') && !source.opened.is_empty() {
            source.close(s, start)?;
        }
    }
    Ok(())
}

pub(super) fn capture(s: &str, level: &'static str) -> Result<(Index, Native), String> {
    let native = |title| Native {
        level,
        title: drawing::Title::read(s, title),
        alias: String::new(),
        output: appearance::Output::default(),
        references: BTreeMap::new(),
        styles: BTreeMap::new(),
    };
    // C4 requires a statement. Permit the exact bare header to acquire
    // its first element. The normal worker still checks the proposal.
    if s.len() <= 256 * 1024 && s.trim() == level {
        let mut draft = native(None);
        draft.output.rows = [4, 2];
        return Ok((Index::default(), draft));
    }
    let (model, facts) = little_clip_core::diagram::mermaid::capture(s, "c4")?;
    let MermaidModel::C4(model) = model else {
        return Err(MISMATCH.into());
    };
    if model.shapes.len() + model.boundaries.len() > 65
        || model.rels.len() > 256
        || facts.symbols.len() > 4096
    {
        return Err("Use Source above 64 elements, 256 relationships or 4096 C4 fields.".into());
    }
    let mut fields = Vec::with_capacity(facts.symbols.len());
    for f in facts.symbols {
        let span = f.span.start..f.span.end;
        if s.get(span.clone()).is_none() {
            return Err(UNCLEAR.into());
        }
        fields.push(Symbol {
            tag: f.detail.ok_or(UNCLEAR)?,
            span,
        });
    }
    fields.sort_by_key(|f| f.span.start);
    let mut native = native(model.title.clone());
    native.output.rows = [
        model.layout.c4_shape_in_row as i32,
        model.layout.c4_boundary_in_row as i32,
    ];
    let mut source = Source {
        native,
        elements: BTreeMap::new(),
        links: Vec::new(),
        opened: Vec::new(),
    };
    scan(s, &fields, &mut source)?;
    source.order(s, model)
}
