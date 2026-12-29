//! Relationship markers and small, named palettes. The operator token stays
//! separate from captions, cardinality modifiers and source-level annotations.
use super::*;
const ERD: &[(&str, &str)] = &[
    ("Many to one", "*--1"),
    ("One to many", "1--*"),
    ("One to one", "1--1"),
    ("Many to many", "*--*"),
    ("Optional to one", "?--1"),
    ("One to optional", "1--?"),
    ("Required many", "+--1"),
];
const ER: &[(&str, &str)] = &[
    ("One to many", "||--o{"),
    ("Many to one", "}o--||"),
    ("One to one", "||--||"),
    ("Many to many", "}o--o{"),
    ("One to optional", "||--o|"),
    ("Required many", "||--|{"),
    ("Non-identifying", "||..o{"),
];
const DB: &[(&str, &str)] = &[
    ("Many to one", ">"),
    ("One to many", "<"),
    ("One to one", "-"),
    ("Many to many", "<>"),
    ("Optional target", ">?"),
    ("Optional source", "?<"),
];
const UML: &[(&str, &str)] = &[
    ("Association", "-->"),
    ("Generalization", "--|>"),
    ("Composition", "*--"),
    ("Aggregation", "o--"),
    ("Dependency", "..>"),
    ("Realization", "..|>"),
    ("Is parent of", "<|--"),
    ("Is part of", "--*"),
    ("Is grouped in", "--o"),
    ("Undirected", "--"),
];
const NOM: &[(&str, &str)] = &[
    ("Association", "->"),
    ("Generalization", "-:>"),
    ("Composition", "+-"),
    ("Aggregation", "o-"),
    ("Dependency", "-->"),
    ("Undirected", "-"),
];

impl Language {
    pub(super) fn relations(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Db => DB,
            Entities => ERD,
            Er => ER,
            Network => &[("Shared host", "host")],
            Nomnoml => NOM,
            Classes | Plant => UML,
        }
    }
    pub(super) fn relation_name(self, style: &str) -> &str {
        self.relations()
            .iter()
            .find(|p| p.1 == style)
            .map_or("Custom", |p| p.0)
    }
    pub(super) fn style_menu(self, ui: &mut Ui, id: &str, current: &str) -> Option<&'static str> {
        let mut choice = None;
        egui::ComboBox::from_id_salt(id)
            .width(160.)
            .selected_text(format!("{}   {}", self.relation_name(current), current))
            .show_ui(ui, |ui| {
                for &(name, token) in self.relations() {
                    if ui
                        .selectable_label(token == current, format!("{name}   {token}"))
                        .clicked()
                    {
                        choice = Some(token);
                    }
                }
            });
        choice
    }
}

impl Link {
    pub(super) fn other(&self, p: Port) -> Option<Port> {
        if self.from == p {
            Some(self.to)
        } else if self.to == p {
            Some(self.from)
        } else {
            None
        }
    }

    fn display_label(&self) -> String {
        let [left, right] = &self.values;
        if left.is_empty() && right.is_empty() {
            return self.label.clone();
        }
        let word = if self.label.is_empty() {
            "→"
        } else {
            &self.label
        };
        let left = short(left, 5);
        let right = short(right, 5);
        let limit = 18 - left.chars().count() - right.chars().count();
        [left, short(word, limit), right]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
    pub(super) fn wire(&self, l: Language) -> Wire {
        let token = self.style.as_str();
        let tips = match l {
            Db => db_tips(token),
            Entities | Er => er_tips(token),
            Network => [Tip::Line; 2],
            _ => [
                uml_tip(token),
                uml_tip(&token.chars().rev().collect::<String>()),
            ],
        };
        Wire {
            from: self.from,
            to: self.to,
            label: self.display_label(),
            dashed: token.contains("..") || (l == Nomnoml && token.contains("--")),
            tips,
            stroke: None,
        }
    }
}

fn uml_tip(end: &str) -> Tip {
    if end.starts_with("<|")
        || end.starts_with(">|")
        || end.starts_with("<:")
        || end.starts_with(">:")
    {
        return Tip::Inheritance;
    }
    match end.chars().next() {
        Some('<' | '>') => Tip::Arrow,
        Some('*' | '+') => Tip::Diamond(true),
        Some('o') => Tip::Diamond(false),
        _ => Tip::Line,
    }
}
fn er_tips(token: &str) -> [Tip; 2] {
    let Some((a, b)) = token.split_once("--").or_else(|| token.split_once("..")) else {
        return [Tip::Line; 2];
    };
    [a, b].map(|v| Tip::Cardinality {
        many: v.contains(['{', '}', '*', '+']),
        optional: v.contains(['?', 'o', '*']),
    })
}
fn db_tips(token: &str) -> [Tip; 2] {
    let rel = token.trim_matches('?');
    [
        Tip::Cardinality {
            many: matches!(rel, ">" | "<>"),
            optional: token.starts_with('?'),
        },
        Tip::Cardinality {
            many: matches!(rel, "<" | "<>"),
            optional: token.ends_with('?'),
        },
    ]
}
