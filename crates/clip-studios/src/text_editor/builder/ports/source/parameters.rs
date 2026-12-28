//! A generic can drive several bounds in a single declaration and the same
//! spelling can occur on other pages. Bind only tokens inside the known
//! port range, using the comment mask already produced for the source.
use super::*;
use std::collections::BTreeMap;

impl Document<'_> {
    pub(super) fn parameters(&self, span: Span, page: &mut Page) -> Result<(), String> {
        let assign = if self.vhdl { ":=" } else { "=" };
        let delimiter = if self.vhdl { ';' } else { ',' };
        let ident = Regex::new("[A-Za-z_][A-Za-z0-9_]*").unwrap();
        let mut seen = BTreeSet::new();
        for (line, separator) in self.items(span, delimiter) {
            let raw = &self.clean[line.clone()];
            let part = raw.split_once(assign);
            let before = part.map_or(raw, |(k, _)| k);
            let (names, ty) = if self.vhdl {
                let (list, ty) = before.split_once(':').ok_or("Missing generic type.")?;
                (ident.find_iter(list).collect::<Vec<_>>(), ty.trim())
            } else {
                let name = ident
                    .find_iter(before)
                    .last()
                    .ok_or("Missing parameter name.")?;
                (
                    vec![name],
                    before[..name.start()]
                        .trim()
                        .trim_start_matches("parameter")
                        .trim(),
                )
            };
            let value =
                part.map(|(_, value)| trimmed(&self.clean, line.end - value.len()..line.end));
            let shared = names.len() > 1;
            let kind = ty.to_ascii_lowercase();
            for name in names {
                let text = name.as_str();
                if page.params.len() >= 512 || !seen.insert(key(text, page.vhdl)) {
                    return Err(
                        "Use unique parameter names and at most 512 pins and parameters.".into(),
                    );
                }
                page.params.push(Parameter {
                    name: text.into(),
                    word: line.start + name.start()..line.start + name.end(),
                    line: line.clone(),
                    value: value.clone(),
                    id: marker(&page.prefix, "generic", Direction::Input, text),
                    shared,
                    separator,
                    numeric: matches!(
                        kind.as_str(),
                        "" | "integer" | "natural" | "positive" | "signed"
                    ),
                    positive: kind == "positive",
                    external: false,
                    bindings: Vec::new(),
                });
            }
        }
        Ok(())
    }
}

impl Page {
    pub(super) fn bind_parameters(&mut self, ident: &Regex, text: &mut [u8]) -> Result<(), String> {
        if self.params.is_empty() {
            return Ok(());
        }
        let mut map = BTreeMap::new();
        for (i, p) in self.params.iter().enumerate() {
            text[p.word.clone()].fill(b' ');
            map.insert(key(&p.name, self.vhdl), i);
        }
        let opener = if self.vhdl { '(' } else { '[' };
        for (group, d) in self.groups.iter().enumerate() {
            let ty =
                std::str::from_utf8(&text[d.ty.clone()]).map_err(|_| "Invalid HDL type span.")?;
            let Some(at) = ty.find(opener) else { continue };
            for word in ident.find_iter(&ty[at..]) {
                let Some(&index) = map.get(&key(word.as_str(), self.vhdl)) else {
                    continue;
                };
                let start = d.ty.start + at + word.start();
                self.params[index].bindings.push(Binding {
                    group,
                    word: start..start + word.len(),
                });
            }
        }
        for token in self.params.iter().flat_map(|p| &p.bindings) {
            text[token.word.clone()].fill(b' ');
        }
        Ok(())
    }

    pub fn parameter(&self, name: &str) -> Option<usize> {
        self.params.iter().position(|p| {
            if self.vhdl {
                p.name.eq_ignore_ascii_case(name)
            } else {
                p.name == name
            }
        })
    }

    pub fn dependents(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let p = &self.params[i];
        self.ports
            .iter()
            .enumerate()
            .filter_map(move |(j, pin)| p.drives(pin.group).then_some(j))
    }
}

impl Parameter {
    pub fn drives(&self, group: usize) -> bool {
        self.bindings
            .binary_search_by_key(&group, |u| u.group)
            .is_ok()
    }
    pub fn number(&self, s: &str) -> Option<u32> {
        if !self.numeric {
            return None;
        }
        let n = &s[self.value.clone()?];
        if n.chars().all(|c| c.is_ascii_digit()) {
            n.parse().ok()
        } else {
            None
        }
    }
    pub fn allows_width(&self, s: &str) -> bool {
        self.numeric && (self.value.is_none() || self.number(s).is_some_and(|n| n > 0))
    }
}
