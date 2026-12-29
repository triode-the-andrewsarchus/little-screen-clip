use super::*;
mod fields;

// Called during UI dispatch. A message mentioning "start", an actor written
// as :name: and an "else" in a sequence are not activity declarations.
pub(in super::super) fn matches(s: &str) -> bool {
    let prefix = &s[..s.floor_char_boundary(24 * 1024)];
    let mut lines = prefix.lines().take(160).map(str::trim);
    while let Some(t) = lines.next() {
        if let Some(end) = block_end(t) {
            if !t.ends_with(end) {
                lines.by_ref().take_while(|&l| !l.ends_with(end)).count();
            }
            continue;
        }
        let word = first(t);
        if matches!(
            word,
            "class" | "participant" | "actor" | "state" | "component" | "usecase"
        ) {
            return false;
        }
        if action_start(t) && t.contains(';') || t.starts_with("(*)") {
            return true;
        }
        if matches!(
            t.trim_end_matches(';'),
            "start" | "fork" | "repeat" | "split"
        ) || matches!(word, "if" | "while" | "switch") && t.contains('(')
        {
            return true;
        }
    }
    false
}

fn action_start(t: &str) -> bool {
    t.starts_with(':') || t.starts_with('#') && t.contains(':')
}

fn first(t: &str) -> &str {
    t.split([' ', '\t', '(', ';']).next().unwrap_or("")
}

fn block_end(t: &str) -> Option<&'static str> {
    if t.starts_with("/'") {
        return Some("'/");
    }
    match first(t) {
        "note" | "floating" if !t.contains(':') => Some("end note"),
        "skinparam" if t.ends_with('{') => Some("}"),
        "<style>" => Some("</style>"),
        "title" if t == "title" => Some("end title"),
        "legend" => Some("endlegend"),
        _ => None,
    }
}

struct Line<'a> {
    text: &'a str,
    start: usize,
    span: Range<usize>,
}

#[derive(Default)]
struct Reader {
    flow: Flow,
    path: usize,
    depth: usize,
    arrow: Option<(Range<usize>, Option<Field>)>,
    ended: bool,
}

impl Flow {
    pub(super) fn read(s: &str) -> Result<Self, String> {
        let mut reader = Reader::default();
        reader.flow.paths.push(Path {
            end: s.len(),
            ..Default::default()
        });
        let mut lines = statements(s).enumerate();
        while let Some((number, (t, start, span))) = lines.next() {
            let mut line = Line {
                text: t,
                start,
                span,
            };
            let result = line
                .complete(s, &mut lines)
                .and_then(|()| reader.consume(line));
            if let Err(error) = result {
                return Err(format!("{error} on line {}.", number + 1));
            }
        }
        if reader.path != 0 {
            return Err("Close the unfinished activity block in Source.".into());
        }
        if reader.flow.steps.is_empty() {
            return Err(
                "No editable activities. Start with an action such as :Open request;".into(),
            );
        }
        Ok(reader.flow)
    }
}

impl<'a> Line<'a> {
    fn trailing(&self, raw: &str) -> Range<usize> {
        let end = self.start + self.text.len();
        end - raw.len()..end
    }

