use super::*;
impl Graph {
    pub(super) fn reorder(&self, s: &str, from: usize, to: usize) -> Option<String> {
        let (first, last) = (from.min(to), from.max(to));
        let block = self.links.get(first..=last)?;
        for i in first..last {
            Self::adjacent(&self.links, i, 1)?;
        }
        let mut statements: Vec<_> = block
            .iter()
            .map(|e| s[e.range.clone()].trim_end_matches(['\r', '\n']))
            .collect();
        let moved = statements.remove(from - first);
        statements.insert(to - first, moved);
        let mut next = s.to_owned();
        for (e, line) in block.iter().zip(statements).rev() {
            let end = e.range.start + s[e.range.clone()].trim_end_matches(['\r', '\n']).len();
            next.replace_range(e.range.start..end, line);
        }
        Some(next)
    }
}

impl Graph {
    fn declarations(&self, s: &str) -> Option<(Range<usize>, Vec<String>)> {
        let at = self.before_messages(s);
        let mut first = at;
        let mut last = None;
        let mut names = Vec::new();
        for n in &self.nodes {
            if let Some(r) = &n.line {
                if r.end > at || s[r.clone()].trim().contains(['\r', '\n']) {
                    return None;
                }
                if let Some(prev) = last
                    && (prev > r.start || !s[prev..r.start].trim().is_empty())
                {
                    return None;
                }
                first = first.min(r.start);
                last = Some(r.end);
                names.push(s[r.clone()].trim().to_owned());
            } else {
                let id = &n.id;
                names.push(if self.format == Format::Seqdiag {
                    format!("{id};")
                } else {
                    format!("participant {id}")
                });
            }
        }
        Some((first..last.unwrap_or(first), names))
    }
    /// Insert implicit lifelines alongside existing declarations. Keep all
    /// later messages untouched and reject interleaved directives or groups.
    pub(super) fn order(&self, s: &str, from: usize, to: usize) -> Option<String> {
        if !self.lanes.teams.is_empty() || from == to || to >= self.nodes.len() {
            return None;
        }
        let (range, mut names) = self.declarations(s)?;
        let item = names.remove(from);
        names.insert(to, item);
        let nl = newline(s);
        let old = &s[range.clone()];
        let indent = if !old.is_empty() {
            &old[..old.len() - old.trim_start().len()]
        } else if self.format == Format::Seqdiag {
            "  "
        } else {
            ""
        };
        let body = names
            .iter()
            .map(|n| format!("{indent}{n}"))
            .collect::<Vec<_>>()
            .join(nl);
        if range.is_empty() {
            return Some(insert(s, range.start, &body));
        }
        let suffix = if old.ends_with('\n') { nl } else { "" };
        Some(replace(s, range, &format!("{body}{suffix}")))
    }

    pub(super) fn before_messages(&self, s: &str) -> usize {
        let first = self.links.first().map_or(self.end, |e| e.range.start);
        let at = self
            .lanes
            .bands
            .first()
            .map_or(first, |band| first.min(band.range.start));
        drawing::entry_line(s, at..at).map_or(at, |r| r.start)
    }

    pub(super) fn participant_name(&self, i: usize, s: &str) -> Option<String> {
        let n = &self.nodes[i];
        if let Some(r) = &n.span {
            return Some(replace(s, r.clone(), &self.rename));
        }
        if self.format == Format::Seqdiag {
            if n.props.append.is_some() {
                return n.props.set_label(s, &self.rename);
            }
        } else if let Some(line) = &n.line {
            let raw = s[line.clone()].trim();
            let key = raw.split_once(' ')?.0;
            let template = self.declare(&n.id, &self.rename);
            let text = template.trim().replacen("participant", key, 1);
            let start = line.start + s[line.clone()].find(raw)?;
            let rest = &raw[key.len()..];
            let end = start + key.len() + rest.find(&n.id)? + n.id.len();
            return Some(replace(s, start..end, &text));
        }
        let at = if self.format == Format::Seqdiag {
            self.end
        } else {
            self.before_messages(s)
        };
        Some(insert(s, at, &self.declare(&n.id, &self.rename)))
    }

    pub(super) fn participant_fill(&self, s: &str, i: usize, color: &str) -> String {
        let n = &self.nodes[i];
        let props = &n.props;
        if self.format == Format::Plantuml {
            if let Some(span) = &props.fill {
                return replace(s, span.clone(), color);
            }
            if let Some(line) = &n.line {
                let end = line.start + s[line.clone()].trim_end().len();
                return replace(s, end..end, &format!(" {color}"));
            }
            return insert(
                s,
                self.before_messages(s),
                &format!("participant {} {color}", n.id),
            );
        }
        if let Some(edit) = props.set(s, &props.fill, "color", color) {
            return edit;
        }
        // Declaring a previously implicit participant before its first
        // message changes the column order. Add its style at the end.
        insert(s, self.end, &format!("  {} [color=\"{color}\"];", n.id))
    }

