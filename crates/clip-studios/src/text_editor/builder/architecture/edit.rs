use super::*;

pub(super) fn literal(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || " _.-?!/,+&:()#".contains(c))
}

pub(super) fn endpoint(kind: &str) -> bool {
    !kind.ends_with("Boundary")
        && !matches!(
            kind,
            "group" | "deploymentEnvironment" | "package" | "rectangle" | "enterprise"
        )
}

impl Draft {
    // A pre-existing description can contain escapes or markup outside the
    // input subset. Preserve it when only a different field was edited.
    pub(super) fn valid(&self, old: &Draft) -> bool {
        let optional =
            |new: &str, previous: &str| new == previous || new.is_empty() || literal(new);
        (self.name == old.name || literal(&self.name))
            && optional(&self.description, &old.description)
            && optional(&self.technology, &old.technology)
    }
    pub(super) fn changed(&self, old: &Draft) -> bool {
        self.name != old.name
            || self.description != old.description
            || self.technology != old.technology
    }
}

pub(super) fn alone(
    s: &str,
    head: &Range<usize>,
    body: &Option<Range<usize>>,
) -> Option<Range<usize>> {
    let end = body.as_ref().map_or(head.end, |r| r.end + 1);
    let line = drawing::entry_line(s, head.start..end)?;
    s[end..line.end].trim().is_empty().then_some(line)
}

fn indent(s: &str, at: usize) -> &str {
    let line = &s[s[..at].rfind('\n').map_or(0, |i| i + 1)..at];
    &line[..line.len() - line.trim_start().len()]
}

pub(super) struct Site {
    at: usize,
    pub(super) indent: String,
    close: String,
}

impl Site {
    pub(super) fn block(s: &str, body: &Range<usize>) -> Self {
        let line = s[..body.end].rfind('\n').map_or(0, |n| n + 1);
        let own_line = s[line..body.end].trim().is_empty();
        let outer = indent(s, body.start);
        let inner = s[body.clone()]
            .lines()
            .skip(1)
            .find(|l| !l.trim().is_empty())
            .map(|l| &l[..l.len() - l.trim_start().len()])
            .filter(|i| i.len() > outer.len());
        Self {
            at: if own_line { line } else { body.end },
            indent: inner
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{outer}    ")),
            close: if own_line {
                String::new()
            } else {
                outer.into()
            },
        }
    }
    pub(super) fn insert(&self, s: &str, item: &str) -> String {
        let nl = newline(s);
        let leading = if s[..self.at].ends_with('\n') { "" } else { nl };
        replace(
            s,
            self.at..self.at,
            &format!("{leading}{}{item}{nl}{}", self.indent, self.close),
        )
    }
}

impl Diagram {
    fn site(&self, s: &str, parent: Option<usize>) -> Option<Site> {
        if let Some(i) = parent {
            return Some(Site::block(s, self.elements[i].body.as_ref()?));
        }
        Some(if self.language == Workspace {
            Site::block(s, &self.root)
        } else {
            Site {
                at: self.root.end,
                indent: if self.native.is_some() {
                    self.elements
                        .iter()
                        .find(|e| e.parent.is_none())
                        .map_or("    ", |e| indent(s, e.header.start))
                        .into()
                } else {
                    String::new()
                },
                close: String::new(),
            }
        })
    }

    // PlantUML macros must declare an element before its first relationship.
    // Keep the declaration in its own scope and don't move comments or views.
    fn declaration_site(&self, s: &str, parent: Option<usize>) -> Option<Site> {
        let mut site = self.site(s, parent)?;
        let scope = parent
            .and_then(|i| self.elements[i].body.as_ref())
            .unwrap_or(&self.root);
        for link in &self.links {
            let pos = link.header.start;
            if !scope.contains(&pos)
                || self.elements.iter().any(|e| {
                    e.body
                        .as_ref()
                        .is_some_and(|r| r.start > scope.start && r.contains(&pos))
                })
            {
                continue;
            }
            if let Some(line) = drawing::entry_line(s, link.header.clone()) {
                site.at = line.start;
                site.close.clear();
                break;
            }
        }
        Some(site)
    }