    fn embedded(&self, name: &'static str) -> Result<Field, &'static str> {
        let (_, label) = self
            .text
            .split_once(':')
            .ok_or("Expected an activity after the loop keyword")?;
        Ok(Field::new(name, self.trailing(label.trim_start())))
    }

    fn complete(
        &mut self,
        s: &'a str,
        lines: &mut impl Iterator<Item = (usize, (&'a str, usize, Range<usize>))>,
    ) -> Result<(), &'static str> {
        if let Some(end) = block_end(self.text) {
            if !self.text.ends_with(end) {
                let (_, (_, _, last)) = lines
                    .find(|(_, (line, _, _))| line.ends_with(end))
                    .ok_or("Unfinished metadata block")?;
                self.span.end = last.end;
            }
        } else if action_start(self.text) {
            if !self.text.contains(';') {
                let (_, (_, _, last)) = lines
                    .find(|(_, (line, _, _))| line.contains(';'))
                    .ok_or("Unfinished action")?;
                self.span.end = last.end;
                self.text = s[self.start..last.end].trim_end();
            }
        } else {
            self.text = self.text.strip_suffix(';').unwrap_or(self.text).trim_end();
        }
        Ok(())
    }
}

impl Reader {
    fn consume(&mut self, line: Line<'_>) -> Result<(), &'static str> {
        let t = line.text;
        if t.is_empty() || t.starts_with('\'') {
            return Ok(());
        }
        if self.ended {
            return Err("Only one activity diagram can be edited");
        }
        match first(t) {
            "@startuml" if self.flow.steps.is_empty() => Ok(()),
            "@enduml" => {
                self.flow.paths[0].end = line.span.start;
                self.ended = true;
                Ok(())
            }
            "title" if t != "title" => {
                self.flow.title = Some(line.trailing(t[5..].trim_start()));
                Ok(())
            }
            "caption" | "header" | "footer" | "skinparam" | "scale" => Ok(()),
            "note" | "floating" => {
                if let Some(&i) = self.flow.paths[self.path].items.last() {
                    let span = &mut self.flow.steps[i].span;
                    if span.end == line.span.start {
                        span.end = line.span.end;
                    }
                }
                Ok(())
            }
            _ if block_end(t).is_some() => Ok(()),
            _ if t.starts_with('|') => self.lane(line),
            _ if t.starts_with("->") || t.starts_with("-[") => {
                let caption = t
                    .split_once("->")
                    .map(|(_, v)| v.trim())
                    .filter(|v| !v.is_empty());
                let field = caption.map(|v| Field::new("Arrow", line.trailing(v)));
                self.arrow = Some((line.span, field));
                Ok(())
            }
            "backward" => self.backward(line),
            "repeat" if t.starts_with("repeat :") => {
                let entry = line.embedded("Entry")?;
                self.add(line, Repeat, vec![entry], vec![])
            }
            _ => self.statement(line),
        }
    }

    fn backward(&mut self, line: Line<'_>) -> Result<(), &'static str> {
        let owner = self.owner(While).or_else(|_| self.owner(Repeat))?;
        let path = &mut self.flow.paths[self.path];
        if path.end != 0 || !line.text.starts_with("backward :") {
            return Err("Use Source for extended backward actions");
        }
        path.end = line.span.start;
        self.flow.steps[owner]
            .fields
            .push(line.embedded("Backward")?);
        Ok(())
    }

    fn lane(&mut self, line: Line<'_>) -> Result<(), &'static str> {
        if self.flow.lanes.is_empty() && !self.flow.steps.is_empty() {
            return Err("Start the first lane before the first activity");
        }
        let name = line.text[1..].split('|').next().unwrap_or("");
        if name.is_empty()
            || name.starts_with('#')
            || !line.text.ends_with('|')
            || line.text.len() != name.len() + 2
        {
            return Err("Use Source for a swimlane alias or color");
        }
        let at = line.start + 1;
        self.flow.lanes.push(at..at + name.len());
        Ok(())
    }

    fn statement(&mut self, line: Line<'_>) -> Result<(), &'static str> {
        let t = line.text;
        match t {
            "endif" | "end if" => self.close(Decision, line),
            "endswitch" => self.close(Switch, line),
            "end fork" | "fork end" | "end merge" => self.close(Fork, line),
            "end split" | "split end" => self.close(Split, line),
            "}" | "end group" | "end partition" => self.close(Group, line),
            "fork again" | "split again" => self.advance(line),
            _ if matches!(first(t), "elseif" | "else" | "case") => self.advance(line),
            _ if t.starts_with("repeat while") => self.close(Repeat, line),
            _ if matches!(first(t), "endwhile")
                || t.starts_with("end while")
                || t.starts_with("while end") =>
            {
                self.close(While, line)
            }
            _ => self.header(line),
        }
    }

    fn header(&mut self, line: Line<'_>) -> Result<(), &'static str> {
        if action_start(line.text) {
            let (field, style) = line.activity()?;
            self.add(line, Action, vec![field], vec![])?;
            self.flow.steps.last_mut().unwrap().style = Some(style);
            return Ok(());
        }
        let (kind, mut fields) = match first(line.text) {
            "if" => (Decision, line.decision()?),
            "switch" => (Switch, vec![line.named("Switch")?]),
            "while" => (While, line.cycle(false)?),
            "partition" | "group" => (Group, vec![line.group()?]),
            _ => return self.simple(line),
        };
        let arm = if kind == Decision {
            fields.split_off(1)
        } else {
            vec![]
        };
        self.add(line, kind, fields, arm)
    }

    fn simple(&mut self, line: Line<'_>) -> Result<(), &'static str> {
        let kind = match line.text {
            "start" => Start,
            "stop" => Stop,
            "end" => End,
            "kill" => Kill,
            "detach" => Detach,
            "break" => Break,
            "fork" => Fork,
            "split" => Split,
            "repeat" => Repeat,
            _ if line.text.starts_with("(*)") => {
                return Err("Use Source for legacy (*) transitions");
            }
            _ => return Err("Unrecognized activity statement"),
        };
        self.add(line, kind, vec![], vec![])
    }

    fn add(
        &mut self,
        line: Line<'_>,
        kind: Kind,
        mut fields: Vec<Field>,
        arm: Vec<Field>,
    ) -> Result<(), &'static str> {
        let id = self.flow.steps.len();
        if id >= 320 || self.depth >= 16 {
            return Err("Activity exceeds 320 steps or 16 levels");
        }
        if self.waiting_for_case() {
            return Err("Expected a case before this step");
        }
        let mut span = line.span.clone();
        if self.path != 0 && self.flow.paths[self.path].end != 0 {
            return Err("Put backward at the end of the loop body");
        }
        if let Some((arrow, label)) = self.arrow.take()
            && arrow.end == span.start
        {
            span.start = arrow.start;
            if kind == Action {
                fields.extend(label);
            }
        }
        self.flow.steps.push(Step {
            kind,
            span,
            head: line.span.clone(),
            fields,
            path: self.path,
            style: None,
            lane: self.flow.lanes.len().checked_sub(1),
            arms: vec![],
        });
        self.flow.paths[self.path].items.push(id);
        if kind.composite() {
            self.depth += 1;
            self.begin(id, line.span, arm);
        }
        Ok(())
    }

    fn waiting_for_case(&self) -> bool {
        let path = &self.flow.paths[self.path];
        path.fields.is_empty()
            && path
                .owner
                .is_some_and(|i| self.flow.steps[i].kind == Switch)
    }

    fn begin(&mut self, owner: usize, head: Range<usize>, fields: Vec<Field>) {
        self.path = self.flow.paths.len();
        self.flow.steps[owner].arms.push(self.path);
        self.flow.paths.push(Path {
            owner: Some(owner),
            head,
            fields,
            ..Default::default()
        });
    }

    fn owner(&self, kind: Kind) -> Result<usize, &'static str> {
        self.flow.paths[self.path]
            .owner
            .filter(|&id| self.flow.steps[id].kind == kind)
            .ok_or("No matching activity block")
    }

    fn advance(&mut self, line: Line<'_>) -> Result<(), &'static str> {
        let (kind, fields) = match first(line.text) {
            "elseif" => (Decision, line.decision()?),
            "else" => (Decision, vec![line.optional("Label")?]),
            "case" => (Switch, vec![line.named("Case")?]),
            "fork" => (Fork, vec![]),
            "split" => (Split, vec![]),
            _ => return Err("Unrecognized branch separator"),
        };
        let id = self.owner(kind)?;
        if self.flow.otherwise(self.path) {
            return Err("A decision can have only one final else");
        }
        if self.flow.paths.len() >= 320 {
            return Err("Too many activity branches");
        }
        if self.waiting_for_case() {
            self.flow.paths[self.path].fields = fields;
            self.flow.paths[self.path].head = line.span;
        } else {
            self.flow.paths[self.path].end = line.span.start;
            self.begin(id, line.span, fields);
        }
        Ok(())
    }

    fn close(&mut self, kind: Kind, line: Line<'_>) -> Result<(), &'static str> {
        let id = self.owner(kind)?;
        if self.waiting_for_case() {
            return Err("Switch requires a case");
        }
        let step = &mut self.flow.steps[id];
        match kind {
            Repeat => {
                let mut fields = line.cycle(true)?;
                fields.append(&mut step.fields);
                step.fields = fields;
            }
            While => step.fields.insert(2, line.optional("Exit")?),
            _ => {}
        }
        step.span.end = line.span.end;
        let path = &mut self.flow.paths[self.path];
        if path.end == 0 {
            path.end = line.span.start;
        }
        self.path = step.path;
        self.depth -= 1;
        Ok(())
    }
}
