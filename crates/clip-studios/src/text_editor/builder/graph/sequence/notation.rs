//! Line-based sequence forms share the event model. Keep unknown directives
//! and comments outside editable spans and never reorder across them.
use super::*;
use regex::{Captures, Regex};
use std::sync::LazyLock;

static ARROW: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^([\w.]+(?:-[\w.]+)*)\s*",
        r"(<<--?>>|--?(?:>>?|x|\)|\\|/)?[+-]?|<<--?|<--?)\s*",
        r"([\w.]+(?:-[\w.]+)*)\s*(\+\+|--)?\s*(?::\s*(.*))?$",
    ))
    .unwrap()
});
static PERSON: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^(actor|participant|boundary|control|database|collections|entity|queue)\s+",
        r#"(?:"([^"]+)"\s+as\s+([\w.-]+)|([\w.-]+)(?:\s+as\s+(?:"([^"]+)"|(.+?)))?)"#,
        r"(?:\s+(#[0-9a-f]{6}))?$",
    ))
    .unwrap()
});

pub(in crate::text_editor::builder::graph) fn parse(
    format: Format,
    s: &str,
) -> Result<Graph, String> {
    let mermaid = format == Format::Mermaid;
    let end = if mermaid {
        s.len()
    } else {
        s.rfind("@enduml").ok_or("Missing @enduml.")?
    };
    let mut g = Graph::blank(format, true, end);
    let mut signals = vec![];
    let header = if mermaid {
        "sequenceDiagram"
    } else {
        "@startuml"
    };
    let mut lines = statements(&s[..end]);
    lines
        .find(|(line, ..)| line.trim_start_matches('\u{feff}').starts_with(header))
        .ok_or("Check the sequence diagram header.")?;
    let mut default_fill = None;
    for (line, start, range) in lines {
        if line.is_empty() || line.starts_with("%%") || line.starts_with('\'') {
            continue;
        }
        let item = Line { line, start, range };
        if let Some(color) = line.strip_prefix("skinparam ParticipantBackgroundColor ") {
            default_fill = Some(start + line.len() - color.len()..start + line.len());
            continue;
        }
        item.read(&mut g, &mut signals)?;
        g.enforce_limits()?;
        if g.lanes.events.len() > 512 {
            return Err("Design view fits 512 timeline rows.".into());
        }
    }
    for n in &mut g.nodes {
        n.inherited.fill = default_fill.clone();
    }
    g.finish_timeline(signals);
    Ok(g)
}

struct Line<'a> {
    line: &'a str,
    start: usize,
    range: Range<usize>,
}
impl Line<'_> {
    fn read(&self, g: &mut Graph, signals: &mut Vec<(usize, usize, bool)>) -> Result<(), String> {
        if let Some(c) = PERSON.captures(self.line) {
            self.participant(g, &c);
        } else if !self.message(g)? {
            self.directive(g, signals)?;
        }
        Ok(())
    }

    fn span(&self, c: &Captures<'_>, i: usize) -> Option<Range<usize>> {
        c.get(i)
            .map(|v| self.start + v.start()..self.start + v.end())
    }
    fn participant(&self, g: &mut Graph, c: &Captures<'_>) {
        let id = c.get(3).or_else(|| c.get(4)).unwrap().as_str();
        let i = g.index(id);
        let node = &mut g.nodes[i];
        node.line = Some(self.range.clone());
        node.props.fill = self.span(c, 7);
        if c[1].eq_ignore_ascii_case("actor") {
            g.lanes.actors.push(i);
        }
        if let Some(k) = [2, 5, 6].into_iter().find(|&k| c.get(k).is_some()) {
            node.name = c[k].into();
            node.span = self.span(c, k);
        }
    }
    fn message(&self, g: &mut Graph) -> Result<bool, String> {
        let Some(c) = ARROW.captures(self.line) else {
            return Ok(false);
        };
        let op = &c[2];
        let backwards = op.starts_with('<') && !op.ends_with('>');
        let mut ends = [self.span(&c, 1).unwrap(), self.span(&c, 3).unwrap()];
        let mut pair = [g.index(&c[1]), g.index(&c[3])];
        if backwards {
            ends.swap(0, 1);
            pair.swap(0, 1);
        }
        let activation = if g.format == Format::Plantuml {
            c.get(4).and_then(|v| v.as_str().chars().next())
        } else if !backwards && op.len() > 1 {
            op.chars()
                .last()
                .filter(|v| matches!(v, '+' | '-') && op.contains('>'))
        } else {
            None
        };
        let text = c.get(5).map_or("", |m| m.as_str());
        let compound = g.format == Format::Mermaid && text.contains(';');
        if compound {
            return Err("Split semicolon-separated messages onto separate lines in Source.".into());
        }
        let holder = self.span(&c, 5);
        let arrow = if op.starts_with('<') && op.ends_with('>') {
            Arrow::Both
        } else if matches!(op, "-" | "--") {
            Arrow::Line
        } else {
            Arrow::Forward
        };
        g.links.push(Link {
            from: pair[0],
            to: pair[1],
            range: self.range.clone(),
            operator: self.span(&c, 2),
            activation,
            line: Some(self.range.clone()),
            label: text.into(),
            span: holder,
            reply: op.contains("--"),
            arrow,
            ..Default::default()
        });
        let asynchronous = if g.format == Format::Mermaid {
            op.contains(')')
        } else {
            op.contains(">>") || op.contains("<<")
        };
        g.lanes.message(Message {
            ends: Some(ends),
            asynchronous,
            ..Default::default()
        });
        Ok(true)
    }

    fn directive(
        &self,
        g: &mut Graph,
        signals: &mut Vec<(usize, usize, bool)>,
    ) -> Result<(), String> {
        let (key, tail) = self.line.split_once(' ').unwrap_or((self.line, ""));
        let key = key.to_ascii_lowercase();
        if matches!(key.as_str(), "activate" | "deactivate") {
            if let Some(i) = g
                .nodes
                .iter()
                .position(|n| n.id == tail.split_whitespace().next().unwrap_or_default())
            {
                let active = key == "activate";
                let at = g.lanes.events.len().saturating_sub(usize::from(active));
                signals.push((at, i, active));
            }
            return Ok(());
        }
        let kind = match key.as_str() {
            "loop" | "alt" | "par" | "opt" | "rect" | "critical" | "break" | "group" | "box" => {
                BandKind::Begin
            }
            "and" | "else" | "option" => BandKind::Branch,
            "end" => BandKind::End,
            "note" | "hnote" | "rnote" => BandKind::Note,
            "==" | "..." => BandKind::Divider,
            "class" | "object" | "component" | "usecase" | "state" | "interface" | "start"
            | "(*)" => return Err("This PlantUML drawing uses a different diagram family.".into()),
            _ => return Ok(()),
        };
        let end = self.start + self.line.len();
        let body = match kind {
            BandKind::Note => self
                .line
                .find(':')
                .map(|k| trimmed(self.line, self.line.len().min(k + 1)..self.line.len()))
                .map(|r| self.start + r.start..self.start + r.end),
            BandKind::End => None,
            BandKind::Divider => None,
            _ if !tail.is_empty() => Some(end - tail.len()..end),
            _ => None,
        };
        let line = (kind == BandKind::Note && body.is_some()).then(|| self.range.clone());
        g.lanes.band(Band {
            kind,
            title: self.line.to_owned(),
            range: self.range.clone(),
            body,
            line,
        });
        Ok(())
    }
}
