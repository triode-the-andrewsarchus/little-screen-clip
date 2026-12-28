//! PlantUML declaration details and role-preserving edits. A shorthand
//! without its own alias can itself be a link endpoint. Converting that
//! declaration to a different delimiter would also change its identity.
use super::*;

#[derive(Debug, Default)]
pub(super) struct Decoration {
    pub role: Option<Range<usize>>,
    pub stereotype: Option<Range<usize>>,
    pub color: Option<Range<usize>>,
    pub shorthand: bool,
}

impl Decoration {
    pub fn stereotype<'a>(&self, s: &'a str) -> &'a str {
        self.stereotype
            .as_ref()
            .map_or("", |span| &s[span.start + 2..span.end - 2])
    }

    pub fn color<'a>(&self, s: &'a str) -> &'a str {
        self.color.as_ref().map_or("", |span| &s[span.clone()])
    }

    pub fn change_role(&self, s: &str, n: &Element, kind: &str) -> Option<String> {
        let range = self.role.clone()?;
        if self.shorthand {
            if n.name.contains(['"', '\\']) {
                return None;
            }
            Some(replace(s, range, &format!("{kind} \"{}\"", n.name)))
        } else {
            Some(replace(s, range, kind))
        }
    }

    fn attribute(s: &str, current: &Option<Range<usize>>, place: usize, value: &str) -> String {
        if let Some(range) = current {
            let mut range = range.clone();
            if value.is_empty() && s[..range.start].ends_with(' ') {
                range.start -= 1;
            }
            replace(s, range, value)
        } else {
            replace(s, place..place, &format!(" {value}"))
        }
    }

    pub fn apply_stereotype(&self, s: &str, n: &Element, label: &str) -> String {
        let value = if label.is_empty() {
            String::new()
        } else {
            format!("<<{label}>>")
        };
        let at = self
            .color
            .as_ref()
            .map_or(n.header.end, |r| s[..r.start].trim_end().len());
        Self::attribute(s, &self.stereotype, at, &value)
    }

    pub fn apply_color(&self, s: &str, n: &Element, color: &str) -> String {
        Self::attribute(s, &self.color, n.header.end, color)
    }
}

/// Match the positional signatures bundled in the selected C4 library.
/// C4_Deployment imports C4_Container. Only C4_Component and C4_Dynamic
/// additionally provide component macros.
pub(super) fn palette(s: &str) -> Vec<&'static str> {
    let mut context = false;
    let mut container = false;
    let mut component = false;
    let mut deployment = false;
    for include in s
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("!include "))
    {
        let name = include
            .trim()
            .trim_matches(['<', '>'])
            .trim_end_matches(".puml");
        match name.rsplit('/').next() {
            Some("C4_Context") => context = true,
            Some("C4_Container") => container = true,
            Some("C4_Component" | "C4_Dynamic") => component = true,
            Some("C4_Deployment") => deployment = true,
            _ => {}
        }
    }
    mermaid::palette("C4Context")
        .into_iter()
        .filter(|kind| {
            if kind.starts_with("Component") {
                return component;
            }
            if kind.starts_with("Container") {
                return !context || container || component || deployment;
            }
            !mermaid::scope(kind) || kind.ends_with("Boundary") || deployment
        })
        .collect()
}

pub(super) fn semantic(style: &str) -> bool {
    matches!(style, "<<include>>" | "<<extend>>")
}

pub(super) fn arrow(style: &str) -> &str {
    if semantic(style) { "..>" } else { style }
}

impl Relation {
    pub(super) fn style<'a>(&'a self, s: &'a str, language: Language) -> &'a str {
        let op = &s[self.operator.clone()];
        let prefix = self.name.split_whitespace().next().unwrap_or("");
        if language == UseCases && op == "..>" && semantic(prefix) {
            prefix
        } else {
            op
        }
    }

    pub(super) fn restyle(&self, s: &str, choice: &str, language: Language) -> String {
        let mut edits = vec![(self.operator.clone(), arrow(choice).into())];
        let op = &s[self.operator.clone()];
        if op.starts_with('<') && !op.ends_with('>') {
            let [a, b] = self.ends.clone();
            edits.push((a.clone(), s[b.clone()].to_owned()));
            edits.push((b, s[a].to_owned()));
        }
        let old = self.style(s, language);
        if semantic(choice) {
            if let Some(label) = &self.label {
                if semantic(old) {
                    edits.push((label.start..label.start + old.len(), choice.into()));
                } else {
                    edits.push((label.start..label.start, format!("{choice} ")));
                }
            } else {
                edits.push((self.header.end..self.header.end, format!(" : {choice}")));
            }
        } else if semantic(old)
            && let Some(label) = &self.label
        {
            let tail = label.start + old.len();
            if tail < label.end {
                let next = tail + usize::from(s[tail..].starts_with(' '));
                edits.push((label.start..next, String::new()));
            } else if s[self.ends[1].end..label.start].trim() == ":" {
                edits.push((self.ends[1].end..label.end, String::new()));
            }
        }
        patches(s, edits)
    }
}