    pub(super) fn message_at(
        &self,
        s: &str,
        from: usize,
        to: usize,
        at: usize,
        reply: bool,
    ) -> Option<String> {
        if !valid_text(&self.message) || self.links.len() >= 256 {
            return None;
        }
        let (a, b) = (&self.nodes[from].id, &self.nodes[to].id);
        let label = self.message.trim();
        let text = match self.format {
            Format::Seqdiag if self.lanes.paired && !reply => {
                format!("  {a} => {b} [label = \"{label}\", return = \"Result\"];")
            }
            Format::Seqdiag if reply => format!("  {b} <-- {a} [label = \"{label}\"];"),
            Format::Mermaid if reply => format!("    {a}-->>{b}: {label}"),
            Format::Plantuml if reply => format!("{a} --> {b}: {label}"),
            _ => self.relation(a, b),
        };
        Some(insert(s, at, &text))
    }
}

impl Graph {
    pub(super) fn label_message(&self, s: &str, i: usize, label: &str) -> Option<String> {
        let e = &self.links[i];
        if self.format == Format::Seqdiag {
            let key = if self.lanes.messages[i].kind == Delivery::Return {
                "return"
            } else {
                "label"
            };
            return e.props.set(s, &e.props.label, key, label);
        }
        if let Some(r) = &e.span {
            return Some(replace(s, r.clone(), label));
        }
        let r = trimmed(s, e.range.clone());
        Some(replace(s, r.end..r.end, &format!(": {label}")))
    }

    pub(super) fn redirect_message(
        &self,
        s: &str,
        i: usize,
        slot: usize,
        node: usize,
    ) -> Option<String> {
        let m = &self.lanes.messages[i];
        let ends = m.ends.as_ref()?;
        let e = &self.links[i];
        if m.kind != Delivery::Plain || e.activation.is_some() {
            return None;
        }
        Some(replace(s, ends[slot].clone(), &self.nodes[node].id))
    }

    pub(super) fn wrap_messages(
        &self,
        s: &str,
        kind: &str,
        first: usize,
        last: usize,
        text: &str,
    ) -> Option<String> {
        if !valid_text(text) || last < first {
            return None;
        }
        let start = self.links.get(first)?.line.as_ref()?.start;
        let end = self.links.get(last)?.line.as_ref()?.end;
        for i in first..last {
            Self::adjacent(&self.links, i, 1)?;
        }
        let raw = &s[start..end];
        let indent = &raw[..raw.len() - raw.trim_start().len()];
        let nl = newline(s);
        let (open, close) = if self.format == Format::Seqdiag {
            (format!("{kind} \"{text}\" {{"), "}")
        } else {
            (format!("{kind} {text}"), "end")
        };
        let nested = raw
            .lines()
            .map(|line| format!("  {line}{nl}"))
            .collect::<String>();
        let suffix = if raw.ends_with('\n') { nl } else { "" };
        let body = format!("{indent}{open}{nl}{nested}{indent}{close}{suffix}");
        Some(replace(s, start..end, &body))
    }
}

impl Link {
    pub(super) fn mode(
        &self,
        s: &str,
        format: Format,
        reply: bool,
        asynchronous: bool,
    ) -> Option<String> {
        let r = self.operator.clone()?;
        let token = &s[r.clone()];
        let backwards = token.starts_with('<');
        let stem = if reply { "--" } else { "-" };
        let head = match (format, asynchronous) {
            (Format::Mermaid, true) => ")",
            (Format::Mermaid, false) | (_, true) => ">>",
            _ => ">",
        };
        let mut next = if backwards {
            format!("{}{stem}", head.replace('>', "<"))
        } else {
            format!("{stem}{head}")
        };
        if format == Format::Mermaid
            && let Some(modifier) = self.activation
        {
            next.push(modifier);
        }
        Some(replace(s, r, &next))
    }
}

impl Graph {
    pub(super) fn ungroup(&self, s: &str, i: usize) -> Option<String> {
        let doc = self.lanes.index.as_ref()?;
        let k = self.lanes.teams[i].section;
        let section = &doc.sections[k];
        let body = &s[section.body.clone()];
        let base = section.body.start;
        let mut changes = vec![];
        for e in doc.entries.iter().filter(|e| e.owner == k) {
            if let Some((key, _)) = e.assignment(s) {
                if !matches!(key, "label" | "color") {
                    return None;
                }
                let range = e.removable(s);
                changes.push((range.start - base..range.end - base, String::new()));
            }
        }
        let members = patches(body, changes);
        let mut range = section.span();
        let mut content = members.trim().to_owned();
        if body.contains('\n') && !body.contains("\"\"\"") && !body.contains("'''") {
            let indent = section.indent(s);
            let first = members
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or_default();
            let spaces = &first[..first.len() - first.trim_start().len()];
            let lines = members
                .trim_matches(['\n', '\r'])
                .lines()
                .map(|l| l.strip_prefix(spaces).unwrap_or(l));
            content = lines
                .collect::<Vec<_>>()
                .join(&format!("{}{indent}", newline(s)))
                .trim()
                .to_owned();
        }
        if s[range.end..].starts_with(';') {
            range.end += 1;
        }
        Some(replace(s, range, &content))
    }
    pub(super) fn pair_range(&self, s: &str, i: usize) -> Option<Range<usize>> {
        let message = &self.lanes.messages[i];
        message.ends.as_ref()?;
        if !matches!(message.kind, Delivery::Call | Delivery::Return) {
            return None;
        }
        // A nested call or chain has no independent endpoint pair.
        let e = &self.links[i];
        let statement = self
            .lanes
            .index
            .as_ref()?
            .entries
            .iter()
            .find(|entry| entry.span == e.range)?;
        Some(statement.removable(s))
    }
}
