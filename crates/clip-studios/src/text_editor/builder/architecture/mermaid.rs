//! Mermaid's C4 macros and PlantUML's C4 macros share the card and port
//! vocabulary. Only Mermaid has a typed, source-correlated model here.
use super::*;

pub(super) const LEVELS: [&str; 5] = [
    "C4Context",
    "C4Container",
    "C4Component",
    "C4Dynamic",
    "C4Deployment",
];

pub(super) fn level(s: &str) -> Option<&'static str> {
    let family = mermaid_family(s);
    LEVELS.into_iter().find(|&name| name == family)
}

pub(super) fn scope(kind: &str) -> bool {
    kind.ends_with("Boundary")
        || matches!(
            kind,
            "Deployment_Node"
                | "Deployment_Node_L"
                | "Deployment_Node_R"
                | "Node"
                | "Node_L"
                | "Node_R"
        )
}

pub(super) fn palette(level: &str) -> Vec<&'static str> {
    let mut types = vec![
        "Person",
        "Person_Ext",
        "System",
        "System_Ext",
        "SystemDb",
        "SystemQueue",
        "Container",
        "ContainerDb",
        "ContainerQueue",
        "Component",
        "ComponentDb",
        "ComponentQueue",
        "System_Boundary",
        "Container_Boundary",
        "Enterprise_Boundary",
        "Deployment_Node",
        "Node_L",
        "Node_R",
        "Container_Ext",
        "Component_Ext",
        "SystemDb_Ext",
        "SystemQueue_Ext",
        "ContainerDb_Ext",
        "ContainerQueue_Ext",
        "ComponentDb_Ext",
        "ComponentQueue_Ext",
    ];
    let main = match level {
        "C4Container" => "Container",
        "C4Component" => "Component",
        "C4Deployment" => "Deployment_Node",
        _ => "System",
    };
    types.sort_by_key(|kind| !kind.starts_with(main));
    types
}

type Span = Range<usize>;
pub(super) struct Native {
    pub level: &'static str,
    pub title: drawing::Title,
    pub alias: String,
    pub output: appearance::Output,
    pub references: BTreeMap<String, Vec<Span>>,
    pub styles: BTreeMap<(String, String), Vec<[Span; 2]>>,
}

impl Native {
    pub fn dynamic(&self) -> bool {
        self.level == "C4Dynamic"
    }

    pub fn id(&self, name: &str, fallback: &str) -> String {
        let mut base = name
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(26)
            .collect::<String>()
            .to_ascii_lowercase();
        if base.is_empty() || base.starts_with(|c: char| c.is_ascii_digit()) || base == "global" {
            base = fallback.to_ascii_lowercase();
        }
        self.unique(&base)
    }

    fn unique(&self, base: &str) -> String {
        let mut id = base.to_owned();
        let mut n = 1;
        while self.references.contains_key(&id) {
            n += 1;
            id = format!("{base}{n}");
        }
        id
    }

    pub fn member(&self, id: &str, kind: &str) -> String {
        let (child, label) = match kind {
            "Enterprise_Boundary" => ("System", "Application"),
            "Container_Boundary" => ("Component", "Controller"),
            _ => ("Container", "Service"),
        };
        let next = self.unique(&format!("{id}_{}", child.to_ascii_lowercase()));
        format!(r#"{child}({next}, "{label}")"#)
    }

    pub fn alias_problem(&self) -> Option<&'static str> {
        if self.alias.is_empty()
            || self.alias == "global"
            || !self
                .alias
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            Some("Use letters, numbers or underscores. The name global is reserved.")
        } else if self.references.contains_key(&self.alias) {
            Some("That alias is already in use.")
        } else {
            None
        }
    }

    pub fn rename(&self, s: &str, old: &str) -> Option<String> {
        if self.alias_problem().is_some() {
            return None;
        }
        let all = self.references.get(old)?;
        Some(patches(
            s,
            all.iter()
                .map(|r| (r.clone(), self.alias.clone()))
                .collect(),
        ))
    }
}