    pub(super) fn accepts(&self, parent: Option<usize>, kind: &str) -> bool {
        let scope = parent.map(|i| self.elements[i].kind.as_str());
        match self.language {
            Components | UseCases => matches!(
                scope,
                None | Some("package" | "rectangle" | "cloud" | "node" | "frame" | "folder")
            ),
            C4 if self.native.is_some() => scope.is_none_or(mermaid::scope),
            C4 => scope.is_none_or(mermaid::scope),
            Workspace => match kind {
                "deploymentEnvironment" => scope.is_none(),
                "deploymentNode" => {
                    matches!(scope, Some("deploymentEnvironment" | "deploymentNode"))
                }
                "infrastructureNode" | "containerInstance" | "softwareSystemInstance" => {
                    scope == Some("deploymentNode")
                }
                "container" => scope == Some("softwareSystem"),
                "component" => scope == Some("container"),
                "person" | "softwareSystem" | "element" | "group" => {
                    matches!(scope, None | Some("group" | "enterprise"))
                }
                _ => false,
            },
        }
    }

    pub(super) fn destinations(&self, kind: &str, moving: Option<usize>) -> Vec<Option<usize>> {
        let outside = |i: usize| {
            moving.is_none_or(|m| {
                m != i
                    && self.elements[m]
                        .body
                        .as_ref()
                        .is_none_or(|r| !r.contains(&self.elements[i].header.start))
            })
        };
        std::iter::once(None)
            .chain((0..self.elements.len()).filter(|&i| outside(i)).map(Some))
            .filter(|&parent| self.accepts(parent, kind))
            .collect()
    }

    pub(super) fn target(&mut self, preferred: Option<usize>) {
        let valid = self.destinations(self.kind, None);
        self.parent = if valid.contains(&preferred) {
            preferred
        } else {
            valid.first().copied().flatten()
        };
    }

    pub(super) fn references(&self, kind: &str) -> Vec<usize> {
        let target = match kind {
            "containerInstance" => "container",
            "softwareSystemInstance" => "softwareSystem",
            _ => return Vec::new(),
        };
        self.elements
            .iter()
            .enumerate()
            .filter_map(|(i, n)| (n.kind == target && n.id.is_some()).then_some(i))
            .collect()
    }

