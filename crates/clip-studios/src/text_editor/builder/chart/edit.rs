use super::*;
use serde_json::json;

impl Sheet<'_> {
    pub(super) fn gallery(&self) -> &'static [&'static str] {
        if self.lite {
            &[
                "bar", "line", "area", "point", "circle", "tick", "square", "rect",
            ]
        } else {
            &["rect", "line", "area", "symbol", "rule"]
        }
    }

    pub(super) fn mark_edit(&self, s: &str, next: &str) -> Option<String> {
        if self.lite {
            let mark = self.view.get("mark")?;
            let target = mark.get("type").unwrap_or(mark);
            return Some(replace(s, target.span.clone(), &quote(next)));
        }
        self.vega_mark(s, next)
    }

    pub(super) fn own(&self, key: &str) -> Option<&Node> {
        if self.lite {
            return self.view.get("encoding")?.get(key);
        }
        self.phase(key)?.get(key)
    }

    pub(super) fn binding(&self, key: &str) -> Option<&Node> {
        self.own(key)
            .or_else(|| self.lite.then_some(self.root)?.get("encoding")?.get(key))
    }

    pub(super) fn can_assign(&self, key: &str) -> bool {
        if !self.lite && !self.can_bind_vega(key) {
            return false;
        }
        self.binding(key).is_none_or(|n| {
            let constant = n.props().len() == 1
                && n.get("value").is_some()
                && (!self.lite || matches!(key, "color" | "size" | "opacity" | "text"));
            n.object()
                && n.get("condition").is_none()
                && n.get("signal").is_none()
                && (n.text("field").is_some() || constant)
        })
    }

    pub(super) fn assign(&self, s: &str, key: &str, i: usize) -> Option<String> {
        if !self.can_assign(key) {
            return None;
        }
        let field = self.layer.fields.get(i)?;
        if !self.compatible(key, field) {
            return None;
        }
        if !self.lite {
            return self.assign_vega(s, key, field);
        }
        let mut entries = vec![("field", quote(&field.name))];
        let previous = self.binding(key);
        if previous.and_then(|n| n.text("field")) == Some(&field.name) {
            return None;
        }
        let kind = match (key, field.kind) {
            ("shape" | "xOffset" | "yOffset", _) => "nominal",
            (_, Kind::Number) => "quantitative",
            (_, Kind::Temporal) => "temporal",
            (_, Kind::Ordinal) => "ordinal",
            (_, Kind::Computed) => previous
                .and_then(|n| n.text("type"))
                .unwrap_or("quantitative"),
            _ => "nominal",
        };
        if !matches!(key, "xOffset" | "yOffset" | "x2" | "y2")
            || previous.is_some_and(|n| n.get("type").is_some())
        {
            entries.push(("type", quote(kind)));
        }
        let raw = if let Some(existing) = previous.filter(|ch| ch.get("field").is_some()) {
            let remove = (kind == "nominal"
                && existing
                    .text("aggregate")
                    .is_some_and(|a| !matches!(a, "count" | "distinct" | "valid" | "missing")))
            .then_some("aggregate");
            existing.changed(s, vec![existing.update(s, &entries, remove)?])
        } else {
            json!({"field":field.name,"type":kind}).to_string()
        };
        let patch = self.lite_channel(s, key, &raw)?;
        Some(patches(s, vec![patch]))
    }

    fn lite_channel(&self, s: &str, key: &str, raw: &str) -> Option<Patch> {
        match self.view.get("encoding") {
            Some(enc) => enc.set(s, key, raw),
            None => self
                .view
                .set(s, "encoding", format!("{{{}: {raw}}}", quote(key))),
        }
    }

    pub(super) fn property(
        &self,
        s: &str,
        key: &str,
        prop: &str,
        new: Option<String>,
    ) -> Option<String> {
        let channel = self.binding(key)?;
        let patch = match new {
            Some(value) => channel.set(s, prop, value)?,
            None => channel.remove(prop)?,
        };
        if self.own(key).is_some() {
            return Some(patches(s, vec![patch]));
        }
        let updated = channel.changed(s, vec![patch]);
        Some(patches(s, vec![self.lite_channel(s, key, &updated)?]))
    }

    // A Vega mark needs a literal fallback when detaching its paint.
    // Leave the scale intact since other marks and legends may depend on it.
    pub(super) fn fixed_style(&self, key: &str) -> Option<serde_json::Value> {
        let binding = self.own(key)?;
        if self.lite
            || binding.text("field").is_none()
            || binding
                .props()
                .iter()
                .any(|(k, _, _)| !matches!(k.as_str(), "scale" | "field"))
            || binding
                .get("scale")
                .is_some_and(|scale| scale.string().is_none())
        {
            return None;
        }
        match key {
            "fill" | "stroke" => Some(json!(crate::text_editor::PAINTS[0])),
            "opacity" => Some(json!(1)),
            "size" => Some(json!(64)),
            _ => None,
        }
    }

    pub(super) fn clear(&self, s: &str, key: &str) -> Option<String> {
        let change = if self.lite {
            self.view.get("encoding")?.remove(key)?
        } else {
            let fixed = self.fixed_style(key)?;
            self.own(key)?.patch(json!({"value":fixed}).to_string())
        };
        Some(patches(s, vec![change]))
    }

    pub(super) fn can_transpose(&self) -> bool {
        self.lite
            && self.own("x").is_some()
            && self.own("y").is_some()
            && ["xOffset", "yOffset", "x2", "y2"]
                .iter()
                .all(|k| self.own(k).is_some() || self.binding(k).is_none())
    }

    pub(super) fn transpose(&self, s: &str) -> Option<String> {
        if !self.can_transpose() {
            return None;
        }
        let enc = self.view.get("encoding")?;
        let mut edits = vec![];
        for (x, y) in [("x", "y"), ("xOffset", "yOffset"), ("x2", "y2")] {
            match (enc.get(x), enc.get(y)) {
                (Some(a), Some(b)) => edits.extend([a.patch(b.raw(s)), b.patch(a.raw(s))]),
                (Some(_), None) => edits.push(enc.rename(s, x, y)?),
                (None, Some(_)) => edits.push(enc.rename(s, y, x)?),
                (None, None) => {}
            }
        }
        Some(patches(s, edits))
    }
}
