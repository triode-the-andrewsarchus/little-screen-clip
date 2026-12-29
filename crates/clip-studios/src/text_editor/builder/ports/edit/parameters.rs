//! Parameter definitions and their bus references are one source edit.
//! A parameter shared across names or used outside known port bounds
//! stays locked wherever an isolated edit could break its meaning.
use super::*;

fn decimal(text: &str) -> Option<u32> {
    let value = text.trim();
    value
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| value.parse().ok())
        .flatten()
}

impl source::Parameter {
    fn check_value(&self, s: &str, value: &str) -> Result<u32, &'static str> {
        if self.shared || self.number(s).is_none() {
            return Err("Edit this default in Source.");
        }
        let n = decimal(value).ok_or("Enter a non-negative decimal number.")?;
        if n == 0 && (self.positive || !self.bindings.is_empty()) {
            return Err("This value needs to be at least 1.");
        }
        Ok(n)
    }
}

impl Ports {
    pub fn preview(&self, s: &str) -> Option<(usize, u32)> {
        let Target::Parameter(i) = self.selected? else {
            return None;
        };
        if self.form.value == self.original.value {
            return None;
        }
        Some((
            i,
            self.page().params[i]
                .check_value(s, &self.form.value)
                .ok()?,
        ))
    }
}

impl Page {
    /// Collect independent patches. Attribute grouped declarations to the
    /// one range they share and avoid touching identical words on other pages.
    pub fn parameter_changes(
        &self,
        s: &str,
        i: usize,
        form: &Form,
    ) -> Result<Vec<Patch>, &'static str> {
        let param = &self.params[i];
        let mut edits = Vec::new();
        let name = form.name.trim();
        if name != param.name {
            if param.external {
                return Err("Name also used outside bus ranges. Rename it in Source.");
            }
            let same = self.vhdl && param.name.eq_ignore_ascii_case(name);
            if !same && !self.valid_name(name, None) {
                return Err("Choose an unused HDL identifier.");
            }
            edits.push((param.word.clone(), name.into()));
            edits.extend(param.bindings.iter().map(|b| (b.word.clone(), name.into())));
        }
        let value = form.value.trim();
        if let Some(r) = param.value.clone().filter(|r| s[r.clone()] != *value) {
            param.check_value(s, value)?;
            edits.push((r, value.into()));
        }
        Ok(edits)
    }

    fn parameter_insert(&self, s: &str, form: &Form) -> Option<Vec<Patch>> {
        let name = form.name.trim();
        let value = form.value.trim();
        if !self.valid_name(name, None)
            || decimal(value)? == 0
            || self.ports.len() + self.params.len() >= 512
        {
            return None;
        }
        let item = if self.vhdl {
            format!("{name} : positive := {value}")
        } else {
            format!("parameter {name} = {value}")
        };
        if let Some(body) = &self.param_body {
            let last = self.params.last().map(|p| (&p.line, p.separator));
            return self.append(s, body, last, &[item]);
        }
        let at = self.port_start;
        let clause = if self.vhdl {
            format!("generic ({item});{}{}", newline(s), indent(s, at))
        } else {
            let gap = if at == self.title.end { " " } else { "" };
            format!("{gap}#({item}) ")
        };
        Some(vec![(at..at, clause)])
    }

    pub fn add_parameter(&self, s: &str, form: &Form) -> Option<String> {
        let mut edits = self.parameter_insert(s, form)?;
        if let Some(i) = form.link {
            let mut pin = Form::read(s, self, Target::Pin(i));
            pin.width = Width::Parameter(form.name.trim().into());
            edits.push(self.pin_change(s, i, &pin)?);
        }
        Some(patches(s, edits))
    }

    pub fn parameter_extent(&self, s: &str, i: usize) -> Option<Span> {
        let p = self.params.get(i)?;
        if p.external || !p.bindings.is_empty() || p.shared {
            return None;
        }
        let sole = self.params.len() == 1;
        let region = if sole {
            let clause = self.param_clause.clone()?;
            let keyword = s[clause.start..self.param_body.as_ref()?.start - 1].trim();
            if !keyword.eq_ignore_ascii_case(if self.vhdl { "generic" } else { "#" }) {
                return None;
            }
            clause
        } else {
            // A following bare Verilog assignment may inherit this type.
            if !self.vhdl
                && self
                    .params
                    .get(i + 1)
                    .is_some_and(|next| !s[next.line.clone()].starts_with("parameter "))
            {
                return None;
            }
            p.line.clone()
        };
        let text = &s[region.clone()];
        if text.contains("//") || text.contains("--") || text.contains("/*") {
            return None;
        }
        Some(region)
    }

    pub fn remove_parameter(&self, s: &str, i: usize) -> Option<String> {
        let region = self.parameter_extent(s, i)?;
        let before = i.checked_sub(1).and_then(|j| self.params[j].separator);
        let sep = if self.params.len() == 1 {
            None
        } else {
            self.params[i].separator
        };
        Some(self.remove_item(s, region, sep, before))
    }
}
