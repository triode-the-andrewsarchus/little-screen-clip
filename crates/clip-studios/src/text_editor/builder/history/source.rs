//! Attach the canonical commits to physical lines. Merman resolves syntax,
//! defaults, order, sanitization, parents and IDs. Its editor facts point
//! into the original bytes, even with CRLF or front matter.
use super::*;

const AMBIGUOUS: &str =
    "Keep one gitGraph command per line with one value per field. Tags can repeat.";
const MISMATCH: &str = "Cannot match these references to the parsed Git history. Use Source.";

struct Symbol {
    detail: String,
    span: Range<usize>,
    value: Range<usize>,
}

fn header(s: &str) -> Result<(Range<usize>, usize), String> {
    let (_, line) = mermaid_header(s).ok_or(AMBIGUOUS)?;
    let start = line.start + s[line.clone()].find("gitGraph").ok_or(AMBIGUOUS)? + "gitGraph".len();
    let tail = s[start..line.end]
        .split("%%")
        .next()
        .unwrap_or_default()
        .trim_end();
    let dir = tail.trim().trim_end_matches(':').trim_end();
    if !matches!(dir, "" | "LR" | "TB" | "BT") {
        return Err(AMBIGUOUS.into());
    }
    Ok((start..start + tail.len(), line.end))
}

impl Symbol {
    fn field(&self, s: &str, cursor: &mut usize) -> Result<Field, String> {
        let key = self.detail.split_whitespace().last().ok_or(AMBIGUOUS)?;
        let range = self.value.clone();
        let before = s.get(*cursor..range.start).ok_or(AMBIGUOUS)?;
        let (prefix, end) = match before.chars().last() {
            Some(quote @ ('"' | '\'')) if s[range.end..].starts_with(quote) => {
                (&before[..before.len() - 1], range.end + 1)
            }
            _ => (before, range.end),
        };
        let ok = match key {
            "branch" => prefix.trim().is_empty(),
            "message" => matches!(prefix.trim(), "" | "msg:"),
            _ => prefix.trim().strip_suffix(':') == Some(key),
        };
        if !ok || s[range.clone()].contains(['\r', '\n']) {
            return Err(AMBIGUOUS.into());
        }
        let argument = *cursor..end;
        *cursor = end;
        Ok(Field {
            key: key.into(),
            value: range,
            argument,
        })
    }
}

impl Command {
    fn read(
        s: &str,
        line: Range<usize>,
        facts: &[Symbol],
        mut append: usize,
    ) -> Result<Self, String> {
        let mut fields: Vec<Field> = Vec::new();
        for fact in facts {
            let field = fact.field(s, &mut append)?;
            if field.key != "tag" && fields.iter().any(|f| f.key == field.key) {
                return Err(AMBIGUOUS.into());
            }
            fields.push(field);
        }
        let tail = s.get(append..line.end).ok_or(AMBIGUOUS)?.trim();
        if !tail.is_empty() && !tail.starts_with("%%") {
            return Err(AMBIGUOUS.into());
        }
        Ok(Self {
            line,
            append,
            fields,
        })
    }
}

fn commands(
    s: &str,
    start: usize,
    mut symbols: Vec<Symbol>,
) -> Result<Vec<(&str, Command)>, String> {
    symbols.sort_by_key(|f| f.span.start);
    let mut records = Vec::new();
    let mut rest = symbols.as_slice();
    let mut resume = start;
    for (t, offset, line) in statements(s) {
        if line.start < resume || t.is_empty() || t.starts_with("%%") {
            continue;
        }
        rest = &rest[rest.partition_point(|f| f.span.start < line.start)..];
        let facts = &rest[..rest.partition_point(|f| f.span.start < line.end)];
        if let Some(first) = facts.first()
            && (first.detail == "gitGraph title"
                || first.detail.starts_with("gitGraph accessibility"))
        {
            resume = first.span.end;
            continue;
        }
        let op = t
            .split(['%', ' ', '\t', '"', '\''])
            .next()
            .ok_or(AMBIGUOUS)?;
        let append = offset + op.len();
        let cmd = Command::read(s, line, facts, append)?;
        records.push((op, cmd));
    }
    Ok(records)
}

impl History {
    pub(super) fn read(s: &str) -> Result<Self, String> {
        let (model, facts) = little_clip_core::diagram::mermaid::capture(s, "gitGraph")?;
        let Model::GitGraph(model) = model else {
            return Err(MISMATCH.into());
        };
        if !model.warning_facts.is_empty() {
            return Err("Give each commit a unique ID in Source before editing.".into());
        }
        if model.commits.len() > MAX_COMMITS
            || model.branches.len() > MAX_BRANCHES
            || facts.symbols.len() > 4096
        {
            return Err(
                "Use Source for histories with over 384 commits, 48 branches or 4096 fields."
                    .into(),
            );
        }
        let (orientation, start) = header(s)?;
        let mut symbols = Vec::new();
        for sym in facts.symbols {
            let value = sym.selection.start..sym.selection.end;
            if s.get(value.clone()).is_none() {
                return Err(AMBIGUOUS.into());
            }
            symbols.push(Symbol {
                detail: sym.detail.ok_or(AMBIGUOUS)?,
                span: sym.span.start..sym.span.end,
                value,
            });
        }
        let records = commands(s, start, symbols)?;
        let indent = records
            .first()
            .map_or("    ", |(_, cmd)| {
                let line = &s[cmd.line.clone()];
                &line[..line.len() - line.trim_start().len()]
            })
            .to_owned();
        let mut history = Self {
            title: drawing::Title::read(s, model.title.clone()),
            direction: model.direction.clone(),
            orientation,
            indent,
            lanes: model
                .branches
                .iter()
                .map(|b| Lane {
                    name: b.name.clone(),
                    ..Lane::default()
                })
                .collect(),
            commits: Vec::with_capacity(model.commits.len()),
            active: 0,
            selected: Pick::Link(0),
            draft: Draft::default(),
            drag: None,
            ranks: None,
            label_offset: 0.,
            reveal: false,
            note: None,
        };
        history.replay(s, model, records)?;
        history.ranks = history.ranks(s);
        history.select(Pick::Link(history.active));
        Ok(history)
    }

