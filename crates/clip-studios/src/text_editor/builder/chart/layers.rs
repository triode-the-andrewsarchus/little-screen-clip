//! Add and reorder complete mark specifications. Shared data and transforms
//! stay at the chart root when a Vega-Lite unit becomes a layered chart.
use super::*;
use serde_json::json;

mod panel;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Default, PartialEq)]
enum Overlay {
    #[default]
    Line,
    Points,
    Labels,
}

#[derive(Default)]
pub(super) struct Draft {
    shape: Overlay,
    field: Option<usize>,
    color: Option<String>,
}

#[derive(Clone, Copy)]
enum Change<'a> {
    Duplicate,
    Move(usize),
    Remove,
    Add(Overlay, &'a str, &'a str),
}

fn object(entries: Vec<(&str, String)>) -> String {
    let pairs = entries
        .into_iter()
        .map(|(key, value)| format!(r#""{key}": {value}"#))
        .collect::<Vec<_>>();
    format!("{{{}}}", pairs.join(", "))
}

impl Sheet<'_> {
    fn stack(&self) -> Option<&Node> {
        self.root.get(if self.lite { "layer" } else { "marks" })
    }

    fn editable_stack(&self) -> bool {
        let items = self.stack().and_then(Node::items).unwrap_or_default();
        if self.lite {
            return items
                .iter()
                .all(|n| n.get("mark").is_some() && n.get("params").is_none())
                && self.root.get("params").is_none()
                && self.root.get("projection").is_none();
        }
        items.iter().all(|m| {
            m.text("type").is_some_and(|t| t != "group")
                && m.get("from")
                    .is_none_or(|_| dataset(self.root, m).is_some())
        })
    }

    fn change(&self, s: &str, action: Change<'_>) -> Option<(String, usize)> {
        if !self.editable_stack() {
            return None;
        }
        let index = self.layer.index.unwrap_or(0);
        let count = self.stack().and_then(Node::items).map_or(1, <[_]>::len);
        match action {
            Change::Move(to) if to != index => {
                let other = self.stack()?.items()?.get(to)?;
                Some((swap(s, [self.view.span.clone(), other.span.clone()]), to))
            }
            Change::Remove if count > 1 => {
                let edit = self.stack()?.remove_index(index)?;
                Some((patches(s, vec![edit]), index.min(count - 2)))
            }
            Change::Duplicate | Change::Add(..) if count < MAX_LAYERS => {
                self.append_layer(s, action, count)
            }
            _ => None,
        }
    }

    fn append_layer(&self, s: &str, action: Change<'_>, count: usize) -> Option<(String, usize)> {
        let mut edits = vec![];
        let raw = match action {
            Change::Duplicate => self.copy_mark(s)?,
            Change::Add(shape, field, color) if self.can_overlay() => {
                if !self.measures().any(|(_, f)| f.name == field) {
                    return None;
                }
                if self.lite {
                    self.lite_overlay(s, shape, field, color)?
                } else {
                    edits.extend(self.extend_domain(s, field));
                    self.vega_overlay(s, shape, field, color)?
                }
            }
            _ => return None,
        };
        if let Some(stack) = self.stack() {
            edits.push(stack.append(s, &raw)?);
        } else {
            let unit = self.copy_mark(s)?;
            edits.push(self.root.rename(s, "mark", "layer")?);
            edits.push(self.root.get("mark")?.patch(format!("[{unit}, {raw}]")));
            edits.extend(self.root.remove("encoding"));
        }
        Some((patches(s, edits), count))
    }

    fn copy_mark(&self, s: &str) -> Option<String> {
        if self.layer.index.is_some() {
            // A named mark can be a data source. Its copy needs a distinct identity.
            return Some(
                self.view
                    .changed(s, self.view.remove("name").into_iter().collect()),
            );
        }
        let mut entries = vec![("mark", self.view.get("mark")?.raw(s).to_owned())];
        if let Some(enc) = self.view.get("encoding") {
            entries.push(("encoding", enc.raw(s).to_owned()));
        }
        Some(object(entries))
    }

    // Preserve the category axis when working on horizontal bars.
    pub(super) fn overlay_axes(&self) -> [&'static str; 2] {
        let y = self.binding("y");
        let horizontal = if self.lite {
            matches!(y.and_then(|n| n.text("type")), Some("ordinal" | "nominal"))
        } else {
            let scale = y.and_then(|n| self.scale(n.text("scale")?));
            matches!(
                scale.and_then(|n| n.text("type")),
                Some("band" | "ordinal" | "point")
            )
        };
        if horizontal { ["y", "x"] } else { ["x", "y"] }
    }

    fn measures(&self) -> impl Iterator<Item = (usize, &Field)> {
        let category = self
            .binding(self.overlay_axes()[0])
            .and_then(|n| n.text("field"));
        self.layer.fields.iter().enumerate().filter(move |(_, f)| {
            matches!(f.kind, Kind::Number | Kind::Computed)
                && Some(f.name.as_str()) != category
                && !f.name.contains(['.', '[', ']', '\\'])
        })
    }

    fn can_overlay(&self) -> bool {
        let axes = self.overlay_axes();
        let measure = self.binding(axes[1]);
        let current = measure.and_then(|n| n.text("field"));
        axes.iter().all(|key| {
            self.can_assign(key) && self.binding(key).and_then(|n| n.text("field")).is_some()
        }) && measure
            .and_then(|n| n.text("type"))
            .is_none_or(|t| t == "quantitative")
            && self
                .measures()
                .any(|(_, f)| Some(f.name.as_str()) == current)
    }

    // Connecting each category in input order makes a zigzag across
    // neighbouring groups. Keep each series on its own line instead.
    fn line_groups(&self, s: &str) -> Option<String> {
        if let Some(detail) = self.binding("detail") {
            return Some(detail.raw(s).to_owned());
        }
        let groups = ["xOffset", "yOffset"]
            .into_iter()
            .filter_map(|key| self.binding(key)?.text("field"))
            .map(|field| json!({"field": field, "type": "nominal"}))
            .collect::<Vec<_>>();
        match &groups[..] {
            [] => None,
            [one] => Some(one.to_string()),
            _ => serde_json::to_string(&groups).ok(),
        }
    }

    fn lite_overlay(&self, s: &str, shape: Overlay, field: &str, color: &str) -> Option<String> {
        let [base, value] = self.overlay_axes();
        let original = self.binding(value)?;
        let updated = original.changed(s, vec![original.get("field")?.patch(quote(field))]);
        let mut encoding = vec![
            (base, self.binding(base)?.raw(s).to_owned()),
            (value, updated),
        ];
        for offset in ["xOffset", "yOffset"] {
            if let Some(group) = self.binding(offset) {
                encoding.push((offset, group.raw(s).to_owned()));
            }
        }
        if shape == Overlay::Line
            && let Some(detail) = self.line_groups(s)
        {
            encoding.push(("detail", detail));
        }
        let mark = match shape {
            Overlay::Line => json!({"type":"line","strokeWidth":2.5,"color":color}),
            Overlay::Points => json!({"type":"point","filled":true,"size":72,"color":color}),
            Overlay::Labels => {
                let mut text = vec![("field", quote(field)), ("type", quote("quantitative"))];
                if let Some(agg) = original.get("aggregate") {
                    text.push(("aggregate", agg.raw(s).to_owned()));
                }
                encoding.push(("text", object(text)));
                if value == "x" {
                    json!({"type":"text","align":"left","dx":8,"color":color})
                } else {
                    json!({"type":"text","dy":-10,"color":color})
                }
            }
        };
        let mut entries = vec![("mark", mark.to_string()), ("encoding", object(encoding))];
        if self.layer.index.is_some() {
            for key in ["data", "transform"] {
                if let Some(value) = self.view.get(key) {
                    entries.push((key, value.raw(s).to_owned()));
                }
            }
        }
        Some(object(entries))
    }

    fn vega_overlay(&self, s: &str, shape: Overlay, field: &str, color: &str) -> Option<String> {
        let [base, value] = self.overlay_axes();
        let (kind, mut channels) = match shape {
            Overlay::Line => ("line", vec![("strokeWidth", r#"{"value": 2.5}"#.into())]),
            Overlay::Points => ("symbol", vec![("size", r#"{"value": 72}"#.into())]),
            Overlay::Labels => {
                let mut props = vec![("text", json!({"field":field}).to_string())];
                if value == "x" {
                    props.push(("baseline", r#"{"value": "middle"}"#.into()));
                    props.push(("dx", r#"{"value": 8}"#.into()));
                } else {
                    props.push(("align", r#"{"value": "center"}"#.into()));
                    props.push(("dy", r#"{"value": -8}"#.into()));
                }
                ("text", props)
            }
        };
        let ink = if shape == Overlay::Line {
            "stroke"
        } else {
            "fill"
        };
        channels.push((ink, json!({"value":color}).to_string()));
        let at = self
            .position(s, base, kind, None)
            .unwrap_or(self.own(base)?.raw(s).to_owned());
        channels.push((base, at));
        channels.push((value, self.position(s, value, kind, Some(field))?));
        Some(object(vec![
            ("type", quote(kind)),
            ("from", self.view.get("from")?.raw(s).to_owned()),
            ("encode", object(vec![("enter", object(channels))])),
        ]))
    }

    fn value_domain(&self, channel: &Node) -> Option<&Node> {
        let domain = self.scale(channel.text("scale")?)?.get("domain")?;
        let source = self.view.get("from")?.text("data")?;
        (domain.text("data") == Some(source)).then_some(domain)
    }

    // A new overlay must fit the shared value scale. Leave explicit ranges,
    // expressions, cross-dataset and compound domains in the author's hands.
    fn extend_domain(&self, s: &str, field: &str) -> Option<Patch> {
        let channel = self.binding(self.overlay_axes()[1])?;
        let domain = self.value_domain(channel)?;
        let current = channel.text("field")?;
        if let Some(fields) = domain.get("fields") {
            let names = fields.items()?;
            if !names.iter().any(|n| n.string() == Some(current))
                || names
                    .iter()
                    .any(|n| n.string().is_none_or(|name| name == field))
            {
                return None;
            }
            return fields.append(s, &quote(field));
        }
        if field == current || domain.text("field") != Some(current) {
            return None;
        }
        let key = domain.rename(s, "field", "fields")?;
        let value = domain.get("field")?;
        let list = value.patch(format!("[{}, {}]", value.raw(s), quote(field)));
        Some(domain.patch(domain.changed(s, vec![key, list])))
    }
}
