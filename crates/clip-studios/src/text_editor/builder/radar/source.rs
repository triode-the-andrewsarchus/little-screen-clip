//! The snapshot supplies both the resolved matrix and the authored locations.
//! Named entries may be written in a different order in every series.
use super::*;
use clip_diagrams::diagram::mermaid_source::{
    Model,
    families::radar::{RadarCurve, RadarDiagramModel},
};
use std::collections::{BTreeMap, VecDeque};

const AMBIGUOUS: &str = "Use Source for ambiguous radar declarations or unmatched entries.";
const MATRIX: &str = "Give every series one value for each distinct axis in Source.";

#[derive(Debug)]
pub(super) struct Caption {
    pub span: Range<usize>,
    pub payload: Option<Range<usize>>,
}

#[derive(Debug)]
pub(super) struct Entry {
    pub whole: Range<usize>,
    pub value: Range<usize>,
}

#[derive(Debug)]
pub(super) struct Series {
    pub name: Caption,
    pub span: Range<usize>,
    pub named: bool,
    pub entries: Vec<Entry>,
}

pub(super) struct Setting {
    pub whole: Range<usize>,
    pub value: Range<usize>,
    pub repeated: bool,
}

pub(super) struct Document {
    pub source: String,
    pub data: RadarDiagramModel,
    pub axes: Vec<Caption>,
    pub curves: Vec<Series>,
    pub settings: BTreeMap<String, Setting>,
    pub extent: Extent,
    pub maximum: f64,
}

struct Token {
    role: String,
    range: Range<usize>,
}

#[derive(Default)]
struct Tokens(VecDeque<Token>);

impl Tokens {
    fn next_is(&self, expected: &str) -> bool {
        self.0.front().is_some_and(|t| t.role == expected)
    }

    fn take(&mut self, expected: &str) -> Result<Range<usize>, String> {
        self.0
            .pop_front()
            .filter(|t| t.role == expected)
            .map(|t| t.range)
            .ok_or_else(|| AMBIGUOUS.into())
    }

    fn caption(&mut self, s: &str, id: &str, role: &str) -> Result<Caption, String> {
        let mut span = self.take(role)?;
        if s.get(span.clone()) != Some(id) {
            return Err(AMBIGUOUS.into());
        }
        let label = format!("{role} label");
        let payload = if self.next_is(&label) {
            let range = self.take(&label)?;
            let prefix = s.get(span.end..range.start).ok_or(AMBIGUOUS)?;
            let quote = prefix.trim_start().strip_prefix('[').map(str::trim_start);
            let quote = quote
                .filter(|q| matches!(*q, "'" | "\""))
                .ok_or(AMBIGUOUS)?;
            let rest = s[range.end..].strip_prefix(quote).ok_or(AMBIGUOUS)?;
            let rest = rest.trim_start().strip_prefix(']').ok_or(AMBIGUOUS)?;
            span.end = s.len() - rest.len();
            Some(range)
        } else {
            // An empty quoted label can have no payload span at all.
            if s[span.end..].trim_start().starts_with('[') {
                return Err(AMBIGUOUS.into());
            }
            None
        };
        Ok(Caption { span, payload })
    }

    fn series(
        &mut self,
        s: &str,
        axes: &BTreeMap<&str, usize>,
        curve: &RadarCurve,
    ) -> Result<Series, String> {
        if curve.entries.len() != axes.len() {
            return Err(MATRIX.into());
        }
        let name = self.caption(s, &curve.name, "radar curve")?;
        let start = name.span.start;
        let named = self.next_is("radar curve axis reference");
        let mut entries = Vec::with_capacity(axes.len());
        let mut end = name.span.end;
        for i in 0..axes.len() {
            let (index, entry) = self.entry(s, axes, named, i)?;
            if s[entry.value.clone()].parse::<f64>().ok() != Some(curve.entries[index]) {
                return Err(MATRIX.into());
            }
            end = entry.value.end;
            entries.push((index, entry));
        }
        entries.sort_by_key(|(i, _)| *i);
        if entries.iter().enumerate().any(|(i, (axis, _))| i != *axis) {
            return Err(MATRIX.into());
        }
        let end = closing_brace(s, end)?;
        Ok(Series {
            name,
            span: start..end,
            named,
            entries: entries.into_iter().map(|(_, entry)| entry).collect(),
        })
    }

