use super::*;

mod member;
mod relationship;

impl Language {
    pub(super) fn types(self) -> &'static [&'static str] {
        match self {
            Db | Entities => &[
                "int",
                "varchar",
                "text",
                "boolean",
                "timestamp",
                "uuid",
                "bigint",
                "date",
                "decimal",
            ],
            Network => &[""],
            Er => &[
                "string",
                "int",
                "float",
                "boolean",
                "date",
                "timestamp",
                "uuid",
            ],
            _ => &["String", "int", "bool", "float", "Date", "void", ""],
        }
    }
    fn declaration(self, name: &str, kind: &str) -> String {
        match self {
            Plant => format!("{kind} {name}"),
            Classes => format!("    class {name}"),
            _ => format!("    {name}"),
        }
    }
    fn statement(self, d: &Draft, name: &str, reference: Option<&str>) -> String {
        let kind = d.kind.trim();
        let args = if d.method {
            format!("({})", d.parameters)
        } else {
            String::new()
        };
        let access = d.visibility;
        let modifier = d.modifier.token(self);
        match self {
            Db => format!("  {name} {kind}{}", d.column.suffix(d.flags, reference)),
            Network => format!("    {name}{};", address_setting(&d.host_address)),
            Entities => {
                let label = if kind.is_empty() {
                    String::new()
                } else {
                    format!(r#" {{label: "{kind}"}}"#)
                };
                format!("{}{name}{label}", d.flags.prefix())
            }
            Er => {
                let keys = d.flags.badges().replace("/", ", ");
                let note = if d.note.is_empty() {
                    String::new()
                } else {
                    format!(r#" "{}""#, d.note)
                };
                let gap = if keys.is_empty() { "" } else { " " };
                format!("        {kind} {name}{gap}{keys}{note}")
            }
            Classes if d.method => {
                let ty = if kind.is_empty() {
                    String::new()
                } else {
                    format!(" {kind}")
                };
                format!("        {access}{name}{args}{ty}{modifier}")
            }
            Classes if kind.is_empty() => format!("        {access}{name}{modifier}"),
            Classes => format!("        {access}{kind} {name}{modifier}"),
            Plant | Nomnoml => {
                let typed = if kind.is_empty() {
                    String::new()
                } else {
                    format!(": {kind}")
                };
                format!("  {modifier}{access}{name}{args}{typed}")
            }
        }
    }
}

fn address_setting(address: &str) -> String {
    if address.is_empty() {
        String::new()
    } else {
        format!(" [address = \"{address}\"]")
    }
}

pub(super) fn valid_address(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || ".:/-_, ".contains(c))
}

impl Schema {
    pub(super) fn add(&self, s: &str) -> String {
        let name = self.draft.name.trim();
        let nl = newline(s);
        let text = match self.language {
            Db => format!("Table {name} {{{nl}  id int [pk]{nl}}}"),
            Network => format!("  network {name} {{{nl}    {name}_gateway;{nl}  }}"),
            Entities => format!("[{name}]{nl}*id"),
            Er => format!("    {name} {{{nl}        string id PK{nl}    }}"),
            Nomnoml => format!("[{name}]"),
            lang => lang.declaration(name, self.draft.group_kind),
        };
        insert(s, self.document.end, &text)
    }

    pub(super) fn new_group(&self, s: &str) -> Revision {
        let name = self.draft.name.trim();
        if !identifier(name) {
            return Err("Start the name with a letter or underscore.");
        }
        if self
            .document
            .groups
            .iter()
            .any(|g| g.name == name || g.key == name)
        {
            return Err("Choose an unused name.");
        }
        if self.document.groups.len() >= MAX_CARDS {
            return Err(LIMIT);
        }
        Ok(self.add(s))
    }

