//! Structural signal edits use declaration paths, never a display-name search.
use super::*;

#[derive(Clone, Debug)]
pub enum SignalEdit {
    Rename(String),
    Timing {
        period: f64,
        phase: f64,
    },
    /// Add a sibling initialized to a supported state.
    Add(u8),
    Duplicate,
    MoveTo(usize),
    Remove,
    Group {
        through: usize,
        name: String,
    },
    RenameGroup(String),
    Ungroup,
}

fn data_labels(value: Option<&Value>) -> (Vec<String>, bool) {
    match value {
        None => (vec![], true),
        Some(Value::String(value)) => (value.split_whitespace().map(str::to_owned).collect(), true),
        Some(Value::Array(values)) => (
            values
                .iter()
                .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
                .collect(),
            values.iter().all(Value::is_string),
        ),
        _ => (vec![], false),
    }
}

impl Document {
    pub(super) fn collect_lanes(
        &mut self,
        value: &Value,
        path: &mut Vec<usize>,
        groups: &mut Vec<String>,
        gap: &mut bool,
    ) -> Result<(), String> {
        if let Some(items) = value.as_array() {
            let title = !path.is_empty() && items.first().is_some_and(Value::is_string);
            if title {
                groups.push(items[0].as_str().unwrap_or_default().into());
            }
            for (index, item) in items.iter().enumerate() {
                path.push(index);
                self.collect_lanes(item, path, groups, gap)?;
                path.pop();
            }
            if title {
                groups.pop();
            }
        } else if value.is_object() {
            self.add_lane(value, path, groups, gap)?;
        }
        Ok(())
    }

    fn add_lane(
        &mut self,
        value: &Value,
        path: &[usize],
        groups: &[String],
        gap: &mut bool,
    ) -> Result<(), String> {
        let nodes = value["node"].as_str().unwrap_or("");
        let node_string = value.get("node").is_none_or(Value::is_string)
            && nodes.is_ascii()
            && nodes.len() <= 8192;
        self.plain_edges &= node_string;
        let markers = nodes.bytes().filter(|b| *b != b'.');
        self.reserved.extend(markers.clone());
        let Some(wave) = value["wave"].as_str() else {
            *gap = true;
            self.hidden.extend(markers);
            return Ok(());
        };
        let syntax = self.signals().at(path);
        if !syntax.fields.contains_key("wave") {
            return Err("Missing wave literal".into());
        }
        let (data, plain_data) = data_labels(value.get("data"));
        self.lanes.push(Lane {
            name: value["name"].as_str().unwrap_or("Unnamed signal").into(),
            wave: wave.into(),
            period: value["period"].as_f64().unwrap_or(1.),
            phase: value["phase"].as_f64().unwrap_or(0.),
            groups: groups.to_vec(),
            spacer_before: std::mem::take(gap),
            samples: pattern::samples(wave, &data),
            nodes: if node_string {
                nodes.into()
            } else {
                String::new()
            },
            span: syntax.span.clone(),
            path: path.to_vec(),
            name_field: value["name"].is_string(),
            plain_name: value.get("name").is_none_or(Value::is_string),
            plain_data,
            data,
            node_string,
        });
        Ok(())
    }

