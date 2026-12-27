//! A move, a wrap, or a set of field changes is one source proposal.
//! Focus anchors are byte offsets in the proposed revision. Labels need
//! not be unique, and only a successful reindex consumes the anchor.
use super::*;

pub(super) type Edit = Result<(String, Option<Port>), &'static str>;

impl Kind {
    pub(super) fn prompt(self) -> &'static str {
        match self {
            Decision | While | Repeat => "Condition",
            Switch => "Expression",
            Group => "Group name",
            _ => "Action",
        }
    }

    pub(super) fn needs_label(self) -> bool {
        matches!(self, Action | Decision | Switch | While | Repeat | Group)
    }
}

#[derive(Default)]
pub(super) struct NewStep {
    pub label: String,
    pub primary: String,
    pub secondary: String,
}

impl NewStep {
    pub(super) fn valid(&self, kind: Kind) -> bool {
        let optional = |s: &str| s.trim().is_empty() || valid(s);
        (!kind.needs_label() || valid(&self.label))
            && (!kind.composite() || optional(&self.primary))
            && (!kind.branches() || optional(&self.secondary))
    }

    fn template(&self, kind: Kind, inside: Option<String>) -> Result<String, &'static str> {
        if !self.valid(kind) {
            return Err("Use one line per field with no semicolons.");
        }
        let action = |v: &str| {
            let text = v.trim();
            if text.is_empty() {
                String::new()
            } else {
                format!("  :{text};\n")
            }
        };
        let text = self.label.trim();
        let body = inside.unwrap_or_else(|| action(&self.primary));
        let other = action(&self.secondary);
        Ok(match kind {
            Action => format!(":{text};"),
            Decision => format!("if ({text}) then (yes)\n{body}else (no)\n{other}endif"),
            Switch => format!("switch ({text})\ncase (one)\n{body}case (two)\n{other}endswitch"),
            While => format!("while ({text}) is (yes)\n{body}endwhile (no)"),
            Repeat => format!("repeat\n{body}repeat while ({text}) is (yes) not (no)"),
            Group => format!("group {text} {{\n{body}}}"),
            Fork => format!("fork\n{body}fork again\n{other}end fork"),
            Split => format!("split\n{body}split again\n{other}end split"),
            _ => kind.name().to_ascii_lowercase(),
        })
    }
}

pub(super) fn valid(value: &str) -> bool {
    !value.trim().is_empty()
        && value.chars().count() <= 180
        && !value.contains(['\r', '\n', ';'])
        && value.chars().try_fold(0usize, |count, c| match c {
            '(' => Some(count + 1),
            ')' => count.checked_sub(1),
            _ => Some(count),
        }) == Some(0)
}

impl Flow {
    pub(super) fn anchor(&self, target: Target) -> Port {
        match target {
            Target::Step(i) => self.steps[i].span.start.into(),
            Target::Path(i) => {
                let owner = &self.steps[self.paths[i].owner.unwrap()];
                Port {
                    node: owner.span.start,
                    row: owner.arms.iter().position(|&j| i == j),
                }
            }
        }
    }

    pub(super) fn resolve(&self, anchor: Port) -> Option<Target> {
        let i = self
            .steps
            .iter()
            .rposition(|step| step.span.contains(&anchor.node))?;
        match anchor.row {
            None => Some(Target::Step(i)),
            Some(row) => self.steps[i].arms.get(row).copied().map(Target::Path),
        }
    }

    pub(super) fn change(&self, s: &str, target: Target, draft: &[String]) -> Edit {
        let mut edits = Vec::new();
        for (field, value) in self.fields(target).iter().zip(draft).rev() {
            if s[field.span.clone()] == *value {
                continue;
            }
            let value = value.trim();
            if !valid(value) {
                return Err("Use one line, balanced parentheses and no semicolons.");
            }
            let new = match field.prefix {
                Some(prefix) => format!("{prefix}{value})"),
                None => value.into(),
            };
            edits.push((field.span.clone(), new));
        }
        Ok((patches(s, edits), Some(self.anchor(target))))
    }

    pub(super) fn before(&self, id: usize) -> Gap {
        let path = self.steps[id].path;
        let index = self.paths[path]
            .items
            .iter()
            .position(|&i| i == id)
            .unwrap();
        Gap { path, index }
    }

