use super::*;

pub(super) fn quoted_text(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        if matches!(c, '"' | '\\' | '$') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

pub(in crate::text_editor::builder::graph) fn valid(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 1024 && !value.chars().any(char::is_control)
}

fn quoted(s: &str, span: &Range<usize>, value: &str) -> String {
    replace(s, span.clone(), &literal(s, span, value))
}
pub(super) fn literal(s: &str, span: &Range<usize>, value: &str) -> String {
    let old = &s[span.clone()];
    if old.starts_with('\'') && !value.contains('\'') {
        format!("'{value}'")
    } else if !old.starts_with(['"', '\''])
        && plain(value)
        && !matches!(value, "null" | "suspend" | "unsuspend")
    {
        value.to_string()
    } else {
        quoted_text(value)
    }
}

impl Edge {
    pub(super) fn dashed(&self, s: &str) -> bool {
        self.dashed.as_ref().is_some_and(|span| {
            s[span.clone()]
                .trim_matches('"')
                .parse::<f32>()
                .is_ok_and(|v| v > 0.)
        })
    }

    pub(super) fn toggle(&self, s: &str, link: &Link) -> String {
        if let Some(at) = &self.dashed {
            return quoted(s, at, if self.dashed(s) { "0" } else { "4" });
        }
        self.insert_style(s, link, "style.stroke-dash: 4")
    }

    pub(super) fn stroke(&self, s: &str, link: &Link, color: &str) -> String {
        let value = format!("\"{color}\"");
        if let Some(at) = &link.props.stroke {
            return replace(s, at.clone(), &value);
        }
        self.insert_style(s, link, &format!("style.stroke: {value}"))
    }

    fn insert_style(&self, s: &str, link: &Link, style: &str) -> String {
        if let Some(r) = &self.block {
            let at = r.start + 1;
            let sep = if s[at..r.end - 1].trim().is_empty() {
                ""
            } else {
                ";"
            };
            return replace(s, at..at, &format!(" {style}{sep}"));
        }
        let colon = if link.span.is_some() { "" } else { ":" };
        let at = link.range.end;
        replace(s, at..at, &format!("{colon} {{ {style} }}"))
    }

    pub(super) fn label(&self, s: &str, link: &Link, name: &str) -> String {
        if let Some(span) = &link.span {
            return quoted(s, span, name);
        }
        let name = quoted_text(name);
        let (at, text) = match &self.block {
            Some(r) => (r.start, format!("{name} ")),
            None => (self.label_at, format!(": {name}")),
        };
        replace(s, at..at, &text)
    }
}

impl Node {
    pub(in crate::text_editor::builder::graph) fn d2_color(
        &self,
        s: &str,
        key: &str,
        span: &Option<Range<usize>>,
        color: &str,
    ) -> String {
        if let Some(r) = span {
            replace(s, r.clone(), &format!("\"{color}\""))
        } else {
            insert(s, s.len(), &format!("{}.style.{key}: \"{color}\"", self.id))
        }
    }
    pub(in crate::text_editor::builder::graph) fn d2_label(
        &self,
        s: &str,
        name: &str,
    ) -> Option<String> {
        if self.fixed_label {
            return None;
        }
        Some(match &self.span {
            Some(span) => quoted(s, span, name),
            None => insert(
                s,
                s.len(),
                &format!("{}.label: {}", self.id, quoted_text(name)),
            ),
        })
    }
}

impl palette::Create {
    pub(in crate::text_editor::builder::graph) fn relation(
        &self,
        a: &str,
        b: &str,
        label: &str,
    ) -> String {
        let mut text = format!("{a} {} {b}", self.arrow.token());
        if !label.is_empty() || self.dashed {
            text.push(':');
        }
        if !label.is_empty() {
            text.push(' ');
            text.push_str(&quoted_text(label));
        }
        if self.dashed {
            text.push_str(" { style.stroke-dash: 4 }");
        }
        text
    }
}

impl Graph {
    pub(in crate::text_editor::builder::graph) fn add_inside(
        &self,
        s: &str,
        i: usize,
    ) -> (String, String) {
        let id = format!("{}.{}", self.nodes[i].id, self.next_id(s));
        let draft = insert(s, self.end, &self.declare(&id, self.name.trim()));
        (id, draft)
    }

    pub(in crate::text_editor::builder::graph) fn d2_removal(
        &self,
        s: &str,
        i: usize,
    ) -> Option<Range<usize>> {
        self.removable_d2(s, i.into())
    }
}
