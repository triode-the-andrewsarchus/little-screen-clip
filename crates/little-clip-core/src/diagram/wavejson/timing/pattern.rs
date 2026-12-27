//! A bus label belongs to a particular explicit run. It must travel with
//! that run when a boundary moves, even when its ordinal in `data` changes.
use super::*;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub code: u8,
    pub label: Option<Arc<str>>,
}

impl Sample {
    pub fn bus(&self) -> bool {
        matches!(self.code, b'=' | b'2'..=b'9')
    }

    pub fn hold(&self) -> bool {
        matches!(self.code, b'.' | b'|')
    }

    fn new(code: u8) -> Self {
        Self { code, label: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TraceEdit {
    /// Inclusive source cells. Either direction is valid.
    Paint(usize, usize, u8),
    /// Change only the state that starts the selected run, preserving its gaps.
    Interval(usize, u8),
    /// Shift the start of a run within its two neighboring boundaries.
    Move(usize, usize),
    /// Insert a hold at this index, including at the end of a lane.
    Insert(usize),
    Delete(usize),
    Label(usize, String),
}

const CODES: &[u8] = b"01.xz=23456789pPnNhHlLuUdD|";
pub(super) fn supported(wave: &str) -> bool {
    wave.len() <= 8192 && wave.bytes().all(|code| CODES.contains(&code))
}

pub(super) fn samples(wave: &str, data: &[String]) -> Vec<Sample> {
    if !supported(wave) {
        return vec![];
    }
    let mut labels = data.iter();
    wave.bytes()
        .map(|code| {
            let mut cell = Sample::new(code);
            if cell.bus() {
                cell.label = labels.next().map(|s| Arc::from(s.as_str()));
            }
            cell
        })
        .collect()
}

/// Index the state responsible for a hold or gap. A malformed leading dot
/// has no predecessor and is drawn as unknown until the user replaces it.
pub fn run_start(samples: &[Sample], index: usize) -> Option<usize> {
    samples.get(..=index)?.iter().rposition(|cell| !cell.hold())
}

fn state(samples: &[Sample], index: usize) -> Sample {
    run_start(samples, index).map_or_else(|| Sample::new(b'x'), |i| samples[i].clone())
}

fn restore(samples: &mut [Sample], index: usize, old: Sample) -> Result<(), String> {
    if samples.get(index).is_some_and(Sample::hold) && state(samples, index) != old {
        if samples[index].code == b'|' {
            return Err("Extend the stroke through the gap to change the preceding state.".into());
        }
        samples[index] = old;
    }
    Ok(())
}

fn paint(samples: &mut [Sample], span: Range<usize>, code: u8) -> Result<(), String> {
    if span.end > samples.len() || !CODES.contains(&code) {
        return Err("Select an existing cell and a valid state.".into());
    }
    let first = span.start;
    let old = state(samples, span.end - 1);
    let mut brush = Sample::new(code);
    if brush.hold() && first == 0 {
        return Err("The first cell needs a state before it can hold.".into());
    }
    if brush.bus() {
        brush.label = state(samples, first).label;
    } else if first != 0 && state(samples, first - 1).code == code {
        brush.code = b'.';
    }
    samples[span.clone()].fill(Sample::new(if code == b'|' { b'|' } else { b'.' }));
    samples[first] = brush;
    restore(samples, span.end, old)
}

fn move_boundary(samples: &mut [Sample], from: usize, to: usize) -> Result<(), String> {
    if from == 0 || to == 0 || from.max(to) >= samples.len() || samples[from].hold() {
        return Err("Move a transition between two runs.".into());
    }
    let crossed = if from < to {
        from + 1..to + 1
    } else {
        to..from
    };
    if samples[crossed].iter().any(|cell| cell.code != b'.') {
        return Err("Stop before the next transition or gap.".into());
    }
    samples.swap(from, to);
    Ok(())
}

fn remove_cell(samples: &mut Vec<Sample>, at: usize) -> Result<(), String> {
    let old = state(samples, at);
    samples.remove(at);
    if at == 0 && samples[0].hold() {
        if samples[0].code == b'|' {
            return Err("Keep a state before the gap or remove the gap first.".into());
        }
        samples[0] = old;
        Ok(())
    } else {
        restore(samples, at, old)
    }
}

impl Lane {
    pub fn editable(&self) -> bool {
        self.wave.is_empty() || !self.samples.is_empty()
    }

    /// Preview the proposed run geometry without reparsing or rendering.
    ///
    /// # Errors
    /// Rejects unsupported subcycles and invalid or destructive cell changes.
    pub fn preview(&self, change: &TraceEdit) -> Result<Vec<Sample>, String> {
        if !self.editable() {
            return Err("Use Source for this lane’s extended wave syntax.".into());
        }
        let mut samples = self.samples.clone();
        match change {
            &TraceEdit::Paint(a, b, code) => {
                paint(&mut samples, a.min(b)..a.max(b).saturating_add(1), code)?
            }
            &TraceEdit::Interval(at, code) => {
                let head = run_start(&samples, at).ok_or("Select an interval with a state.")?;
                let mut brush = Sample::new(code);
                if brush.hold() || !CODES.contains(&code) {
                    return Err("Choose a logic, clock or bus state for this interval.".into());
                }
                if brush.bus() {
                    brush.label = samples[head].label.take();
                }
                samples[head] = brush;
            }
            &TraceEdit::Move(from, to) => move_boundary(&mut samples, from, to)?,
            &TraceEdit::Insert(at) if at <= samples.len() && samples.len() < 8192 => {
                samples.insert(at, Sample::new(if at == 0 { b'x' } else { b'.' }));
            }
            &TraceEdit::Delete(at) if at < samples.len() && samples.len() > 1 => {
                if self.marker(at).is_some() {
                    return Err("Move or remove the marker before deleting this cell.".into());
                }
                remove_cell(&mut samples, at)?;
            }
            TraceEdit::Label(at, text) => {
                let bus = run_start(&samples, *at)
                    .filter(|&i| samples[i].bus())
                    .ok_or("Select a bus segment.")?;
                samples[bus].label = Some(Arc::from(text.as_str()));
            }
            _ => return Err("Keep between 1 and 8192 cells in a lane.".into()),
        }
        Ok(samples)
    }
}

impl Document {
    pub(super) fn trace(
        &self,
        lane: &Lane,
        change: TraceEdit,
        edits: &mut Edits,
    ) -> Result<(), String> {
        let samples = lane.preview(&change)?;
        let wave: String = samples
            .iter()
            .map(|sample| char::from(sample.code))
            .collect();
        if wave != lane.wave {
            self.object(lane)
                .set_string(edits, &self.source, "wave", &wave);
        }
        if !lane.node_string && matches!(change, TraceEdit::Insert(_) | TraceEdit::Delete(_)) {
            return Err("Use Source for custom markers.".into());
        }
        let mut nodes = lane.nodes.clone();
        match change {
            TraceEdit::Insert(at) if at < nodes.len() => nodes.insert(at, '.'),
            TraceEdit::Delete(at) if at < nodes.len() => {
                nodes.remove(at);
            }
            _ => (),
        }
        if nodes != lane.nodes {
            self.object(lane)
                .set_string(edits, &self.source, "node", &nodes);
        }
        self.labels(lane, &samples, edits)
    }

    fn labels(&self, lane: &Lane, samples: &[Sample], edits: &mut Edits) -> Result<(), String> {
        let old: Vec<_> = lane.samples.iter().filter(|s| s.bus()).collect();
        let new: Vec<_> = samples.iter().filter(|s| s.bus()).collect();
        if old == new {
            return Ok(());
        }
        if !lane.plain_data || lane.data.len() > old.len() {
            return Err("Use Source to change a bus with rich or extra data labels.".into());
        }
        let len = new
            .iter()
            .rposition(|s| s.label.is_some())
            .map_or(0, |i| i + 1);
        let labels: Vec<_> = new[..len]
            .iter()
            .map(|s| s.label.as_deref().unwrap_or(""))
            .collect();
        if labels == lane.data {
            return Ok(());
        }
        let object = self.object(lane);
        match object.fields.get("data") {
            Some(node) if self.source[node.span.clone()].starts_with('[') => {
                self.array_labels(node, &lane.data, &labels, edits);
            }
            Some(_)
                if labels
                    .iter()
                    .all(|s| !s.is_empty() && !s.contains(char::is_whitespace)) =>
            {
                object.set_string(edits, &self.source, "data", &labels.join(" "));
            }
            _ => object.set(edits, "data", Value::from(labels).to_string()),
        }
        Ok(())
    }

    fn array_labels(&self, array: &Syntax, old: &[String], labels: &[&str], edits: &mut Edits) {
        // Retain the unchanged suffix in place when bus intervals are
        // added or removed. Its comments and escape spelling stay intact.
        let suffix = old
            .iter()
            .rev()
            .zip(labels.iter().rev())
            .take_while(|(a, b)| a.as_str() == **b)
            .count();
        let labels = &labels[..labels.len() - suffix];
        let old = &old[..old.len() - suffix];
        for ((was, &label), item) in old.iter().zip(labels).zip(&array.items) {
            if was != label {
                let original = &self.source[item.span.clone()];
                edits.push((item.span.clone(), syntax::quote(original, label)));
            }
        }
        if labels.len() < old.len() {
            array.remove(edits, labels.len()..old.len());
        } else if labels.len() > old.len() {
            let template = array
                .items
                .first()
                .map_or("", |n| &self.source[n.span.clone()]);
            let more = labels[old.len()..]
                .iter()
                .map(|s| syntax::quote(template, s))
                .collect::<Vec<_>>();
            array.insert(edits, old.len(), more.join(", "));
        }
    }
}