    pub(super) fn adjacent(&self, i: usize, delta: isize) -> Option<Gap> {
        let mut gap = self.before(i);
        gap.index = gap
            .index
            .checked_add_signed(if delta > 0 { 2 } else { -1 })?;
        (gap.index <= self.paths[gap.path].items.len() && self.can_move(i, gap)).then_some(gap)
    }

    pub(super) fn at(&self, gap: Gap) -> usize {
        let path = &self.paths[gap.path];
        path.items
            .get(gap.index)
            .map_or(path.end, |&i| self.steps[i].span.start)
    }

    pub(super) fn available(&self, gap: Gap) -> bool {
        let items = &self.paths[gap.path].items;
        let first = items
            .get(gap.index)
            .is_some_and(|&i| self.steps[i].kind == Start);
        let stopped = gap.index > 0 && self.steps[items[gap.index - 1]].kind.terminal();
        !first && !stopped
    }

    fn indent(&self, s: &str, gap: Gap) -> String {
        let path = &self.paths[gap.path];
        let adjacent = path.items.get(gap.index).or(path.items.last());
        if let Some(&i) = adjacent {
            return indent(s, self.steps[i].head.clone()).to_string();
        }
        if path.owner.is_none() {
            return String::new();
        }
        format!("{}  ", indent(s, path.head.clone()))
    }

    pub(super) fn accepts(&self, gap: Gap, kind: Kind) -> bool {
        self.available(gap)
            && (!kind.terminal() || gap.index == self.paths[gap.path].items.len())
            && (kind != Start || gap == Gap { path: 0, index: 0 })
    }

    pub(super) fn insert(&self, s: &str, gap: Gap, kind: Kind, spec: &NewStep) -> Edit {
        if !self.accepts(gap, kind) {
            return Err("Choose a free slot in the flow.");
        }
        let at = self.at(gap);
        let pad = self.indent(s, gap);
        let nl = newline(s);
        let body = spec
            .template(kind, None)?
            .replace('\n', &format!("{nl}{pad}"));
        let focus = at + usize::from(at > 0 && !s[..at].ends_with('\n')) * nl.len();
        Ok((insert(s, at, &format!("{pad}{body}")), Some(focus.into())))
    }

    pub(super) fn wrap(&self, s: &str, i: usize, kind: Kind, spec: &NewStep) -> Edit {
        if self.steps[i].kind != Action || !kind.composite() {
            return Err("Select an action to wrap.");
        }
        let span = self.steps[i].span.clone();
        let pad = indent(s, span.clone());
        let nl = newline(s);
        let content = s[span.clone()].trim_end_matches(['\r', '\n']);
        let mut lines = Vec::new();
        for line in content.lines() {
            let text = line
                .strip_prefix(pad)
                .ok_or("Use Source for mixed indentation.")?;
            lines.push(format!("  {text}"));
        }
        let template = spec.template(kind, Some(format!("{}\n", lines.join("\n"))))?;
        let wrapped = format!("{pad}{}", template.replace('\n', &format!("{nl}{pad}")));
        let at = span.start;
        Ok((
            replace(s, at..at + content.len(), &wrapped),
            Some(at.into()),
        ))
    }

    pub(super) fn movable(&self, i: usize) -> bool {
        let step = &self.steps[i];
        step.kind != Start
            && !step.kind.terminal()
            && !self
                .lanes
                .iter()
                .any(|lane| step.span.contains(&lane.start))
            && !self
                .steps
                .iter()
                .any(|child| child.kind == Break && step.span.contains(&child.head.start))
    }

    pub(super) fn can_move(&self, i: usize, gap: Gap) -> bool {
        let span = &self.steps[i].span;
        self.available(gap) && !(span.start..=span.end).contains(&self.at(gap))
    }

    pub(super) fn relocate(&self, s: &str, i: usize, gap: Gap) -> Edit {
        if !self.movable(i) || !self.can_move(i, gap) {
            return Err("Choose a different slot outside this step.");
        }
        let span = self.steps[i].span.clone();
        let dest = self.at(gap);
        let from = indent(s, span.clone());
        let to = self.indent(s, gap);
        let at = if dest > span.end {
            dest - span.len()
        } else {
            dest
        };
        let moved = drawing::move_lines(s, span, dest, from, &to)?;
        let prefix = at > 0 && !moved[..at].ends_with('\n');
        Ok((
            moved,
            Some((at + usize::from(prefix) * newline(s).len()).into()),
        ))
    }

