//! Raw Vega marks use phase-specific encodings. An explicit shared scale is
//! a separate resource. Only follow a field change into a single-use domain.
use super::*;
use serde_json::json;

impl Sheet<'_> {
    pub(super) fn phase(&self, key: &str) -> Option<&Node> {
        let encode = self.view.get("encode")?;
        let update = encode.get("update");
        let enter = encode.get("enter");
        update.filter(|n| n.get(key).is_some()).or(enter).or(update)
    }

    pub(super) fn vega_mark(&self, s: &str, next: &str) -> Option<String> {
        let mut edits = vec![self.view.get("type")?.patch(quote(next))];
        let Some(encode) = self.view.get("encode") else {
            return Some(patches(s, edits));
        };
        for phase in ["enter", "update"].iter().filter_map(|key| encode.get(key)) {
            let mut changes = self.convert_paint(s, phase, next);
            for (axis, span) in [("x", "width"), ("y", "height")] {
                if let Some(change) = self.position(s, axis, next, None)
                    && self.phase(axis).is_some_and(|p| std::ptr::eq(phase, p))
                {
                    changes.push((axis, change));
                    if next == "rect" && self.own(span).is_none() {
                        let scale = self.own(axis)?.text("scale")?;
                        changes.push((span, json!({"scale":scale,"band":1}).to_string()));
                    }
                }
            }
            if !changes.is_empty() {
                edits.push(phase.set_many(s, &changes)?);
            }
        }
        Some(patches(s, edits))
    }

    fn convert_paint(&self, s: &str, phase: &Node, next: &str) -> Vec<(&'static str, String)> {
        let (paint, other) = if matches!(next, "line" | "rule") {
            ("stroke", "fill")
        } else {
            ("fill", "stroke")
        };
        let mut changes = vec![];
        let Some(value) = self.own(other) else {
            return changes;
        };
        let absent = self
            .own(paint)
            .is_none_or(|n| n.get("value").is_some_and(|v| v.raw(s) == "null"));
        if absent && self.phase(paint).is_some_and(|p| std::ptr::eq(p, phase)) {
            changes.push((paint, value.raw(s).to_owned()));
        }
        if absent && next == "line" && self.phase(other).is_some_and(|p| std::ptr::eq(p, phase)) {
            changes.push(("fill", r#"{"value":null}"#.into()));
        }
        changes
    }

    // Rectangles start at the band edge. Other marks and overlays belong at
    // the tick, halfway across it. Respect explicit fractions and offsets.
    pub(super) fn position(
        &self,
        s: &str,
        key: &str,
        next: &str,
        field: Option<&str>,
    ) -> Option<String> {
        let channel = self.own(key)?;
        let mut changes = vec![];
        if let Some(name) = field {
            changes.push(channel.get("field")?.patch(quote(name)));
        }
        let scale = channel.text("scale").and_then(|name| self.scale(name));
        if scale.and_then(|n| n.text("type")) == Some("band") && channel.get("offset").is_none() {
            let band = channel.get("band");
            if next != "rect" && self.mark() == "rect" && band.is_none() {
                changes.push(channel.set(s, "band", "0.5")?);
            } else if next == "rect" && band.and_then(Node::number) == Some(0.5) {
                changes.push(channel.remove("band")?);
            }
        }
        (!changes.is_empty()).then(|| channel.changed(s, changes))
    }

    pub(super) fn scale(&self, name: &str) -> Option<&Node> {
        self.root
            .elements("scales")
            .iter()
            .find(|n| n.text("name") == Some(name))
    }

    pub(super) fn can_bind_vega(&self, key: &str) -> bool {
        self.phase(key).is_some_and(Node::object)
            && (self.own(key).and_then(|n| n.text("field")).is_some()
                || dataset(self.root, self.view).is_some()
                    && self.root.get("scales").is_none_or(|n| n.items().is_some()))
    }

    pub(super) fn compatible(&self, key: &str, f: &Field) -> bool {
        if f.name.contains(['.', '[', ']', '\\']) {
            return false;
        }
        if self.lite {
            return !matches!(key, "size" | "opacity")
                || !matches!(f.kind, Kind::Text | Kind::Bool);
        }
        if matches!(key, "size" | "opacity") && !matches!(f.kind, Kind::Number | Kind::Computed) {
            return false;
        }
        let Some(name) = self.own(key).and_then(|c| c.text("scale")) else {
            return true;
        };
        let scale_type = self
            .scale(name)
            .and_then(|n| n.text("type"))
            .unwrap_or("linear");
        matches!(f.kind, Kind::Number | Kind::Computed)
            || matches!(scale_type, "band" | "ordinal" | "point" | "time" | "utc")
    }

    pub(super) fn assign_vega(&self, s: &str, key: &str, field: &Field) -> Option<String> {
        let phase = self.phase(key)?;
        let previous = phase.get(key);
        let mut edits = vec![];
        if let Some(ch) = previous.filter(|n| n.text("field").is_some()) {
            edits.push(ch.set(s, "field", quote(&field.name))?);
            if let Some(domain) = self.dedicated_domain(ch) {
                edits.push(domain.set(s, "field", quote(&field.name))?);
            }
        } else if key == "text" {
            edits.push(phase.set(s, key, json!({"field":field.name}).to_string())?);
        } else {
            let (name, scale) = self.make_scale(s, key, field)?;
            edits.push(scale);
            let raw = json!({"field":field.name, "scale":name});
            edits.push(phase.set(s, key, raw.to_string())?);
        }
        Some(patches(s, edits))
    }

    fn dedicated_domain(&self, ch: &Node) -> Option<&Node> {
        let name = ch.text("scale")?;
        let domain = self.scale(name)?.get("domain")?;
        let data = self.view.get("from")?.text("data")?;
        if domain.text("data") != Some(data) || domain.text("field") != ch.text("field") {
            return None;
        }
        let count = self
            .root
            .elements("marks")
            .iter()
            .filter_map(|m| m.get("encode"))
            .flat_map(Node::props)
            .flat_map(|(_, _, phase)| phase.props())
            .filter(|(_, _, n)| n.text("scale") == Some(name) && n.get("field").is_some())
            .take(2)
            .count();
        (count == 1).then_some(domain)
    }

    fn make_scale(&self, s: &str, key: &str, field: &Field) -> Option<(String, Patch)> {
        let data = self.view.get("from")?.text("data")?;
        let name = (1..=128)
            .map(|i| format!("{key}_{i}"))
            .find(|n| self.scale(n).is_none())?;
        let discrete = matches!(field.kind, Kind::Text | Kind::Bool);
        let kind = if discrete { "point" } else { "linear" };
        let (mode, range) = match key {
            "x" => (kind, json!("width")),
            "y" => (kind, json!("height")),
            "size" => ("linear", json!([24, 480])),
            "opacity" => ("linear", json!([0.12, 1])),
            "fill" | "stroke" => ("ordinal", json!({"scheme":"category10"})),
            _ => return None,
        };
        let raw = json!({"name":name,"type":mode,"range":range,"domain":{"data":data,"field":field.name}});
        let patch = match self.root.get("scales") {
            Some(scales) => scales.append(s, &raw.to_string())?,
            None => self.root.set(s, "scales", format!("[{raw}]"))?,
        };
        Some((name, patch))
    }
}
