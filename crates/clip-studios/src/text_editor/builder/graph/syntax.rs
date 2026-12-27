//! Recognize complete, independent declarations only. All spans are byte
//! offsets into the captured source, including indentation and CRLF for removal.
use super::*;
use Format::*;
use regex::Regex;

pub(super) struct Syntax {
    pub nodes: Regex,
    pub link: Regex,
    pub sequence: bool,
    pub end: usize,
}

impl Syntax {
    pub fn new(f: Format, s: &str) -> Result<Self, String> {
        let sequence = sequence(f, s);
        let end = match f {
            Graphviz | Blockdiag | Seqdiag | Actdiag => s.rfind('}'),
            Plantuml => s.rfind("@enduml"),
            Tikz => s.rfind("\\end{tikzpicture}"),
            Structurizr => s
                .find("model {")
                .and_then(|i| properties::closing(s, i + 6)),
            _ => Some(s.len()),
        }
        .ok_or("Could not locate a single insertion point in this document.")?;
        Ok(Self {
            nodes: Regex::new(node_pattern(f, sequence)?).unwrap(),
            link: Regex::new(if sequence {
                message_pattern(f)
            } else {
                link_pattern(f)
            })
            .unwrap(),
            sequence,
            end,
        })
    }
}

fn node_pattern(f: Format, sequence: bool) -> Result<&'static str, String> {
    Ok(match f {
        Graphviz | Blockdiag | Actdiag | Seqdiag => {
            r#"^(\w+)\s*\[\s*label\s*=\s*"([^"]*)"[^\]]*\]\s*;?$"#
        }
        D2 => r#"^([\w-]+):\s*"?([^"{}]+?)"?\s*(?:\{.*\})?$"#,
        Lini => r#"^\|\w+#([\w-]+)\|\s*"([^"]*)""#,
        Nomnoml => r"\[([\w .-]+)(?:\|[^\]]*)?\]",
        Plantuml if !sequence => r#"^(?:Person|System|Container|Component)\(\s*(\w+),\s*"([^"]*)""#,
        Plantuml => r#"^(?:participant|actor)\s+"([^"]+)"\s+as\s+(\w+)$"#,
        Mermaid => r"^(?:participant|actor)\s+(\w+)\s+as\s+(.+)$",
        Tikz => r"^\\node(?:\[.*\])?\s*\(([\w-]+)\).*?\{([^{}]*)\};$",
        Structurizr => {
            r#"^(\w+)\s*=\s*(?:element|person|softwareSystem|container|component|infrastructureNode)\s+"([^"]*)""#
        }
        _ => return Err("Unsupported diagram".into()),
    })
}
fn message_pattern(f: Format) -> &'static str {
    match f {
        Mermaid => r"^([\w]+)\s*(--?>>?[+-]?)\s*([\w]+)\s*:\s*([^;]+)$",
        Plantuml => r"^(\w+)\s*(--?>>?|<<--?|<--?)\s*(\w+)\s*:\s*(.+)$",
        Seqdiag => r#"^(\w+)\s*(--?>|<--?)\s*(\w+)\s*\[label\s*=\s*"([^"]*)"\];$"#,
        _ => unreachable!(),
    }
}
fn link_pattern(f: Format) -> &'static str {
    match f {
        Plantuml => r#"^Rel\((\w+),\s*(\w+),\s*"([^"]*)"\)$"#,
        D2 => r#"^([\w-]+?)\s*->\s*([\w-]+)(?:\s*:\s*"?([^"{}]+?)"?)?$"#,
        Nomnoml => r"^\[([\w .-]+)\]\s*->\s*\[([\w .-]+)\]$",
        Tikz => r"^\\draw\[->[^\]]*\]\s*\(([\w-]+)\)\s*--\s*\(([\w-]+)\);$",
        Structurizr => r#"^(\w+)\s*->\s*(\w+)\s*"([^"]*)"(?:\s+"[^"]*")?$"#,
        _ => r"^([\w-]+?)\s*->\s*([\w-]+);?$",
    }
}

impl Graph {
    pub(super) fn statement(&self, source: &str) -> String {
        let name = self.name.trim();
        let id = self.next_id(source);
        self.declare(&id, name)
    }
    pub(super) fn next_id(&self, source: &str) -> String {
        (1..)
            .map(|n| format!("step{n}"))
            .find(|id| !source.contains(id))
            .unwrap()
    }
    pub(super) fn declare(&self, id: &str, name: &str) -> String {
        match self.format {
            Graphviz | Blockdiag | Actdiag => format!("  {id} [label=\"{name}\"];"),
            Lini => format!("|box#{id}| \"{name}\""),
            D2 => format!("{id}: \"{name}\""),
            Nomnoml => format!("[{name}]"),
            Structurizr => format!("        {id} = element \"{name}\" \"Stage\""),
            Tikz => format!(
                "  \\node[draw,rounded corners] ({id}) at ({},0) {{{name}}};",
                self.nodes.len() as f32 * 3.5
            ),
            Mermaid => format!("    participant {id} as {name}"),
            Plantuml if self.sequence => format!("participant \"{name}\" as {id}"),
            Plantuml => format!("{}({id}, \"{name}\", \"\")", self.kind),
            Seqdiag => format!("  {id} [label = \"{name}\"];"),
            _ => unreachable!(),
        }
    }

    pub(super) fn connect(&self, s: &str, i: usize, j: usize) -> String {
        let a = &self.nodes[i].id;
        let b = &self.nodes[j].id;
        let text = self.relation(a, b);
        insert(s, self.end, &text)
    }
    pub(super) fn relation(&self, a: &str, b: &str) -> String {
        let label = self.message.trim();
        let dash = if self.reply { "--" } else { "-" };
        match self.format {
            Graphviz if !self.directed => format!("  {a} -- {b};"),
            Graphviz | Blockdiag | Actdiag => format!("  {a} -> {b};"),
            Seqdiag => format!("  {a} {dash}> {b} [label = \"{label}\"];"),
            Mermaid => format!("    {a}{dash}>>{b}: {label}"),
            Plantuml if self.sequence => format!("{a} {dash}> {b}: {label}"),
            Plantuml => format!("Rel({a}, {b}, \"{label}\")"),
            Structurizr => format!("        {a} -> {b} \"{label}\""),
            Nomnoml => format!("[{a}] -> [{b}]"),
            Tikz => format!("  \\draw[->] ({a}) -- ({b});"),
            _ => format!("{a} -> {b}"),
        }
    }
}
