//! Edits are patches against one revision. A command and its checkout,
//! references or assigned IDs are always submitted as a single proposal.
use super::*;

type Changes = Vec<(Range<usize>, String)>;

fn quoted(text: &str) -> String {
    if text.contains('"') {
        format!("'{text}'")
    } else {
        format!("\"{text}\"")
    }
}

fn branch_token(name: &str) -> String {
    if simple_identifier(name)
        && !matches!(name, "commit" | "branch" | "merge" | "checkout" | "switch")
    {
        name.to_owned()
    } else {
        quoted(name)
    }
}

fn checked(value: &str) -> Result<&str, &'static str> {
    if value.contains(['"', '\\', '<', '>'])
        || value.contains("%%")
        || value.contains(char::is_control)
    {
        return Err("Use Source for double quotes or escaped text.");
    }
    Ok(value)
}

// A name like Alice's patch is ordinary text. Swap delimiters only when an
// apostrophe would close an existing single-quoted token.
fn value_patch(s: &str, span: Range<usize>, value: &str) -> (Range<usize>, String) {
    if value.contains('\'') && s[..span.start].ends_with('\'') && s[span.end..].starts_with('\'') {
        (span.start - 1..span.end + 1, quoted(value))
    } else {
        (span, value.into())
    }
}

impl Command {
    pub(super) fn deletion(&self, s: &str) -> Range<usize> {
        let tail = s[self.append..self.line.end].trim_start();
        if tail.starts_with("%%") {
            let line = &s[self.line.clone()];
            self.line.end - line.trim_start().len()..self.line.end - tail.len()
        } else {
            self.line.clone()
        }
    }

    fn change(&self, s: &str, key: &str, text: &str, changes: &mut Changes, suffix: &mut String) {
        let current = self.fields.iter().find(|f| f.key == key);
        if let Some(field) = current {
            if text.is_empty() {
                changes.push((field.argument.clone(), String::new()));
            } else {
                changes.push(value_patch(s, field.value.clone(), text));
            }
        } else {
            let name = if key == "message" { "msg" } else { key };
            let value = if key == "type" {
                text.into()
            } else {
                quoted(text)
            };
            suffix.push_str(&format!(" {name}: {value}"));
        }
    }
}

impl History {
    pub(super) fn step(&self, s: &str, lane: usize, action: &str) -> String {
        let mut statement = String::new();
        if lane != self.active {
            let name = branch_token(&self.lanes[lane].name);
            statement = format!("{}checkout {name}", self.indent);
            if !action.is_empty() {
                statement.push_str(newline(s));
            }
        }
        if !action.is_empty() {
            statement.push_str(&self.indent);
            statement.push_str(action);
        }
        insert(s, s.len(), &statement)
    }

    pub(super) fn fork(&self, s: &str, name: &str) -> String {
        let lane = self.lane(self.selected);
        let name = branch_token(name);
        let command = format!("branch {name}");
        if let Pick::Port(p) = self.selected
            && self.lanes[lane].head != Some(p.node)
        {
            // A branch command implicitly checks out the new name. Restore
            // the original context before replaying any intervening lines.
            let end = self.commits[p.node].cmd.line.end;
            let old = branch_token(&self.lanes[lane].name);
            let indent = &self.indent;
            let block = format!("{indent}{command}{}{indent}checkout {old}", newline(s));
            let forked = insert(s, end, &block);
            return insert(&forked, forked.len(), &format!("{indent}checkout {name}"));
        }
        self.step(s, lane, &command)
    }

    pub(super) fn rename(&self, s: &str, lane: usize, name: &str) -> String {
        let edits = self.lanes[lane]
            .names
            .iter()
            .map(|r| {
                let quoted = s[..r.start].ends_with(['\'', '"']);
                (
                    r.clone(),
                    if quoted {
                        name.into()
                    } else {
                        branch_token(name)
                    },
                )
            })
            .collect();
        patches(s, edits)
    }

