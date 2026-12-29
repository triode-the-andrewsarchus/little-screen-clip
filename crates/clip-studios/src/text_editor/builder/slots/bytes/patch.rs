//! Only alter literal arguments. Extra style keys, commas, inline comments
//! and formatting functions stay in the authored text.
use super::*;

fn quoted(name: &str) -> String {
    let escaped = name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    serde_json::to_string(&escaped).unwrap()
}

impl Cell {
    pub fn encode(&self, s: &str, text: &str) -> Change<String> {
        let raw = &s[self.value.clone()];
        if self.numeric {
            let n = u64::from_str_radix(text.trim().trim_start_matches("0x"), 16)
                .map_err(|_| "Enter a hexadecimal value.")?;
            if raw.starts_with("0x") || raw.starts_with("0X") {
                let width = raw.len() - 2;
                return Ok(
                    if raw.starts_with("0X") || raw.contains(['A', 'B', 'C', 'D', 'E', 'F']) {
                        format!("{}{:0width$X}", &raw[..2], n)
                    } else {
                        format!("0x{n:0width$x}")
                    },
                );
            }
            return Ok(n.to_string());
        }
        let prefix = if raw.is_empty() { " " } else { "" };
        Ok(format!("{prefix}{}", quoted(text)))
    }
}

impl Attrs {
    fn extend(&self, s: &str, edits: &mut Vec<Patch>, end: usize, keys: Vec<String>) {
        if keys.is_empty() {
            return;
        }
        let body = keys.join(" ");
        let Some(r) = &self.spec else {
            edits.push((end..end, format!(" {{{body}}}")));
            return;
        };
        let at = r.end - 1;
        match &s[r.start..r.start + 1] {
            "{" => edits.push((at..at, format!(" {body}"))),
            "[" => edits.push((at..at, format!(" {{{body}}}"))),
            _ => edits.push((r.clone(), format!("[{} {{{body}}}]", &s[r.clone()]))),
        }
    }
}

impl Item {
    pub(in super::super) fn patch_field(
        &self,
        s: &str,
        place: Place,
        props: Option<(&Form, usize)>,
        edits: &mut Vec<Patch>,
    ) -> Change<()> {
        let field = self.field().unwrap();
        let mut extra = vec![];
        if place.size != self.place.size {
            if let Some(span) = &field.attrs.span {
                edits.push((span.clone(), place.size.to_string()));
            } else {
                extra.push(format!(":span {}", place.size))
            }
        }
        let mut label = None;
        if let Some((form, offset)) = props {
            let cell = &field.cells[offset];
            if form.name != cell.label {
                let encoded = cell.encode(s, &form.name)?;
                label = Some((cell.value.clone(), encoded));
            }
            if form.fill != self.fill {
                // An omitted gap label needs an explicit placeholder before
                // an attribute map. Otherwise the map becomes the label.
                if cell.value.is_empty() && label.is_none() {
                    label = Some((cell.value.clone(), " nil".into()));
                }
                let fill = quoted(&form.fill);
                if let Some(r) = &field.attrs.fill {
                    edits.push((r.clone(), fill))
                } else {
                    extra.push(format!(":fill {fill}"))
                }
            }
        }
        field.attrs.extend(s, edits, self.span.end - 1, extra);
        edits.extend(label);
        Ok(())
    }
}

impl Book {
    pub(in super::super) fn insert_field(&self, s: &str, stream: &Stream, form: &Form) -> Draft {
        let index = self
            .items
            .iter()
            .position(|item| item.place.first == form.place.first);
        let at = index.map_or(stream.insert, |i| self.items[i].span.start);
        let mut props = vec![];
        if form.place.size > 1 {
            props.push(format!(":span {}", form.place.size))
        }
        if !form.fill.is_empty() {
            props.push(format!(":fill {}", quoted(&form.fill)))
        }
        let opts = if props.is_empty() {
            String::new()
        } else {
            format!(" {{{}}}", props.join(" "))
        };
        let body = format!("(draw-box {}{opts})", quoted(form.name.trim()));
        let pos = index.unwrap_or(self.items.len());
        Ok((insert(s, at, &body), Some(Target::Item(pos, 0))))
    }
    pub(in super::super) fn add_run(&self, s: &str, stream: &Stream, gap: bool) -> Draft {
        let body = if gap {
            "(draw-gap \"Payload\")"
        } else {
            "(draw-related-boxes [0x00 0x00 0x00 0x00])"
        };
        let idx = self.items.len();
        Ok((insert(s, stream.insert, body), Some(Target::Item(idx, 0))))
    }
    pub(in super::super) fn swap_calls(&self, s: &str, a: usize, b: usize) -> Draft {
        let (lo, hi) = (a.min(b), a.max(b));
        let result = swap(
            s,
            [self.items[lo].span.clone(), self.items[hi].span.clone()],
        );
        Ok((result, Some(Target::Item(b, 0))))
    }
    pub(in super::super) fn swap_bytes(&self, s: &str, i: usize, a: usize, b: usize) -> Draft {
        let cells = &self.items[i].field().unwrap().cells;
        let result = swap(
            s,
            [cells[a.min(b)].token.clone(), cells[a.max(b)].token.clone()],
        );
        Ok((result, Some(Target::Item(i, b))))
    }
}