    fn declaration(&self, s: &str, id: &str, name: &str) -> String {
        let kind = self.kind;
        let header = match (self.language, kind) {
            (C4, _) => format!(r#"{kind}({id}, "{name}")"#),
            (Workspace, "containerInstance" | "softwareSystemInstance") => {
                format!("{id} = {kind} {name}")
            }
            (Workspace, "group") => format!(r#"group "{name}""#),
            (Workspace, "element") => format!(r#"{id} = element "{name}" "Stage""#),
            (Workspace, _) => format!(r#"{id} = {kind} "{name}""#),
            _ => format!(r#"{kind} "{name}" as {id}"#),
        };
        let container = mermaid::scope(kind) && self.language == C4;
        if container
            || kind.ends_with("Boundary")
            || matches!(
                kind,
                "group" | "package" | "rectangle" | "deploymentEnvironment" | "deploymentNode"
            )
        {
            let prefix = self
                .site(s, self.parent)
                .map_or(String::new(), |site| site.indent);
            let nl = newline(s);
            let child = self.native.as_ref().map_or(String::new(), |native| {
                format!("{prefix}    {}{nl}", native.member(id, kind))
            });
            format!("{header} {{{nl}{child}{prefix}}}")
        } else {
            header
        }
    }

    pub(super) fn can_create(&self) -> bool {
        // A C4 boundary in Mermaid must be born with its first member.
        let slots = 1 + usize::from(self.native.is_some() && mermaid::scope(self.kind));
        let fallback = self.native.is_some() && self.name.trim().is_empty();
        let valid = if self.kind.ends_with("Instance") {
            self.references(self.kind)
                .iter()
                .any(|&i| self.elements[i].key() == self.name)
        } else {
            fallback || literal(&self.name)
        };
        self.elements.len() + slots <= 64 && valid
    }

    pub(super) fn can_connect(&self, kind: &str) -> bool {
        // A Mermaid boundary is also a valid named endpoint.
        self.native.is_some() || endpoint(kind)
    }

    pub(super) fn addressable(&self, i: usize) -> bool {
        let item = &self.elements[i];
        item.id.is_some() && self.can_connect(&item.kind)
    }

    pub(super) fn can_join(&self) -> bool {
        self.links.len() < 256
            && (plant::semantic(self.style)
                || literal(&self.relation)
                || self.language.uml() && self.relation.trim().is_empty())
    }

    pub(super) fn link_text(&self, a: &str, b: &str) -> String {
        let name = if plant::semantic(self.style) {
            self.style
        } else {
            self.relation.trim()
        };
        match self.language {
            C4 => format!(r#"{}({a}, {b}, "{name}")"#, self.style),
            Workspace => format!(r#"{a} -> {b} "{name}""#),
            _ => {
                let suffix = if name.is_empty() {
                    String::new()
                } else {
                    format!(" : {name}")
                };
                format!("{a} {} {b}{suffix}", plant::arrow(self.style))
            }
        }
    }

    fn inside(&self, s: &str, item: &str) -> String {
        if let Some(site) = self.declaration_site(s, self.parent) {
            site.insert(s, item)
        } else {
            // A leaf workspace system can acquire its first container.
            let parent = &self.elements[self.parent.unwrap()];
            let at = parent.header.end;
            let prefix = indent(s, parent.header.start);
            let nl = newline(s);
            replace(
                s,
                at..at,
                &format!(" {{{nl}{prefix}    {item}{nl}{prefix}}}"),
            )
        }
    }

    pub(super) fn add(&self, s: &str, from: Option<usize>) -> (String, String) {
        let mut name = self.name.trim();
        if self.native.is_some() && name.is_empty() {
            name = match self.kind {
                "Deployment_Node" | "Node_L" | "Node_R" => "Host",
                "Container_Boundary" => "Application",
                "Enterprise_Boundary" => "Organization",
                "System_Boundary" => "Platform",
                _ => friendly(self.kind),
            };
        }
        let id = if let Some(data) = &self.native {
            data.id(name, self.kind)
        } else {
            (1..)
                .map(|i| format!("item{i}"))
                .find(|v| !s.contains(v))
                .unwrap()
        };
        let header = self.declaration(s, &id, name);
        let mut edited = self.inside(s, &header);
        if let Some(a) = from.and_then(|i| self.elements[i].id.as_deref()) {
            let link = self.link_text(a, &id);
            // Insertion of a declaration shifts the model's closing brace.
            let mut site = self.site(s, None).unwrap();
            site.at += edited.len() - s.len();
            edited = site.insert(&edited, &link);
        }
        (id, edited)
    }

    pub(super) fn join(&mut self, s: &str, a: usize, b: usize, view: &mut View) -> Option<String> {
        if !self.can_join() || !self.addressable(a) || !self.addressable(b) {
            self.note =
                Some("Choose two addressable elements and a valid relationship label.".into());
            return None;
        }
        let label = if plant::semantic(self.style) {
            self.style
        } else {
            self.relation.trim()
        };
        if let Some(i) = self
            .links
            .iter()
            .position(|l| l.from == a && l.to == b && (self.native.is_some() || l.name == label))
        {
            self.select(s, Some(Pick::Link(i)));
            self.note = Some("This relationship already exists.".into());
            return None;
        }
        let id = |i: usize| self.elements[i].id.as_deref().unwrap();
        let link = self.link_text(id(a), id(b));
        view.focus = Some(format!("#{}", self.links.len()));
        Some(self.site(s, None)?.insert(s, &link))
    }
}

impl Fields {
    pub(super) fn draft(&self, s: &str, name: &str, parent: Option<usize>) -> Draft {
        Draft {
            focus_name: false,
            endpoint_filter: Default::default(),
            stereotype: self
                .decoration
                .as_ref()
                .map_or("", |d| d.stereotype(s))
                .into(),
            name: name.into(),
            parent,
            description: self.read(s, self.description).into(),
            technology: self.read(s, self.technology).into(),
        }
    }
    fn patches(
        &self,
        language: Language,
        s: &str,
        draft: &Draft,
        edits: &mut Vec<(Range<usize>, String)>,
    ) {
        let sep = if language == C4 { ", " } else { " " };
        let mut extra: Vec<&str> = Vec::new();
        for (index, text) in [
            (self.description, &draft.description),
            (self.technology, &draft.technology),
        ] {
            let Some(i) = index else { continue };
            if self.read(s, index) == text {
                continue;
            }
            if let Some(r) = self.values.get(i) {
                edits.push((r.clone(), text.to_string()));
            } else {
                let j = i - self.values.len();
                if extra.len() <= j {
                    extra.resize(j + 1, "");
                }
                extra[j] = text;
            }
        }
        if !extra.is_empty() {
            let append = extra.iter().map(|v| format!("{sep}\"{v}\"")).collect();
            edits.push((self.end..self.end, append));
        }
    }
}

impl Diagram {
    pub(super) fn change_element(&self, s: &str, i: usize) -> String {
        let item = &self.elements[i];
        let mut edits = Vec::new();
        if let Some(label) = &item.label
            && item.name != self.draft.name
        {
            let name = if self.language.uml()
                && !matches!(
                    s.as_bytes().get(label.start.saturating_sub(1)),
                    Some(b'"' | b'[' | b'(' | b':')
                ) {
                format!(
                    "\"{}\" as {}",
                    self.draft.name,
                    item.id.as_deref().unwrap_or("")
                )
            } else {
                self.draft.name.clone()
            };
            edits.push((label.clone(), name));
        }
        if self.native.is_some() || item.fields.named {
            item.fields.named_edits(s, &self.draft, &mut edits);
        } else {
            item.fields
                .patches(self.language, s, &self.draft, &mut edits);
        }
        patches(s, edits)
    }

    pub(super) fn change_link(&self, s: &str, i: usize) -> String {
        let link = &self.links[i];
        let mut edits = Vec::new();
        let name = &self.draft.name;
        if let Some(span) = &link.label {
            if link.name != *name {
                edits.push((span.clone(), name.clone()));
            }
            if self.native.is_some() || link.fields.named {
                link.fields.named_edits(s, &self.draft, &mut edits);
            } else {
                link.fields
                    .patches(self.language, s, &self.draft, &mut edits);
            }
        } else {
            let suffix = if self.language == Workspace {
                let tech = &self.draft.technology;
                if tech.is_empty() {
                    format!(" \"{name}\"")
                } else {
                    format!(" \"{name}\" \"{tech}\"")
                }
            } else {
                format!(" : {name}")
            };
            edits.push((link.header.end..link.header.end, suffix));
        }
        patches(s, edits)
    }

    pub(super) fn move_to(&self, s: &str, i: usize) -> Result<String, &'static str> {
        let item = &self.elements[i];
        let lines = if self.native.is_some() {
            let end = item.body.as_ref().map_or(item.header.end, |r| r.end + 1);
            // The native C4 projection accepts a single call per physical
            // line. An inline comment belongs to the moving declaration.
            drawing::entry_line(s, item.header.start..end)
        } else {
            alone(s, &item.header, &item.body)
        }
        .ok_or("Use Source to move an inline declaration.")?;
        let parent = self.draft.parent;
        if self.last_member(i) {
            return Err(
                "A C4 boundary needs a member. Add another or dissolve the boundary first.",
            );
        }
        if parent == item.parent || !self.destinations(&item.kind, Some(i)).contains(&parent) {
            return Err("Choose a different compatible parent.");
        }
        let old = indent(s, item.header.start);
        if let Some(site) = self.declaration_site(s, parent) {
            if self.language != Workspace
                && self.native.is_none()
                && self.links.iter().any(|e| {
                    e.header.start < site.at
                        && !lines.contains(&e.header.start)
                        && [e.from, e.to]
                            .iter()
                            .any(|&j| lines.contains(&self.elements[j].header.start))
                })
            {
                return Err("Move the destination above the referencing links in Source first.");
            }
            if !s[..site.at].ends_with('\n') {
                return Err("Use Source for a shared closing line.");
            }
            return drawing::move_lines(s, lines, site.at, old, &site.indent);
        }
        let container = &self.elements[parent.unwrap()];
        let at = container.header.end;
        let outer = indent(s, container.header.start);
        let nl = newline(s);
        let block = s[lines.clone()]
            .lines()
            .map(|line| format!("{outer}    {}{nl}", line.strip_prefix(old).unwrap_or(line)))
            .collect::<String>();
        Ok(patches(
            s,
            vec![
                (lines, String::new()),
                (at..at, format!(" {{{nl}{block}{outer}}}")),
            ],
        ))
    }

    pub(super) fn removable(&self, s: &str, pick: Pick) -> Option<Vec<Range<usize>>> {
        let i = match pick {
            Pick::Port(port) => port.node,
            Pick::Link(i) => {
                let e = &self.links[i];
                if e.body.is_some() {
                    return None;
                }
                if let Some(native) = &self.native {
                    let key = Target::Link(self.elements[e.from].key(), self.elements[e.to].key());
                    return native.output.removal(s, &key, &e.header);
                }
                return Some(vec![alone(s, &e.header, &e.body)?]);
            }
        };
        let item = &self.elements[i];
        if self.last_member(i)
            || self.links.iter().any(|l| l.from == i || l.to == i)
            || item
                .body
                .as_ref()
                .is_some_and(|r| !s[r.clone()].trim().is_empty())
        {
            return None;
        }
        if let Some(native) = &self.native {
            return native
                .output
                .removal(s, &Target::Element(item.key()), &item.header);
        }
        let r = alone(s, &item.header, &item.body)?;
        if let Some(id) = item.id.as_deref()
            && (s[..r.start].contains(id) || s[r.end..].contains(id))
        {
            return None;
        }
        Some(vec![r])
    }
}
