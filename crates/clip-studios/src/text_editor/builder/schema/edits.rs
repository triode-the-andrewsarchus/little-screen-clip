use super::*;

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
    fn statement(self, d: &Draft, name: &str) -> String {
        let kind = d.kind.trim();
        let primary = d.primary;
        let method = if d.method { "()" } else { "" };
        let access = d.visibility;
        match self {
            Db => {
                let mut settings = vec![];
                if primary {
                    settings.push("pk")
                }
                if d.required {
                    settings.push("not null")
                }
                let suffix = if settings.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", settings.join(", "))
                };
                format!("  {name} {kind}{suffix}")
            }
            Network => {
                let suffix = address_setting(&d.host_address);
                format!("    {name}{suffix};")
            }
            Entities => format!(
                "{}{name} {{label: \"{kind}\"}}",
                if primary { "*" } else { "" }
            ),
            Er => format!("        {kind} {name}{}", if primary { " PK" } else { "" }),
            Classes if d.method => format!("        {access}{name}() {kind}").trim_end().into(),
            Classes => format!("        {access}{kind} {name}"),
            Plant | Nomnoml => {
                let typed = if kind.is_empty() {
                    String::new()
                } else {
                    format!(": {kind}")
                };
                format!("  {access}{name}{method}{typed}")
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

pub(super) fn type_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_".contains(c))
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

    pub(super) fn may_add_member(&self, i: usize) -> bool {
        let g = &self.document.groups[i];
        if !simple_identifier(self.draft.member.trim())
            || g.fields.len() >= 128
            || matches!(g.insertion, Insertion::Locked)
        {
            return false;
        }
        match self.language {
            Network if !valid_address(&self.draft.host_address) => return false,
            Db | Entities | Er if !type_name(&self.draft.kind) => return false,
            _ => {}
        }
        self.language.class()
            || !g
                .fields
                .iter()
                .any(|field| field.name == self.draft.member.trim())
    }

    pub(super) fn add_member(&self, s: &str, i: usize, name: &str) -> Option<String> {
        let group = &self.document.groups[i];
        let nl = newline(s);
        let text = self.language.statement(&self.draft, name);
        let close = if self.language == Plant { "}" } else { "    }" };
        Some(match group.insertion {
            Insertion::Block(at) => insert(s, at, &text),
            Insertion::Body(at) => replace(s, at..at, &format!(" {{{nl}{text}{nl}{close}")),
            Insertion::Bracket(at) => {
                let marker = if group.fields.is_empty() { "|" } else { ";" };
                replace(s, at..at, &format!("{marker}{}", text.trim()))
            }
            Insertion::Implicit => {
                let header = self.language.declaration(&group.key, "class");
                insert(
                    s,
                    self.document.end,
                    &format!("{header} {{{nl}{text}{nl}{close}"),
                )
            }
            Insertion::Locked => return None,
        })
    }

    pub(super) fn join(
        &self,
        s: &str,
        mut from: Port,
        mut to: Port,
    ) -> Result<String, &'static str> {
        if self.language == Network {
            return self.share_host(s, from, to);
        }
        if self.language == Db {
            if from.row.is_none() || to.row.is_none() {
                return Err("Drag from one column to another to define a reference.");
            }
        } else {
            from.row = None;
            to.row = None;
        }
        if from == to {
            return Err("Choose a different endpoint.");
        }
        if self.document.links.len() >= 256 {
            return Err("This drawing has reached the connection limit.");
        }
        if self
            .document
            .links
            .iter()
            .any(|e| (e.from == from && e.to == to) || (e.from == to && e.to == from))
        {
            return Err("Already connected. Select the existing relationship to edit it.");
        }
        let text = self.connection(from, to)?;
        Ok(insert(s, self.document.end, &text))
    }
    fn connection(&self, from: Port, to: Port) -> Result<String, &'static str> {
        let left = self.endpoint(from);
        let right = self.endpoint(to);
        let op = self.draft.style;
        let caption = self.draft.label.trim();
        if !caption.is_empty() && !plain(caption) {
            return Err("Use a simple label for new relationships.");
        }
        let base = format!("{left} {op} {right}");
        let text = match self.language {
            Db => format!("Ref: {base}"),
            Entities if !caption.is_empty() => format!("{base} {{label: \"{caption}\"}}"),
            Er => format!(
                "    {base} : \"{}\"",
                if caption.is_empty() { "has" } else { caption }
            ),
            Nomnoml => format!("[{left}] {op} [{right}]"),
            Classes | Plant if !caption.is_empty() => format!("{base} : {caption}"),
            _ => base,
        };
        Ok(text)
    }

    fn share_host(&self, s: &str, from: Port, to: Port) -> Result<String, &'static str> {
        let name = &self
            .member(from)
            .ok_or("Drag a host to another network.")?
            .name;
        let target = &self.document.groups[to.node];
        if target.fields.iter().any(|f| f.name == *name) {
            return Err("This network already contains the host.");
        }
        let Insertion::Block(at) = target.insertion else {
            return Err("Open Source to edit this network.");
        };
        Ok(insert(s, at, &format!("    {name};")))
    }

    pub(super) fn change_type(&self, s: &str, p: Port, value: &str) -> Option<String> {
        let group = &self.document.groups[p.node];
        let Some(member) = self.member(p) else {
            if self.language != Network || !valid_address(value) {
                return None;
            }
            if let Some(range) = group.address.clone() {
                return Some(replace(s, range, value));
            }
            return Some(insert(
                s,
                group.header.end,
                &format!("    address = \"{value}\";"),
            ));
        };
        if let Some(span) = member.typed.clone() {
            let token = if self.language == Entities {
                format!("\"{value}\"")
            } else {
                value.into()
            };
            return Some(replace(s, span, &token));
        }
        match self.language {
            Network => {
                let raw = &s[member.source.clone()];
                let at = member.source.start + raw.rfind(';')?;
                if let Some(end) = raw.rfind(']') {
                    let at = member.source.start + end;
                    let comma = if raw[..end].trim_end().ends_with('[') {
                        ""
                    } else {
                        ", "
                    };
                    Some(replace(s, at..at, &format!("{comma}address = \"{value}\"")))
                } else {
                    Some(replace(s, at..at, &address_setting(value)))
                }
            }
            Entities => {
                let end = member.source.end;
                if s[end..].trim_start().starts_with('{') {
                    return None;
                }
                Some(replace(s, end..end, &format!(" {{label: \"{value}\"}}")))
            }
            _ => None,
        }
    }

    pub(super) fn change_caption(&self, s: &str, i: usize) -> Option<String> {
        let link = &self.document.links[i];
        let span = link.caption.clone()?;
        let value = self.draft.label.trim();
        if !plain(value) || value == link.label {
            return None;
        }
        let text = match self.language {
            Entities | Er => format!("\"{value}\""),
            _ if span.is_empty() => format!(" : {value}"),
            _ => value.into(),
        };
        Some(replace(s, span, &text))
    }
}
