//! Source scopes of a state machine. Each composite owns distinct initial and
//! terminal vertices, even though their source spelling is always [*].
use super::*;
use canvas::{Board, Card, Gesture, Pick, Shape, View, Wire};
use clip_diagrams::diagram::mermaid_source::{self, Model};
use drawing::Surface;

mod index;
mod panel;
mod transitions;
mod walk;

const FIRST: &str = "•";
const LAST: &str = "◎";

pub(super) fn is_state(s: &str) -> bool {
    !s.contains("<C4/")
        && s.lines().take(120).map(str::trim).any(|t| {
            t.starts_with("state ")
                || (t.contains("[*]") && t.contains("->") && !t.starts_with('\''))
        })
}

pub(super) fn parse(f: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Document::read(f, s)?))
}

struct State {
    id: String,
    label: String,
    shape: Shape,
    declaration: Option<Range<usize>>,
    caption: Option<Range<usize>>,
    nested: Option<usize>,
}
impl State {
    fn endpoint(&self) -> bool {
        matches!(self.shape, Shape::Start | Shape::End)
    }
    fn token(&self) -> &str {
        if self.endpoint() { "[*]" } else { &self.id }
    }
    fn card(&self) -> Card {
        let detail = match self.shape {
            Shape::Diamond => "Choice",
            _ if self.nested.is_some() => "Composite  ›",
            _ if self.label != self.id => &self.id,
            _ => "",
        };
        Card {
            shape: self.shape,
            detail: detail.to_owned(),
            ..Card::new(&self.label)
        }
    }
}

struct Transition {
    from: usize,
    to: usize,
    event: String,
    line: Range<usize>,
    start: Range<usize>,
    end: Range<usize>,
    text: Range<usize>,
}
impl Transition {
    fn label(&self, s: &str, value: &str) -> String {
        if value.is_empty() {
            replace(s, self.end.end..self.text.end, "")
        } else if self.event.is_empty() {
            replace(s, self.end.end..self.text.end, &format!(" : {value}"))
        } else {
            replace(s, self.text.clone(), value)
        }
    }
}

#[derive(Default)]
struct Scope {
    name: String,
    plant: bool,
    parent: Option<usize>,
    states: Vec<State>,
    transitions: Vec<Transition>,
    indent: String,
    head: usize,
    tail: usize,
    horizontal: bool,
    direction: Option<Range<usize>>,
    board: Board,
    unreachable: Vec<usize>,
}

struct Document {
    plant: bool,
    scopes: Vec<Scope>,
    active: usize,
    name: String,
    event: String,
    rename: String,
    note: Option<String>,
    walk: Option<walk::Walk>,
}

impl Scope {
    fn arrange(&mut self) {
        let cards = self.states.iter().map(State::card).collect();
        let wires = self
            .transitions
            .iter()
            .map(|e| Wire::new(e.from, e.to, &e.event))
            .collect();
        self.board = Board::new(cards, wires, !self.horizontal);
        self.board.editable_ends = [true; 2];
        self.unreachable = self.unreachable_states();
    }
    fn selected(&self) -> Option<usize> {
        match self.board.selected {
            Some(Pick::Port(port)) => Some(port.node),
            _ => None,
        }
    }
    fn references(&self, node: usize) -> impl Iterator<Item = (usize, &Transition)> {
        self.transitions
            .iter()
            .enumerate()
            .filter(move |(_, e)| e.from == node || e.to == node)
    }
    fn append(&self, s: &str, statement: &str) -> String {
        insert(s, self.tail, &format!("{}{statement}", self.indent))
    }
    fn initial(&self, s: &str, target: usize) -> Result<String, String> {
        let token = self.states[target].token();
        let mut starts = self
            .transitions
            .iter()
            .filter(|e| self.states[e.from].id == FIRST);
        let Some(edge) = starts.next() else {
            return Ok(self.append(s, &format!("[*] --> {token}")));
        };
        if starts.next().is_some() {
            return Err("Multiple starts. Select the transition you want to change.".into());
        }
        self.redirect(s, edge, [edge.from, target])
    }
    fn join(&self, s: &str, from: usize, to: Option<usize>, event: &str) -> Result<String, String> {
        let a = &self.states[from];
        let b = to.map(|i| &self.states[i]);
        if a.id == LAST
            || b.is_some_and(|state| state.id == FIRST)
            || (a.endpoint() && b.is_none_or(State::endpoint))
        {
            return Err(
                "Start from a state or the initial dot. Finish at a state or the end ring.".into(),
            );
        }
        let target = b.map_or("[*]", State::token);
        if a.id == FIRST && self.transitions.iter().any(|e| e.from == from) {
            return self.initial(s, to.unwrap());
        }
        if self
            .transitions
            .iter()
            .any(|e| e.from == from && self.states[e.to].token() == target && e.event == event)
        {
            return Err("That transition exists. Give it a different event.".into());
        }
        Ok(self.append(s, &transition(a.token(), target, event)))
    }
    fn remove(&self, s: &str, i: usize) -> String {
        let edge = &self.transitions[i];
        self.keep_states(edge, &[], replace(s, edge.line.clone(), ""))
    }
}