    fn entry(
        &mut self,
        s: &str,
        axes: &BTreeMap<&str, usize>,
        named: bool,
        i: usize,
    ) -> Result<(usize, Entry), String> {
        let reference = if named {
            Some(self.take("radar curve axis reference")?)
        } else {
            None
        };
        let value = self.take("radar curve entry")?;
        let (index, whole) = if let Some(id) = reference {
            let index = *axes.get(&s[id.clone()]).ok_or(MATRIX)?;
            (index, id.start..value.end)
        } else {
            (i, value.clone())
        };
        Ok((index, Entry { whole, value }))
    }
}

fn closing_brace(s: &str, after: usize) -> Result<usize, String> {
    let mut rest = s[after..].trim_start();
    while rest.starts_with("%%") {
        rest = rest.split_once('\n').ok_or(AMBIGUOUS)?.1.trim_start();
    }
    let tail = rest.strip_prefix('}').ok_or(AMBIGUOUS)?;
    Ok(s.len() - tail.len())
}

fn setting(s: &str, value: Range<usize>) -> Result<(String, Setting), String> {
    let prefix = s[..value.start].trim_end();
    let start = prefix
        .trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .len();
    let key = &prefix[start..];
    if !matches!(key, "showLegend" | "graticule" | "min" | "max" | "ticks") {
        return Err(AMBIGUOUS.into());
    }
    let whole = start..value.end;
    Ok((
        key.into(),
        Setting {
            whole,
            value,
            repeated: false,
        },
    ))
}

// Split by declaration kind before pairing the snapshot's independent
// axis and curve lists. Forward references do not depend on line order.
#[derive(Default)]
struct Declarations {
    axes: Tokens,
    curves: Tokens,
    settings: BTreeMap<String, Setting>,
}

impl Declarations {
    fn collect(s: &str, fields: impl Iterator<Item = Token>) -> Result<Self, String> {
        let mut groups = Self::default();
        for field in fields {
            s.get(field.range.clone()).ok_or(AMBIGUOUS)?;
            match field.role.as_str() {
                "radar option" => {
                    let (key, mut location) = setting(s, field.range)?;
                    // As in the renderer, the last value of each option wins.
                    location.repeated = groups.settings.contains_key(&key);
                    groups.settings.insert(key, location);
                }
                k if k.starts_with("radar axis") => groups.axes.0.push_back(field),
                k if k.starts_with("radar curve") => groups.curves.0.push_back(field),
                // Titles and accessibility annotations have their own spans.
                _ => (),
            }
        }
        Ok(groups)
    }
}

impl Document {
    pub fn read(s: &str) -> Result<Self, String> {
        let (model, facts) = little_clip_core::diagram::mermaid::capture(s, "radar")?;
        let Model::Radar(data) = model else {
            return Err(AMBIGUOUS.into());
        };
        let (maximum, extent) = scale(&data)?;
        let fields = facts.symbols.into_iter().filter_map(|symbol| {
            Some(Token {
                role: symbol.detail?,
                range: symbol.selection.start..symbol.selection.end,
            })
        });
        let mut groups = Declarations::collect(s, fields)?;
        let mut ids = BTreeMap::new();
        let mut axes = Vec::with_capacity(data.axes.len());
        for axis in &data.axes {
            if ids.insert(axis.name.as_str(), axes.len()).is_some() {
                return Err(MATRIX.into());
            }
            axes.push(groups.axes.caption(s, &axis.name, "radar axis")?);
        }
        let mut curves = Vec::with_capacity(data.curves.len());
        for curve in &data.curves {
            curves.push(groups.curves.series(s, &ids, curve)?);
        }
        if !groups.axes.0.is_empty() || !groups.curves.0.is_empty() {
            return Err(MATRIX.into());
        }
        Ok(Self {
            source: s.into(),
            data,
            maximum,
            extent,
            axes,
            curves,
            settings: groups.settings,
        })
    }
}

fn scale(data: &RadarDiagramModel) -> Result<(f64, Extent), String> {
    if !(3..=MAX_AXES).contains(&data.axes.len()) || !(1..=MAX_SERIES).contains(&data.curves.len())
    {
        return Err(format!(
            "Use 3–{MAX_AXES} axes and 1–{MAX_SERIES} series in Source."
        ));
    }
    let values = data.curves.iter().flat_map(|row| &row.entries);
    let min = data.options.min;
    let max = data
        .options
        .max
        .unwrap_or_else(|| values.clone().copied().fold(0., f64::max));
    let valid = |v: f64| (0.0..=MAX_VALUE).contains(&v);
    if !valid(min) || !valid(max) || !values.clone().all(|&v| valid(v)) {
        return Err("Use finite, nonnegative scores up to 10¹² in Source.".into());
    }
    let scale = Extent::between(min, max).ok_or("Set a maximum above the minimum in Source.")?;
    Ok((max, scale))
}
