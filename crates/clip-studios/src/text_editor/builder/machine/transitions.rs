//! Transition edits keep the event, arrow token and both states in the
//! current scope. Mermaid and PlantUML spell both pseudo-states as [*].
use super::*;

impl Scope {
    fn check_ends(&self, edge: &Transition, [from, to]: [usize; 2]) -> Result<(), String> {
        let (a, b) = (&self.states[from], &self.states[to]);
        if a.id == LAST || b.id == FIRST || (a.endpoint() && b.endpoint()) {
            return Err(
                "Start from a state or the initial dot. Finish at a state or the end ring.".into(),
            );
        }
        for other in &self.transitions {
            if other.line == edge.line || other.from != from {
                continue;
            }
            if a.id == FIRST && from != edge.from {
                return Err(
                    "This group already has an initial transition. Move its destination instead."
                        .into(),
                );
            }
            if other.to == to && other.event == edge.event {
                return Err(
                    "That transition already exists. Give it a different event first.".into(),
                );
            }
        }
        Ok(())
    }

    pub(super) fn redirect(
        &self,
        s: &str,
        edge: &Transition,
        ends: [usize; 2],
    ) -> Result<String, String> {
        let original = [edge.from, edge.to];
        if ends == original {
            return Ok(s.to_owned());
        }
        self.check_ends(edge, ends)?;
        let [from, to] = ends.map(|j| self.states[j].token().to_owned());
        let next = patches(s, vec![(edge.start.clone(), from), (edge.end.clone(), to)]);
        Ok(self.keep_states(edge, &ends, next))
    }

    // Keep implicit states alive when the edge was their only declaration.
    // PlantUML may also need an explicit marker after detaching the last [*].
    pub(super) fn keep_states(
        &self,
        edge: &Transition,
        retained: &[usize],
        mut next: String,
    ) -> String {
        let mut needs_marker = self.plant && self.parent.is_none() && !is_state(&next);
        let mut ids = vec![edge.from, edge.to];
        ids.dedup();
        let mut declarations = String::new();
        for i in ids {
            let state = &self.states[i];
            if state.endpoint() || state.declaration.is_some() {
                continue;
            }
            if needs_marker || !retained.contains(&i) && self.references(i).count() == 1 {
                let keyword = if self.plant { "state " } else { "" };
                declarations.push_str(&format!(
                    "{}{keyword}{}{}",
                    self.indent,
                    state.id,
                    newline(&next)
                ));
                needs_marker = false;
            }
        }
        next.insert_str(edge.line.start, &declarations);
        next
    }
}

impl Document {
    pub(super) fn reconnect(
        &mut self,
        s: &str,
        view: &mut View,
        i: usize,
        ends: [usize; 2],
    ) -> Option<String> {
        let scope = self.scope();
        let edge = &scope.transitions[i];
        match scope.redirect(s, edge, ends) {
            Ok(draft) if draft != s => {
                self.remember(view, &format!("#{i}"));
                Some(draft)
            }
            Err(msg) => {
                self.note = Some(msg);
                None
            }
            _ => None,
        }
    }
}

impl Document {
    /// Split a transition in place. Its arrow and event stay on the first
    /// half, and the optional new event belongs to the outgoing transition.
    pub(super) fn split_edge(
        &self,
        s: &str,
        view: &mut View,
        i: usize,
        choice: bool,
    ) -> Option<String> {
        let name = self.name.trim();
        if !choice && !plain(name) || !event_ok(&self.event) {
            return None;
        }
        let scope = self.scope();
        let edge = &scope.transitions[i];
        let id = self.unique_id(name, choice);
        let state = declaration(name, &id, choice);
        let indent = &s[edge.line.start..edge.start.start];
        let nl = newline(s);
        let after = edge.line.start + s[edge.line.clone()].trim_end_matches(['\r', '\n']).len();
        let second = transition(&id, scope.states[edge.to].token(), self.event.trim());
        let text = format!("{nl}{indent}{state}{nl}{indent}{second}");
        self.remember(view, &id);
        Some(patches(
            s,
            vec![(edge.end.clone(), id), (after..after, text)],
        ))
    }
}