    pub(super) fn branch_problem(&self, name: &str) -> Option<&'static str> {
        if name.is_empty() {
            Some("Enter a branch name.")
        } else if !plain(name) {
            Some("Use Source for special characters.")
        } else if self.lanes.iter().any(|lane| lane.name == name) {
            Some("That branch already exists.")
        } else {
            None
        }
    }

    fn unique_id(&self, mut n: usize, reserved: &str) -> String {
        loop {
            let id = format!("C{n}");
            if id != reserved && self.commits.iter().all(|c| c.data.id != id) {
                return id;
            }
            n += 1;
        }
    }

    pub(super) fn commit(&self, s: &str, lane: usize) -> String {
        let id = self.unique_id(self.commits.len() + 1, "");
        self.step(s, lane, &format!("commit id: \"{id}\""))
    }

    pub(super) fn remove_lane(&self, s: &str, i: usize) -> Option<Changes> {
        let lane = &self.lanes[i];
        // A checkout of an otherwise empty branch may still supply the base
        // of another branch, or a merge can use its inherited tip.
        if lane.head != lane.fork
            || lane.branches_from_here
            || lane.names.len() != lane.checkouts.len() + 1
        {
            return None;
        }
        let definition = lane.definition.as_ref()?;
        Some(
            std::iter::once(definition)
                .chain(&lane.checkouts)
                .map(|cmd| (cmd.deletion(s), String::new()))
                .collect(),
        )
    }

    pub(super) fn leaf(&self, i: usize) -> bool {
        !self.lanes.iter().any(|lane| lane.fork == Some(i))
            && !self.commits.iter().any(|c| c.parents.contains(&i))
    }

    pub(super) fn can_join(&self, from: Pick, target: usize) -> Result<(), &'static str> {
        if self.commits.len() >= MAX_COMMITS {
            return Err("The history is full.");
        }
        if self.lane(from) == target {
            return Err("Choose a different destination branch.");
        }
        let onto = self.lanes[target]
            .head
            .ok_or("Add a commit to the destination branch first.")?;
        match from {
            Pick::Link(lane) => {
                let source = self.lanes[lane]
                    .head
                    .ok_or("The source branch has no commits.")?;
                if source == onto {
                    return Err("Both branches already point to the same commit.");
                }
                if self.commits[onto].lane == lane {
                    return Err("Commit on the destination branch before merging its base.");
                }
            }
            Pick::Port(port) => {
                let c = &self.commits[port.node];
                if c.data.commit_type == PICK {
                    return Err("Pick the original commit. A cherry-pick has no stable ID.");
                }
                if c.data.commit_type == MERGE {
                    let i = c.parents[self.draft.parent];
                    if self.commits[i].data.commit_type == PICK {
                        return Err("Choose a merge parent with a stable ID.");
                    }
                }
            }
        }
        Ok(())
    }

    fn stable_id(&self, i: usize, changes: &mut Changes, reserved: &str) -> String {
        let c = &self.commits[i];
        if let Some(id) = c.id() {
            return id.to_owned();
        }
        let id = self.unique_id(i + 1, reserved);
        let at = c.cmd.append;
        changes.push((at..at, format!(" id: \"{id}\"")));
        id
    }

    pub(super) fn join(&self, s: &str, from: Pick, target: usize) -> Result<String, &'static str> {
        self.can_join(from, target)?;
        let mut changes = Vec::new();
        let action = match from {
            Pick::Link(i) => format!("merge {}", branch_token(&self.lanes[i].name)),
            Pick::Port(port) => {
                let commit = &self.commits[port.node];
                let id = self.stable_id(port.node, &mut changes, "");
                let mut action = format!("cherry-pick id: {}", quoted(&id));
                if commit.data.commit_type == MERGE {
                    let parent =
                        self.stable_id(commit.parents[self.draft.parent], &mut changes, &id);
                    action.push_str(&format!(" parent: {}", quoted(&parent)));
                }
                action
            }
        };
        Ok(self.step(&patches(s, changes), target, &action))
    }

    fn references(&self, s: &str, id: &str) -> Vec<Range<usize>> {
        self.commits
            .iter()
            .filter(|c| c.data.commit_type == PICK)
            .flat_map(|c| {
                ["id", "parent"]
                    .into_iter()
                    .filter_map(|key| c.cmd.value(key))
            })
            .filter(|r| s[r.clone()] == *id)
            .collect()
    }

    fn id_change(
        &self,
        s: &str,
        c: &Commit,
        changes: &mut Changes,
        suffix: &mut String,
    ) -> Result<(), &'static str> {
        let new = self.draft.name.trim();
        if new == c.id().unwrap_or_default() || self.draft.name == c.id().unwrap_or_default() {
            return Ok(());
        }
        checked(new)?;
        if self.commits.iter().any(|other| other.data.id == new) {
            return Err("That commit ID is already in use.");
        }
        if let Some(old) = c.id() {
            for r in self.references(s, old) {
                if new.is_empty() {
                    return Err("Cherry-picks need this ID. Rename it instead.");
                }
                changes.push(value_patch(s, r, new));
            }
        }
        c.cmd.change(s, "id", new, changes, suffix);
        Ok(())
    }

    pub(super) fn update(&self, s: &str, i: usize) -> Result<Option<Changes>, &'static str> {
        let c = &self.commits[i];
        let mut changes = Vec::new();
        let mut suffix = String::new();
        let draft = &self.draft;
        self.id_change(s, c, &mut changes, &mut suffix)?;
        if draft.style != c.style() {
            c.cmd
                .change(s, "type", STYLES[draft.style], &mut changes, &mut suffix);
        }
        if draft.message.trim() != c.data.message.trim() {
            c.cmd.change(
                s,
                "message",
                checked(draft.message.trim())?,
                &mut changes,
                &mut suffix,
            );
        }
        let mut input = draft.tags.iter().map(|t| t.trim());
        for (tag, old) in c.cmd.tags().zip(&c.data.tags) {
            let new = input.next().unwrap_or_default();
            if new != old.trim() {
                let span = if new.is_empty() {
                    &tag.argument
                } else {
                    &tag.value
                };
                changes.push(value_patch(s, span.clone(), checked(new)?));
            }
        }
        for new in input.filter(|tag| !tag.is_empty()) {
            suffix.push_str(&format!(" tag: {}", quoted(checked(new)?)));
        }
        if changes.is_empty() && suffix.is_empty() {
            return Ok(None);
        }
        if !suffix.is_empty() {
            changes.push((c.cmd.append..c.cmd.append, suffix));
        }
        Ok(Some(changes))
    }
}
impl History {
    pub(super) fn ranks(&self, s: &str) -> Option<Vec<u64>> {
        // Main's rank lives in configuration. Avoid rewriting other ranks
        // across a custom main order whose numeric value isn't in the model.
        if s[..self.orientation.start].contains("mainBranchOrder")
            || self.lanes[0].definition.is_some()
        {
            return None;
        }
        let mut ranks = vec![0];
        for lane in &self.lanes[1..] {
            let cmd = lane.definition.as_ref()?;
            let rank = match cmd.value("order") {
                Some(r) => s[r].parse::<u32>().ok()? as u64,
                None => 0,
            };
            ranks.push(rank);
        }
        Some(ranks)
    }