    pub(super) fn new_member(&self, s: &str, i: usize) -> Revision {
        let d = &self.draft;
        let name = d.member.trim();
        let g = &self.document.groups[i];
        if !identifier(name) {
            return Err("Enter a name without spaces, starting with a letter or underscore.");
        }
        if g.fields.len() >= 128 {
            return Err(LIMIT);
        }
        if g.name_conflict(name, d.method, None) {
            return Err("This name is already in use.");
        }
        self.validate_member()?;
        self.add_member(s, i, name)
            .ok_or("Open Source to add a row in this declaration.")
    }
    fn validate_member(&self) -> Result<(), &'static str> {
        let d = &self.draft;
        if self.language == Network {
            if !valid_address(&d.host_address) {
                return Err("Enter a valid address.");
            }
        } else if !valid_type(self.language, d.kind.trim()) {
            return Err(member::TYPE);
        }
        if d.method && !valid_parameters(self.language, &d.parameters) {
            return Err(member::PARAMETERS);
        }
        d.column.validate()?;
        ensure_text(&d.note)
    }

    pub(super) fn add_member(&self, s: &str, i: usize, name: &str) -> Option<String> {
        let group = &self.document.groups[i];
        let nl = newline(s);
        let endpoint = self.draft.reference.map(|p| self.endpoint(p));
        let text = self
            .language
            .statement(&self.draft, name, endpoint.as_deref());
        let close = if self.language == Plant { "}" } else { "    }" };
        Some(match group.insertion {
            Insertion::Block(at) => insert(s, at, &text),
            Insertion::Section(section) => {
                let area = &self.document.network.as_ref()?.sections[section];
                let (slot, body) = area.insertion(s, text.trim());
                replace(s, slot, &body)
            }
            Insertion::Body(at) => replace(s, at..at, &format!(" {{{nl}{text}{nl}{close}")),
            Insertion::Bracket(at) => {
                classes::insert_nomnoml(s, group, at, self.draft.method, &text)
            }
            Insertion::Implicit => {
                let header = self.language.declaration(&self.endpoint(i.into()), "class");
                insert(
                    s,
                    self.document.end,
                    &format!("{header} {{{nl}{text}{nl}{close}"),
                )
            }
            Insertion::Locked => return None,
        })
    }
}

impl Group {
    fn name_conflict(&self, name: &str, method: bool, editing: Option<usize>) -> bool {
        self.fields.iter().enumerate().any(|(j, m)| {
            Some(j) != editing && m.name.trim_matches('"') == name && (!method || !m.is_method())
        })
    }
}
pub(super) fn inner(s: &str, r: Range<usize>) -> Range<usize> {
    let text = &s[r.clone()];
    if text.len() >= 2
        && text.starts_with(['"', '\x60'])
        && text.as_bytes()[0] == text.as_bytes()[text.len() - 1]
    {
        return r.start + 1..r.end - 1;
    }
    r
}

pub(super) fn identifier(name: &str) -> bool {
    name.len() <= 100
        && (simple_identifier(name)
            || name.strip_prefix('_').is_some_and(|tail| {
                !tail.is_empty() && tail.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
            }))
}

fn valid_type(lang: Language, kind: &str) -> bool {
    if kind.len() > 128 {
        return false;
    }
    match lang {
        Db | Er => data_type(kind),
        Entities => ensure_text(kind).is_ok(),
        _ => valid_parameters(lang, kind) && !kind.contains(':'),
    }
}

fn data_type(kind: &str) -> bool {
    let kind = kind.trim_end_matches("[]");
    let Some((name, values)) = kind.split_once('(') else {
        return kind.split('.').all(identifier);
    };
    let numeric = |v: &str| !v.trim().is_empty() && v.trim().chars().all(|c| c.is_ascii_digit());
    identifier(name)
        && values
            .strip_suffix(')')
            .is_some_and(|list| list.split(',').all(numeric))
}

fn valid_parameters(lang: Language, v: &str) -> bool {
    v.chars().all(|c| {
        c.is_alphanumeric() || " _,:<>?~.".contains(c) || (lang != Nomnoml && "[]".contains(c))
    })
}

fn ensure_text(value: &str) -> Result<(), &'static str> {
    if value
        .chars()
        .any(|c| c.is_control() || "\"\\;{}[]\x60".contains(c))
        || value.contains("%%")
    {
        return Err("Use one line of text without quotes or diagram delimiters.");
    }
    Ok(())
}

fn erd_label(s: &str, slot: Option<Range<usize>>, after: usize, value: &str) -> Patch {
    let label = format!(r#""{value}""#);
    if let Some(range) = slot.filter(|r| !r.is_empty()) {
        return (range, label);
    }
    let tail = s[after..].trim_start_matches([' ', '\t']);
    if let Some(rest) = tail.strip_prefix('{') {
        let at = s.len() - rest.len();
        let comma = if rest.trim_start().starts_with('}') {
            ""
        } else {
            ", "
        };
        return (at..at, format!("label: {label}{comma}"));
    }
    (after..after, format!(" {{label: {label}}}"))
}

/// A token replacement must precede an insertion at its left boundary
/// (such as adding visibility while renaming an untyped property).
fn apply(s: &str, mut edits: Vec<Patch>) -> Revision {
    edits.sort_by_key(|(r, _)| (r.start, std::cmp::Reverse(r.end)));
    edits.dedup();
    let mut previous = 0..0;
    for (r, _) in &edits {
        if r.start < previous.end && !(r.is_empty() && r.start == previous.start) {
            return Err("These declarations overlap. Edit their source together.");
        }
        if !r.is_empty() {
            previous = r.clone();
        }
    }
    Ok(patches(s, edits))
}