    pub(super) fn signal(
        &self,
        row: usize,
        change: SignalEdit,
        edits: &mut Edits,
    ) -> Result<(), String> {
        let lane = self.lane(row)?;
        let object = self.object(lane);
        match change {
            SignalEdit::Rename(text) => {
                if !lane.plain_name || text.len() > 4096 {
                    return Err("Use Source for long or formatted names.".into());
                }
                object.set_string(edits, &self.source, "name", &text);
            }
            SignalEdit::Timing { period, phase } => {
                if !(period > 0. && period <= 4096. && phase.abs() <= 4096.) {
                    return Err(
                        "Use a positive period up to 4096 and a phase from −4096 to 4096.".into(),
                    );
                }
                if lane.period != period {
                    object.set(edits, "period", period.to_string());
                }
                if lane.phase != phase {
                    object.set(edits, "phase", phase.to_string());
                }
            }
            SignalEdit::Add(code) => {
                let kind = match code {
                    b'p' => "clock",
                    b'=' => "bus",
                    b'0' => "signal",
                    _ => return Err("Unknown signal template".into()),
                };
                let name = format!("{kind}_{}", self.lanes.len() + 1);
                let wave = format!(
                    "{}{}",
                    char::from(code),
                    ".".repeat(lane.wave.len().clamp(1, 8192) - 1)
                );
                let signal = format!(r#"{{"name": "{name}", "wave": "{wave}"}}"#);
                self.insert_after(lane, signal, edits);
            }
            SignalEdit::Duplicate => self.duplicate(lane, edits)?,
            SignalEdit::MoveTo(other) => self.move_to(row, other, edits)?,
            SignalEdit::Remove => self.remove(lane, edits)?,
            other => self.group(row, other, edits)?,
        }
        Ok(())
    }

    fn insert_after(&self, lane: &Lane, signal: String, edits: &mut Edits) {
        let at = lane.span.end;
        let indent = self.source[..lane.span.start]
            .rsplit_once('\n')
            .map(|(_, end)| end)
            .filter(|s| s.trim().is_empty());
        let newline = if self.source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let space = indent.map_or(" ".into(), |pad| format!("{newline}{pad}"));
        edits.push((at..at, format!(",{space}{signal}")));
    }

    fn duplicate(&self, lane: &Lane, edits: &mut Edits) -> Result<(), String> {
        if !lane.node_string {
            return Err("Use Source to duplicate signals with custom markers.".into());
        }
        let mut changes = vec![];
        let object = self.object(lane);
        if lane.name_field {
            object.set_string(
                &mut changes,
                &self.source,
                "name",
                &format!("{} copy", lane.name),
            );
        }
        if !lane.nodes.is_empty() {
            object.set_string(&mut changes, &self.source, "node", "");
        }
        for (span, _) in &mut changes {
            span.start -= lane.span.start;
            span.end -= lane.span.start;
        }
        let signal = syntax::apply(&self.source[lane.span.clone()], changes)?;
        self.insert_after(lane, signal, edits);
        Ok(())
    }

    fn remove(&self, lane: &Lane, edits: &mut Edits) -> Result<(), String> {
        let (index, parent) = lane.sibling();
        let array = self.signals().at(parent);
        if self.lanes.len() <= 1 || array.items.len() <= 1 + usize::from(!parent.is_empty()) {
            return Err(
                "Keep at least one signal. Ungroup a lone member before removing it.".into(),
            );
        }
        if !self.plain_edges || lane.nodes.bytes().any(|id| self.connected(id)) {
            return Err("Move or remove linked markers before deleting this signal.".into());
        }
        array.remove(edits, index..index + 1);
        Ok(())
    }

    fn move_to(&self, from: usize, to: usize, edits: &mut Edits) -> Result<(), String> {
        let first = self.lane(from)?;
        let last = self.lane(to)?;
        if !first.sibling_of(last) {
            return Err("Move signals within one group at a time.".into());
        }
        let steps = from.min(to)..from.max(to);
        let slice = &self.lanes[steps.start..=steps.end];
        if slice.iter().any(|l| !l.sibling_of(first)) {
            return Err("Move adjacent signals within one group.".into());
        }
        let spans = slice.iter().map(|lane| lane.span.clone()).collect();
        syntax::rotate(&self.source, edits, spans, from < to);
        Ok(())
    }

    fn group(&self, row: usize, change: SignalEdit, edits: &mut Edits) -> Result<(), String> {
        let lane = self.lane(row)?;
        let (_, parent) = lane.sibling();
        let group = self.signals().at(parent);
        match change {
            SignalEdit::Group { through, name } => {
                let end = self.lane(through)?;
                if through < row || !lane.sibling_of(end) || name.trim().is_empty() {
                    return Err("Name a group of neighboring signals.".into());
                }
                let start = lane.span.start;
                let stop = end.span.end;
                edits.push((start..start, format!("[{}, ", syntax::quote("", &name))));
                edits.push((stop..stop, "]".into()));
            }
            SignalEdit::RenameGroup(name) if self.named_group(row) => {
                let label = group.items[0].span.clone();
                edits.push((label.clone(), syntax::quote(&self.source[label], &name)));
            }
            SignalEdit::Ungroup if self.named_group(row) => group.unwrap_group(edits),
            _ => return Err("Choose a named group.".into()),
        }
        Ok(())
    }

    pub fn named_group(&self, row: usize) -> bool {
        let Some(lane) = self.lanes.get(row) else {
            return false;
        };
        let (_, parent) = lane.sibling();
        !parent.is_empty()
            && self
                .signals()
                .at(parent)
                .items
                .first()
                .is_some_and(|label| self.source[label.span.clone()].starts_with(['\'', '"']))
    }
}

impl Lane {
    fn sibling(&self) -> (usize, &[usize]) {
        let (&index, parent) = self.path.split_last().expect("Indexed signal array item");
        (index, parent)
    }

    pub fn sibling_of(&self, other: &Self) -> bool {
        self.sibling().1 == other.sibling().1
    }
}