    pub(super) fn duplicate(&self, s: &str, i: usize) -> Edit {
        if !self.movable(i) {
            return Err("Only self-contained steps can be copied.");
        }
        let span = self.steps[i].span.clone();
        let body = s[span.clone()].trim_end_matches(['\r', '\n']);
        let at = span.end + usize::from(!s[..span.end].ends_with('\n')) * newline(s).len();
        Ok((insert(s, span.end, body), Some(at.into())))
    }

    pub(super) fn remove(&self, s: &str, i: usize) -> Edit {
        if self.steps.len() == 1 {
            return Err("Keep at least one step in the activity.");
        }
        let step = &self.steps[i];
        if self.lanes.iter().any(|l| step.span.contains(&l.start)) {
            return Err("Use Source to remove a block containing lane changes.");
        }
        let draft = replace(s, step.span.clone(), "");
        if !matches(&draft) {
            return Err("Keep a start, action or control block to identify the activity.");
        }
        Ok((draft, None))
    }

    pub(super) fn branch(&self, s: &str, i: usize, otherwise: bool, spec: &NewStep) -> Edit {
        let step = &self.steps[i];
        let last = *step.arms.last().ok_or("Select a branch point.")?;
        let before_else = self.otherwise(last);
        let arm = &self.paths[last];
        let name = spec.label.trim();
        let body = spec.primary.trim();
        if !body.is_empty() && !valid(body) {
            return Err("Enter a valid action.");
        }
        let header = match step.kind {
            Decision if otherwise && !before_else => "else (no)".into(),
            Decision if !otherwise && valid(name) => format!("elseif ({name}) then (yes)"),
            Switch if valid(name) => format!("case ({name})"),
            Fork => "fork again".into(),
            Split => "split again".into(),
            _ => return Err("Select a decision, switch or parallel block."),
        };
        let pad = indent(s, arm.head.clone());
        let at = if before_else { arm.head.start } else { arm.end };
        let row = step.arms.len() - usize::from(before_else);
        let next = Port {
            node: step.span.start,
            row: Some(row),
        };
        let mut branch = format!("{pad}{header}");
        if !body.is_empty() {
            branch.push_str(&format!("{}{pad}  :{body};", newline(s)));
        }
        Ok((insert(s, at, &branch), Some(next)))
    }

    fn path_body(&self, id: usize) -> Range<usize> {
        let path = &self.paths[id];
        path.head.end..path.end
    }

    pub(super) fn can_exchange(&self, a: usize, b: usize) -> bool {
        let path = &self.paths[a];
        let same = path.owner.is_some() && path.owner == self.paths[b].owner;
        let clear = |id| {
            let body = self.path_body(id);
            let n = self.lanes.partition_point(|lane| lane.start < body.start);
            self.lanes.get(n).is_none_or(|lane| lane.start >= body.end)
        };
        a != b && same && clear(a) && clear(b)
    }

    pub(super) fn exchange(&self, s: &str, a: usize, b: usize) -> Edit {
        if !self.can_exchange(a, b) {
            return Err("Choose a sibling path without lane switches.");
        }
        let left = self.path_body(a);
        let right = self.path_body(b);
        let first = s[left.clone()].to_owned();
        let second = s[right.clone()].to_owned();
        let draft = patches(s, vec![(left, second), (right, first)]);
        Ok((draft, Some(self.anchor(Target::Path(b)))))
    }

    pub(super) fn remove_path(&self, s: &str, j: usize) -> Edit {
        let arm = &self.paths[j];
        let owner = arm.owner.ok_or("Select a branch.")?;
        let step = &self.steps[owner];
        if !arm.items.is_empty() || step.arms[0] == j || !s[arm.head.end..arm.end].trim().is_empty()
        {
            return Err("Only an empty additional branch can be removed.");
        }
        Ok((
            replace(s, arm.head.clone(), ""),
            Some(step.span.start.into()),
        ))
    }
}

fn indent(s: &str, span: Range<usize>) -> &str {
    &s[span.start..trimmed(s, span).start]
}