fn declaration(name: &str, id: &str, choice: bool) -> String {
    if choice {
        format!("state {id} <<choice>>")
    } else {
        format!("state \"{name}\" as {id}")
    }
}

fn transition(from: &str, to: &str, event: &str) -> String {
    let mut line = format!("{from} --> {to}");
    if !event.is_empty() {
        line.push_str(" : ");
        line.push_str(event);
    }
    line
}
fn event_ok(text: &str) -> bool {
    !text.contains(['\n', '\r', ';', '\'', '"', '{', '}']) && !text.contains("%%")
}

impl Document {
    fn scope(&self) -> &Scope {
        &self.scopes[self.active]
    }
    fn enter(&mut self, i: usize, view: &mut View) {
        self.cancel();
        self.active = i;
        self.note = None;
        view.reset();
    }
    fn focus(&mut self, pick: Option<Pick>) {
        self.note = None;
        let scope = &mut self.scopes[self.active];
        scope.board.selected = pick;
        scope.board.cancel();
        self.rename = match pick {
            Some(Pick::Port(port)) => scope.states[port.node].label.clone(),
            Some(Pick::Link(i)) => scope.transitions[i].event.clone(),
            None => String::new(),
        };
    }
    fn remember(&self, view: &mut View, key: &str) {
        view.focus = Some(format!("{}:{key}", self.scope().name));
    }
    fn restore(&mut self, view: &mut View) {
        let Some(key) = view.focus.take() else { return };
        let Some((group, target)) = key.split_once(':') else {
            return;
        };
        let Some(i) = self.scopes.iter().position(|scope| scope.name == group) else {
            return;
        };
        self.active = i;
        let scope = self.scope();
        let pick = match target.strip_prefix('#') {
            Some(value) => value
                .parse::<usize>()
                .ok()
                .filter(|&k| k < scope.transitions.len())
                .map(Pick::Link),
            None => scope
                .states
                .iter()
                .position(|n| n.id == target)
                .map(|i| Pick::Port(i.into())),
        };
        self.focus(pick);
        self.scopes[i].board.reveal = view.manual && pick.is_some();
    }
    fn add(&self, s: &str, view: &mut View, after: Option<usize>, choice: bool) -> String {
        let scope = self.scope();
        let name = self.name.trim();
        let id = self.unique_id(name, choice);
        let mut text = declaration(name, &id, choice);
        if let Some(from) = after {
            text.push_str(newline(s));
            text.push_str(&scope.indent);
            text.push_str(&transition(
                scope.states[from].token(),
                &id,
                self.event.trim(),
            ));
        }
        self.remember(view, &id);
        scope.append(s, &text)
    }
    fn unique_id(&self, name: &str, choice: bool) -> String {
        let stem: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
        let base = if !simple_identifier(&stem)
            || ["state", "note", "end", "direction", "style", "class"].contains(&stem.as_str())
        {
            if choice { "Choice" } else { "State" }
        } else {
            &stem
        };
        let mut id = base.to_string();
        let mut index = 2;
        while self
            .scopes
            .iter()
            .flat_map(|scope| &scope.states)
            .any(|state| state.id == id)
        {
            id = format!("{base}{index}");
            index += 1;
        }
        id
    }
    fn relabel(&self, s: &str, n: &State) -> String {
        if let Some(r) = n.caption.clone() {
            return replace(s, r, self.rename.trim());
        }
        let scope = self.scope();
        let alias = format!("state \"{}\" as {}", self.rename.trim(), n.id);
        if let Some(line) = &n.declaration {
            let t = &s[line.clone()];
            let offset = line.end - t.trim_start().len();
            return replace(s, offset..offset + t.trim().len(), &alias);
        }
        insert(s, scope.head, &format!("{}{alias}", scope.indent))
    }
    fn flip(&self, s: &str) -> String {
        let scope = self.scope();
        let stmt = match (self.plant, scope.horizontal) {
            (true, true) => "top to bottom direction",
            (true, false) => "left to right direction",
            (false, true) => "direction TB",
            (false, false) => "direction LR",
        };
        if let Some(r) = &scope.direction {
            replace(s, r.clone(), stmt)
        } else {
            insert(s, scope.head, &format!("{}{stmt}", scope.indent))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::render;
    use super::*;
    use Format::{Mermaid, Plantuml};
    const RECORDER: &str = include_str!("../../../../../docs/examples/diagrams/recorder.mermaid");
    const PLANT: &str = include_str!("../../../../../docs/examples/diagrams/recorder.puml");
    fn check(f: Format, s: &str) -> Document {
        let machine = Document::read(f, s).unwrap_or_else(|e| panic!("{e}\n{s}"));
        render(f, s);
        machine
    }
    #[test]
    fn edits_are_accepted_by_both_native_state_renderers() {
        for (f, s) in [(Mermaid, RECORDER), (Plantuml, PLANT)] {
            let mut m = check(f, s);
            let mut view = View::default();
            let start = m.scope();
            assert_eq!(start.states.len(), 5);
            assert_eq!(start.transitions.len(), 6);
            let draft = start.join(s, 3, Some(1), "Cancel").unwrap();
            check(f, &draft);
            check(f, &start.join(s, 1, Some(1), "Retry").unwrap());
            check(f, &start.initial(s, 3).unwrap());
            let renamed = start.transitions[1].label(s, "Launch");
            assert_eq!(renamed, s.replace(" : Start", " : Launch"));
            check(f, &renamed);
            check(f, &m.flip(s));
            m.rename = "Capture now".into();
            let alias = m.relabel(s, &m.scope().states[2]);
            assert!(alias.contains("state \"Capture now\" as Recording"));
            assert!(alias.contains("Idle --> Recording"));
            check(f, &alias);
            m.name = "Review edits".into();
            let next = m.add(s, &mut view, Some(2), false);
            let mut loaded = check(f, &next);
            loaded.restore(&mut view);
            let n = loaded.scope().selected().unwrap();
            assert_eq!(loaded.scope().states[n].label, "Review edits");
            check(f, &m.add(s, &mut view, None, true));
        }
    }
    #[test]
    fn nested_endpoints_remain_local_and_offsets_preserve_unicode_and_crlf() {
        let s = "---\r\ntitle: Playback\r\n---\r\nstateDiagram-v2\r\n    [*] --> Player\r\n    state Player {\r\n        [*] --> Read\r\n        Read --> [*] : Arrêt\r\n    }\r\n    %% final\r\n";
        let mut m = check(Mermaid, s);
        m.active = 1;
        let scope = m.scope();
        assert!(scope.states[0].shape == Shape::Start);
        assert_eq!(scope.states[2].id, LAST);
        let edited = scope.transitions[1].label(s, "停");
        assert_eq!(edited, s.replace("Arrêt", "停"));
        check(Mermaid, &edited);
        let inserted = scope.join(s, 1, Some(1), "Continue").unwrap();
        assert_eq!(
            inserted,
            s.replace("    }\r\n", "        Read --> Read : Continue\r\n    }\r\n")
        );
        check(Mermaid, &inserted);
    }
    #[test]
    fn removing_an_edge_keeps_implicit_states() {
        for (f, s) in [
            (Mermaid, "stateDiagram-v2\n A --> B\n"),
            (Plantuml, "@startuml\n A --> B\n@enduml\n"),
        ] {
            let m = Document::read(f, s).unwrap();
            let removed = m.scope().remove(s, 0);
            assert_eq!(check(f, &removed).scope().states.len(), 2);
        }
    }
    #[test]
    fn unsuitable_edits_are_refused() {
        let m = Document::read(Mermaid, RECORDER).unwrap();
        assert!(m.scope().join(RECORDER, 4, Some(1), "").is_err());
        assert!(m.scope().join(RECORDER, 2, Some(0), "").is_err());
        assert!(m.scope().join(RECORDER, 2, Some(3), "Pause").is_err());
        assert!(Document::read(Mermaid, "stateDiagram-v2\n A --> B --> C").is_err());
        assert!(!is_state("@startuml\nAlice -> Bob : Hi\n@enduml"));
    }

    #[test]
    fn named_transition_retargeting_keeps_events_isolated_states_and_scope_markers() {
        for (f, s) in [
            (
                Mermaid,
                "stateDiagram-v2\r\n    A --> B : Arrêt\r\n    B --> C",
            ),
            (
                Plantuml,
                "@startuml\r\n    A --> B : Arrêt\r\n    B --> C\r\n@enduml",
            ),
        ] {
            let m = check(f, s);
            let scope = m.scope();
            let draft = scope.redirect(s, &scope.transitions[0], [2, 1]).unwrap();
            let decl = if f == Plantuml { "state A" } else { "A" };
            assert_eq!(
                draft,
                s.replace("A --> B", &format!("{decl}\r\n    C --> B"))
            );
            assert_eq!(check(f, &draft).scope().states.len(), 3);
        }
        for (f, s) in [(Mermaid, RECORDER), (Plantuml, PLANT)] {
            let m = check(f, s);
            let scope = m.scope();
            let save = &scope.transitions[4];
            let draft = scope.redirect(s, save, [2, 3]).unwrap();
            assert_eq!(draft, s.replace("Idle : Save", "Paused : Save"));
            assert!(scope.redirect(s, save, [0, 3]).is_err());
            assert!(scope.redirect(s, save, [4, 1]).is_err());
            assert!(scope.redirect(s, save, [1, 0]).is_err());
            check(f, &draft);
        }
    }

    #[test]
    fn insertion_splits_only_the_selected_arrow_with_no_trailing_newline_or_comment_changes() {
        for (f, s) in [
            (
                Mermaid,
                "stateDiagram-v2\r\n  %% step\r\n  A --> B : Départ",
            ),
            (Plantuml, "@startuml\r\n  A --> B : Départ\r\n@enduml"),
        ] {
            let mut doc = check(f, s);
            doc.name = "Check input".into();
            doc.event = "OK".into();
            let mut view = View::default();
            let draft = doc.split_edge(s, &mut view, 0, false).unwrap();
            assert_eq!(draft, s.replace("B : Départ", "Checkinput : Départ\r\n  state \"Check input\" as Checkinput\r\n  Checkinput --> B : OK"));
            let mut next = check(f, &draft);
            next.restore(&mut view);
            let i = next.scope().selected().unwrap();
            assert_eq!(next.scope().states[i].label, "Check input");
            let draft = doc.split_edge(s, &mut view, 0, true).unwrap();
            assert!(draft.contains("Checkinput <<choice>>"));
            check(f, &draft);
        }
    }
}