impl Diagram {
    pub(super) fn last_member(&self, i: usize) -> bool {
        self.native.is_some()
            && self.elements[i].parent.is_some_and(|parent| {
                self.elements
                    .iter()
                    .filter(|n| n.parent == Some(parent))
                    .count()
                    == 1
            })
    }

    pub(super) fn dissolve(&self, s: &str, i: usize) -> Option<String> {
        let group = &self.elements[i];
        let id = group.id.as_ref()?;
        if self.native.as_ref()?.references.get(id)?.len() > 1 {
            return None;
        }
        let body = group.body.as_ref()?;
        let all = edit::alone(s, &group.header, &group.body)?;
        let text = &s[body.clone()];
        if !text.starts_with(['\r', '\n']) || !text.rsplit_once('\n')?.1.trim().is_empty() {
            return None;
        }
        let outer = &s[all.start..group.header.start];
        let prefix = self
            .elements
            .iter()
            .find(|n| n.parent == Some(i))?
            .header
            .start;
        let inner = &s[s[..prefix].rfind('\n')? + 1..prefix];
        let mut replacement = String::new();
        for line in text.split_inclusive('\n').skip(1) {
            if line.ends_with('\n') {
                if let Some(tail) = line.strip_prefix(inner) {
                    replacement.push_str(outer);
                    replacement.push_str(tail);
                } else {
                    replacement.push_str(line);
                }
            }
        }
        Some(replace(s, all, &replacement))
    }

    pub(super) fn redirect(&self, s: &str, link: usize, [from, to]: [usize; 2]) -> Option<String> {
        if from == to || !self.addressable(from) || !self.addressable(to) {
            return None;
        }
        if self
            .links
            .iter()
            .enumerate()
            .any(|(j, e)| j != link && (e.from, e.to) == (from, to))
        {
            return None;
        }
        let e = &self.links[link];
        let op = &s[e.operator.clone()];
        let authored = if op.starts_with('<') && !op.ends_with('>') {
            [to, from]
        } else {
            [from, to]
        };
        let [a, b] = authored.map(|i| self.elements[i].key());
        let [old_a, old_b] = e.ends.each_ref().map(|r| s[r.clone()].to_owned());
        let styles = self
            .native
            .as_ref()
            .and_then(|data| data.styles.get(&(old_a, old_b)));
        let mut edits = Vec::new();
        for [first, second] in std::iter::once(&e.ends).chain(styles.into_iter().flatten()) {
            edits.push((first.clone(), a.to_owned()));
            edits.push((second.clone(), b.to_owned()));
        }
        Some(patches(s, edits))
    }

    pub(super) fn step_lines(&self, s: &str, i: usize, j: usize) -> Option<[Span; 2]> {
        let output = &self.native.as_ref()?.output;
        let [a, b] = [&self.links.get(i)?.header, &self.links.get(j)?.header];
        if source::owner(&self.elements, a.start) != source::owner(&self.elements, b.start) {
            return None;
        }
        let crossed = a.start.min(b.start)..a.start.max(b.start);
        let block = |e: &Relation| {
            let key = Target::Link(self.elements[e.from].key(), self.elements[e.to].key());
            output.step(s, &key, &e.header, &crossed)
        };
        Some([block(&self.links[i])?, block(&self.links[j])?])
    }
}

impl Fields {
    pub(super) fn named_edits(&self, s: &str, draft: &Draft, edits: &mut Vec<(Span, String)>) {
        let key = if self.type_field { "type" } else { "techn" };
        let mut extra = String::new();
        for (key, field, value) in [
            (key, self.technology, &draft.technology),
            ("descr", self.description, &draft.description),
        ] {
            let Some(index) = field else { continue };
            if self.read(s, field) == value {
                continue;
            }
            if let Some(r) = self.values.get(index) {
                edits.push((r.clone(), value.clone()));
            } else {
                extra.push_str(&format!(r#", ${key}="{value}""#));
            }
        }
        if !extra.is_empty() {
            edits.push((self.end..self.end, extra));
        }
    }
}
