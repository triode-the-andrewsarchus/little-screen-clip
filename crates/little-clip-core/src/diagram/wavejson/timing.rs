//! Lossless timing edits over a validated WaveJSON source revision.
use serde_json::Value;
use std::{collections::BTreeSet, ops::Range};

mod annotations;
mod lanes;
mod pattern;
use super::syntax;

pub use annotations::{Cell, Edge, LinkEdit, SHAPES};
pub use lanes::SignalEdit;
pub use pattern::{Sample, TraceEdit, run_start};
use syntax::{Edits, Syntax};

/// One authored signal. A blank object between signals is a spacer, not
/// another editable wave. Subcycle syntax stays accessible through Source.
#[derive(Clone, Debug)]
pub struct Lane {
    pub name: String,
    pub wave: String,
    pub period: f64,
    pub phase: f64,
    pub groups: Vec<String>,
    pub spacer_before: bool,
    pub samples: Vec<Sample>,
    pub nodes: String,
    pub span: Range<usize>,
    path: Vec<usize>,
    name_field: bool,
    plain_name: bool,
    plain_data: bool,
    data: Vec<String>,
    node_string: bool,
}

/// One press / drag / release or inspector confirmation produces one revision.
#[derive(Clone, Debug)]
pub enum Edit {
    Trace(usize, TraceEdit),
    Signal(usize, SignalEdit),
    Link(LinkEdit),
}

/// An index over a source snapshot. Build on a bounded worker. Proposals
/// only splice source spans and must be re-indexed before publication.
pub struct Document {
    pub lanes: Vec<Lane>,
    pub edges: Vec<Edge>,
    pub hscale: f64,
    pub tick: f64,
    source: String,
    syntax: Syntax,
    reserved: BTreeSet<u8>,
    locations: std::collections::BTreeMap<u8, Cell>,
    hidden: BTreeSet<u8>,
    plain_edges: bool,
}

impl Document {
    /// Index timing lanes, annotations and exact source spans.
    ///
    /// # Errors
    /// Returns an error for invalid data, non-timing figures, ambiguous keys or
    /// syntax the concrete-syntax parser cannot preserve byte for byte.
    pub fn parse(source: &str) -> Result<Self, String> {
        let value = super::parse(source)?;
        Self::read(source, &value, Syntax::parse(source)?)
    }

    pub(super) fn read(source: &str, value: &Value, syntax: Syntax) -> Result<Self, String> {
        let signals = value.get("signal").ok_or("This is not a timing diagram.")?;
        let mut doc = Self {
            lanes: vec![],
            edges: vec![],
            hscale: value
                .pointer("/config/hscale")
                .and_then(Value::as_f64)
                .unwrap_or(1.)
                .round()
                .clamp(1., 100.),
            tick: value
                .pointer("/head/tick")
                .and_then(Value::as_f64)
                .unwrap_or(0.),
            source: source.into(),
            syntax,
            reserved: BTreeSet::new(),
            locations: std::collections::BTreeMap::new(),
            hidden: BTreeSet::new(),
            plain_edges: true,
        };
        doc.collect_lanes(signals, &mut vec![], &mut vec![], &mut false)?;
        if doc.lanes.is_empty() {
            return Err("Add a wave string to a signal in Source to begin editing.".into());
        }
        doc.collect_edges(value.get("edge"));
        Ok(doc)
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    fn signals(&self) -> &Syntax {
        &self.syntax.fields["signal"]
    }

    fn lane(&self, row: usize) -> Result<&Lane, String> {
        self.lanes
            .get(row)
            .ok_or_else(|| "Unknown signal lane".into())
    }

    fn object(&self, lane: &Lane) -> &Syntax {
        self.signals().at(&lane.path)
    }

    /// Propose a lossless source patch, preserving all unaffected declarations.
    ///
    /// # Errors
    /// Rejects stale revisions, invalid indices, ambiguous edits and operations
    /// that would detach annotations or discard unsupported data.
    pub fn edit(&self, source: &str, edit: Edit) -> Result<String, String> {
        syntax::check(&self.source, source)?;
        let mut edits = vec![];
        match edit {
            Edit::Trace(row, change) => self.trace(self.lane(row)?, change, &mut edits)?,
            Edit::Signal(row, change) => self.signal(row, change, &mut edits)?,
            Edit::Link(change) => self.link(change, &mut edits)?,
        }
        syntax::apply(source, edits)
    }

    /// Replace one existing waveform or name literally. For interactive edits
    /// use [Self::edit] to keep attached labels and markers in sync.
    ///
    /// # Errors
    /// Rejects stale source, missing fields and unsupported wave states.
    pub fn replace(
        &self,
        source: &str,
        row: usize,
        name: bool,
        text: &str,
    ) -> Result<String, String> {
        syntax::check(&self.source, source)?;
        let lane = self.lane(row)?;
        let key = if name {
            if !lane.name_field || text.len() > 4096 {
                return Err("Select a named signal and use a shorter name.".into());
            }
            "name"
        } else {
            if !pattern::supported(text) {
                return Err("Use Source for subcycles or other extended wave states.".into());
            }
            "wave"
        };
        let mut edits = vec![];
        self.object(lane).set_string(&mut edits, source, key, text);
        syntax::apply(source, edits)
    }

    pub fn can_rename(&self, row: usize) -> bool {
        self.lanes.get(row).is_some_and(|lane| lane.name_field)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_preserve_comments_grouping_bom_crlf_unknown_fields_and_quote_style() {
        let source = "\u{feff}{\r\n // untouched 日本語\r\n signal: ['ignored', ['Group', { name:'a', wave:'01..', unknown:0x20, }, {}]], extra: 'keep',\r\n}\r\n";
        let doc = Document::parse(source).unwrap();
        assert_eq!(doc.lanes.len(), 1);
        let edited = doc.replace(source, 0, false, "10..").unwrap();
        assert_eq!(edited, source.replace("'01..'", "'10..'"));
        let renamed = doc
            .replace(source, 0, true, "quote ' and \\\" 日本語\n")
            .unwrap();
        assert_eq!(
            super::super::parse(&renamed).unwrap()["signal"][1][1]["name"],
            "quote ' and \\\" 日本語\n"
        );
        assert!(doc.replace(&edited, 0, false, "11..").is_err());
    }
    #[test]
    fn inline_comment_roundtrip() {
        let source = "{signal:[{name:'request',wave:'000000'}], /* preserve */ extra:42}";
        assert_eq!(syntax::parse_syntax(source).unwrap().to_string(), source);
    }
    #[test]
    fn ambiguous_fields_and_unpreserved_syntax_do_not_produce_silent_edits() {
        assert!(Document::parse("{signal:[{wave:'01',wave:'10'}]}").is_err());
        assert!(Document::parse("{signal:[{name:'a',name:'b',wave:'10'}]}").is_err());
        let source = "{signal:[{wave:'01'}]}";
        let doc = Document::parse(source).unwrap();
        assert!(!doc.can_rename(0));
        assert!(doc.replace(source, 0, true, "name").is_err());
        assert!(doc.replace(source, 0, false, "<01>").is_err());
    }
}

#[cfg(test)]
mod edit_tests;