    fn branch(&self, s: &str, cmd: &Command) -> Result<usize, String> {
        let name = &s[cmd.value("branch").ok_or(MISMATCH)?];
        self.lanes
            .iter()
            .position(|l| l.name == name)
            .ok_or_else(|| MISMATCH.into())
    }

    // Discover the configured main branch by identity, never by sort order.
    // A new branch inherits its base even before its first commit is drawn.
    fn main_lane(&self, s: &str, records: &[(&str, Command)]) -> Result<usize, String> {
        let mut declared = vec![false; self.lanes.len()];
        for (op, cmd) in records {
            if *op == "branch" {
                declared[self.branch(s, cmd)?] = true;
            }
        }
        let index = declared.iter().position(|b| !b).ok_or(MISMATCH)?;
        let main = &self.lanes[index].name;
        if main.is_empty()
            || main.contains(char::is_control)
            || main.contains('\\')
            || main.contains('"') && main.contains('\'')
        {
            return Err("Use Source for escaped main branch names.".into());
        }
        Ok(index)
    }

    fn replay(
        &mut self,
        s: &str,
        model: GitGraphDiagramModel,
        records: Vec<(&str, Command)>,
    ) -> Result<(), String> {
        self.active = self.main_lane(s, &records)?;
        let mut commits = model.commits.into_iter();
        for (op, cmd) in records {
            let mut source = None;
            if let Some(span) = cmd.value("branch") {
                let lane = self.branch(s, &cmd)?;
                self.lanes[lane].names.push(span);
                if op != "merge" {
                    self.switch(op, lane, cmd)?;
                    continue;
                }
                source = Some(lane);
            }
            let data = commits.next().ok_or(MISMATCH)?;
            self.push(s, op, cmd, data, source)?;
        }
        if commits.next().is_some() || self.lanes[self.active].name != model.current_branch {
            return Err(MISMATCH.into());
        }
        Ok(())
    }

    fn switch(&mut self, op: &str, lane: usize, cmd: Command) -> Result<(), String> {
        match op {
            "branch" => {
                self.lanes[self.active].branches_from_here = true;
                let base = self.lanes[self.active].head;
                let target = &mut self.lanes[lane];
                target.definition = Some(cmd);
                target.head = base;
                target.fork = base;
            }
            "switch" | "checkout" => self.lanes[lane].checkouts.push(cmd),
            _ => return Err(AMBIGUOUS.into()),
        }
        self.active = lane;
        Ok(())
    }

    fn push(
        &mut self,
        s: &str,
        op: &str,
        cmd: Command,
        data: GitGraphCommit,
        merged_lane: Option<usize>,
    ) -> Result<(), String> {
        let index = self.commits.len();
        let lane = &self.lanes[self.active];
        if data.seq != index as i64 || data.branch != lane.name {
            return Err(MISMATCH.into());
        }
        let mut parents = Vec::new();
        for id in &data.parents {
            parents.push(
                self.commits
                    .iter()
                    .position(|c| c.data.id == *id)
                    .ok_or(MISMATCH)?,
            );
        }
        let mut source = merged_lane.and_then(|i| self.lanes[i].head);
        if data.commit_type == PICK {
            source = Some(self.reference(s, &cmd, "id")?);
            if cmd.value("parent").is_some() {
                self.reference(s, &cmd, "parent")?;
            }
        }
        if lane.head != parents.first().copied() || source != parents.get(1).copied() {
            return Err(MISMATCH.into());
        }
        let entry = Commit {
            data,
            cmd,
            parents,
            merged_lane,
            lane: self.active,
        };
        entry.check(s, op)?;
        self.commits.push(entry);
        self.lanes[self.active].head = Some(index);
        Ok(())
    }

    fn reference(&self, s: &str, cmd: &Command, key: &str) -> Result<usize, String> {
        let id = &s[cmd.value(key).ok_or(MISMATCH)?];
        // Bind references only to authored IDs. A generated ID can change
        // across renders and must never be silently rebound on a later edit.
        self.commits
            .iter()
            .position(|c| c.id() == Some(id))
            .ok_or_else(|| MISMATCH.into())
    }
}

impl Commit {
    fn check(&self, s: &str, op: &str) -> Result<(), String> {
        let expected = match self.data.commit_type {
            MERGE => "merge",
            PICK => "cherry-pick",
            _ => "commit",
        };
        if op != expected {
            return Err(MISMATCH.into());
        }
        if let Some(id) = self.id()
            && self.cmd.value("id").is_none_or(|r| s[r] != *id)
        {
            return Err(MISMATCH.into());
        }
        let count = self.cmd.tags().count();
        if count > MAX_TAGS {
            return Err("Use Source to edit a commit with more than 24 tags.".into());
        }
        if !(op == "cherry-pick" && count == 0) && self.data.tags.len() != count {
            return Err(MISMATCH.into());
        }
        Ok(())
    }
}
