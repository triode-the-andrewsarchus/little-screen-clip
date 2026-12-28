//! Source spelling for node and connection creation.
use super::*;
use Format::*;
impl Graph {
    pub(super) fn statement(&self, source: &str) -> String {
        let name = self.name.trim();
        let id = self.next_id(source);
        self.declare(&id, name)
    }
    pub(super) fn next_id(&self, source: &str) -> String {
        (1..)
            .map(|n| format!("step{n}"))
            .find(|id| {
                !source.contains(id) && !self.nodes.iter().any(|n| n.key.eq_ignore_ascii_case(id))
            })
            .unwrap()
    }
    pub(super) fn declare(&self, id: &str, name: &str) -> String {
        match self.format {
            Graphviz | Blockdiag | Actdiag => format!("  {id} [label=\"{name}\"];"),
            Lini => format!("|box#{id}| \"{name}\""),
            D2 => self.d2.declare(id, name),
            Tikz => format!(
                "  \\node[draw,rounded corners] ({id}) at ({},0) {{{name}}};",
                self.nodes.len() as f32 * 3.5
            ),
            Mermaid => format!("    participant {id} as {name}"),
            Plantuml => format!("participant \"{name}\" as {id}"),
            Seqdiag => format!("  {id} [label = \"{name}\"];"),
            _ => unreachable!(),
        }
    }

    pub(super) fn connect(&self, s: &str, i: impl Into<Port>, j: impl Into<Port>) -> String {
        let a = &self.endpoint(i.into()).id;
        let b = &self.endpoint(j.into()).id;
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
            Plantuml => format!("{a} {dash}> {b}: {label}"),
            Tikz => format!("  \\draw[->] ({a}) -- ({b});"),
            D2 => self.d2.relation(a, b, label),
            _ => format!("{a} -> {b}"),
        }
    }
}