    pub(super) fn can_drop(&self, drag: Drag, onto: usize) -> Result<(), &'static str> {
        match drag {
            Drag::Join(from) => self.can_join(from, onto),
            Drag::Order(_) if self.ranks.is_none() => {
                Err("Use Source for custom main branch ordering.")
            }
            Drag::Order(i) if i == 0 || onto == 0 => Err("The main branch has a fixed position."),
            Drag::Order(i) if i == onto => Err("Choose another position."),
            Drag::Order(_) => Ok(()),
        }
    }

    pub(super) fn reorder(&self, s: &str, from: usize, onto: usize) -> Option<String> {
        self.can_drop(Drag::Order(from), onto).ok()?;
        let ranks = self.ranks.as_ref()?;
        let mut lanes: Vec<usize> = (0..self.lanes.len()).collect();
        lanes.remove(from);
        lanes.insert(onto, from);
        let (mut previous, mut rank) = (0, 0u64);
        let mut changes = Vec::new();
        // Reuse the old ranks in order, breaking ties only where source
        // declaration order would otherwise undo the requested move.
        for (&lane, &value) in lanes.iter().zip(ranks).skip(1) {
            let cmd = self.lanes[lane].definition.as_ref()?;
            rank = value.max(rank + u64::from(cmd.line.start < previous));
            previous = cmd.line.start;
            if rank != ranks[lane] {
                let patch = match cmd.value("order") {
                    Some(span) => (span, rank.to_string()),
                    None => (cmd.append..cmd.append, format!(" order: {rank}")),
                };
                changes.push(patch);
            }
        }
        Some(patches(s, changes))
    }
}
