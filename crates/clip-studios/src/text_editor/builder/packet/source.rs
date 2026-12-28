//! Bind one declaration to all the row fragments produced by the native
//! parser. Repeated labels and adjacent wrapped fields keep separate owners.
use super::*;
use clip_diagrams::diagram::mermaid_source::{Model, families::packet::PacketBlock};
use little_clip_core::diagram::mermaid::capture_with_config;
use std::collections::BTreeMap;

pub(super) const MAX_BITS: usize = 4096;
pub(super) const MAX_FIELDS: usize = 512;
pub(super) const LIMIT: &str = "Use Source above 4,096 bits or 512 packet fields.";
const AMBIGUOUS: &str =
    "Use Source for packet fields without independent position and label spans.";

#[derive(Debug)]
pub(super) struct Field {
    /// End-exclusive range in packet coordinates, never screen coordinates.
    pub bits: Range<usize>,
    pub label: String,
    pub relative: bool,
    pub number: Range<usize>,
    pub caption: Range<usize>,
    pub statement: Range<usize>,
    pub line: Range<usize>,
}

pub(super) struct Document {
    pub source: String,
    pub title: Option<String>,
    pub fields: Vec<Field>,
    pub width: usize,
    pub layout: settings::Layout,
}

impl Document {
    pub fn read(s: &str) -> Result<Self, String> {
        let (model, mut facts, metadata, evidence) = capture_with_config(s, "packet")?;
        let Model::Packet(model) = model else {
            return Err(AMBIGUOUS.into());
        };
        let mut settings = settings::Locations::default();
        if evidence.rewrite_safe() {
            if let Some(front) = evidence.frontmatter() {
                settings.frontmatter(s, front.body_span().end, front.indent(), front.has_config());
            }
            for key in evidence.keys() {
                let path = key.path_segments().collect::<Vec<_>>();
                let span = key.span();
                settings.key(&path, span.start..span.end, key.rewrite_safe());
            }
        } else {
            settings.blocked = true;
        }
        let config = &metadata.semantic_config.as_value()["packet"];
        let layout = settings.layout(s, config)?;
        let numbers = facts
            .expected_syntax
            .into_iter()
            .map(|e| (e.span.end, e.span.start))
            .collect::<BTreeMap<_, _>>();
        facts.symbols.sort_by_key(|f| f.selection.start);
        let mut fields = Vec::new();
        let mut width = 0;
        let mut last = 0;
        for symbol in facts.symbols {
            if symbol.detail.as_deref() != Some("packet block") {
                continue;
            }
            let caption = symbol.selection.start..symbol.selection.end;
            let field = Field::read(s, width, symbol.name, caption, &numbers)?;
            if field.line.start < last {
                return Err(AMBIGUOUS.into());
            }
            last = field.line.end;
            width = field.bits.end;
            fields.push(field);
        }
        if fields.len() > MAX_FIELDS {
            return Err(LIMIT.into());
        }
        verify(&fields, &model.packet, layout.columns)?;
        Ok(Self {
            source: s.into(),
            title: model.title,
            fields,
            width,
            layout,
        })
    }

    pub fn field_at(&self, bit: usize) -> Option<usize> {
        (bit < self.width).then(|| self.fields.partition_point(|f| f.bits.end <= bit))
    }
}

impl Field {
    fn read(
        s: &str,
        next: usize,
        label: String,
        caption: Range<usize>,
        numbers: &BTreeMap<usize, usize>,
    ) -> Result<Self, &'static str> {
        let quote = caption.start.checked_sub(1).ok_or(AMBIGUOUS)?;
        let before = s.get(..quote).ok_or(AMBIGUOUS)?;
        let end = before
            .trim_end()
            .strip_suffix(':')
            .ok_or(AMBIGUOUS)?
            .trim_end()
            .len();
        let number = *numbers.get(&end).ok_or(AMBIGUOUS)?..end;
        // A comment on the preceding line can itself end in a plus sign.
        let prefix = s
            .get(..number.start)
            .ok_or(AMBIGUOUS)?
            .trim_end_matches([' ', '\t']);
        let relative = prefix.ends_with('+');
        let bits = interval(s.get(number.clone()).ok_or(AMBIGUOUS)?, next, relative)?;
        let start = if relative {
            prefix.len() - 1
        } else {
            number.start
        };
        let statement = start..caption.end + 1;
        let line = drawing::entry_line(s, statement.clone()).ok_or(AMBIGUOUS)?;
        Ok(Self {
            bits,
            label,
            relative,
            number,
            caption,
            statement,
            line,
        })
    }

    pub fn name(&self) -> &str {
        if self.label.is_empty() {
            "Unnamed"
        } else {
            &self.label
        }
    }
}

fn interval(raw: &str, next: usize, relative: bool) -> Result<Range<usize>, &'static str> {
    let bit = |s: &str| {
        s.trim()
            .parse::<usize>()
            .ok()
            .filter(|n| *n <= MAX_BITS)
            .ok_or(LIMIT)
    };
    let range = if relative {
        next..next + bit(raw)?
    } else if let Some((a, b)) = raw.split_once('-') {
        bit(a)?..bit(b)? + 1
    } else {
        bit(raw)?..next + 1
    };
    if range.end > MAX_BITS {
        return Err(LIMIT);
    }
    if range.start != next || range.is_empty() {
        return Err(AMBIGUOUS);
    }
    Ok(range)
}

/// The native model retains an original bit count on some wrap fragments.
/// Compare endpoints instead, exactly as the SVG layout does.
fn verify(fields: &[Field], rows: &[Vec<PacketBlock>], columns: usize) -> Result<(), &'static str> {
    let mut pieces = rows
        .iter()
        .enumerate()
        .flat_map(|(row, parts)| parts.iter().map(move |part| (row, part)));
    for field in fields {
        let mut start = field.bits.start;
        while start < field.bits.end {
            let (lane, part) = pieces.next().ok_or(AMBIGUOUS)?;
            let end = field.bits.end.min((lane + 1) * columns);
            if lane != start / columns
                || part.start != start as f64
                || part.end != (end - 1) as f64
                || part.label != field.label
            {
                return Err(AMBIGUOUS);
            }
            start = end;
        }
    }
    if pieces.next().is_some() {
        return Err(AMBIGUOUS);
    }
    Ok(())
}
