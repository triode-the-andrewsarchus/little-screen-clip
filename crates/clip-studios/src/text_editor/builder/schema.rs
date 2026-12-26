//! Table and network cards. Each insertion uses an explicit block boundary.
use super::*;
use regex::Regex;

struct Group {
    name: String,
    fields: Vec<String>,
    at: usize,
}
pub(super) struct Schema {
    format: Format,
    groups: Vec<Group>,
    at: usize,
    name: String,
    member: String,
    kind: &'static str,
    from: Option<(usize, usize)>,
}
impl Schema {
    pub fn parse(format: Format, s: &str) -> Result<Self, String> {
        let groups = Self::read_groups(format, s)?;
        if groups.len() > 64 || groups.iter().any(|g| g.fields.len() > 128) {
            return Err("Schema exceeds the card limit.".into());
        }

        let network = format == Format::Nwdiag;
        let at = if network {
            s.rfind('}').ok_or("Missing network block")?
        } else {
            s.len()
        };
        Ok(Self {
            format,
            groups,
            at,
            name: String::new(),
            member: String::new(),
            kind: "int",
            from: None,
        })
    }
    fn read_groups(format: Format, s: &str) -> Result<Vec<Group>, String> {
        let mut groups: Vec<Group> = vec![];
        let erd = format == Format::Erd;

        let (header, field) = match format {
            Format::Dbml => (r"(?i)^table\s+(\w+)\s*\{$", r"^(\w+)\s+\w+"),
            Format::Nwdiag => (r"^network\s+(\w+)\s*\{$", r"^(\w+)\s*(?:\[.*\])?;$"),
            _ => (r"^\[(\w+)\]", r"^[*+]?([\w]+)(?:\s*\{.*\})?$"),
        };
        let open = Regex::new(header).unwrap();
        let column = Regex::new(field).unwrap();
        let mut current: Option<Group> = None;
        for (line, _, range) in statements(s) {
            let (start, offset) = (range.start, range.end);
            if !erd && current.is_some() && line.ends_with('{') {
                return Err("Nested blocks need Source editing.".into());
            }
            if let Some(capture) = open.captures(line) {
                if let Some(group) = current.take() {
                    groups.push(group);
                }
                current = Some(Group {
                    name: capture[1].into(),
                    fields: vec![],
                    at: offset,
                });
            } else if let Some(g) = current.as_mut() {
                if !erd && line == "}" {
                    g.at = start;
                    groups.push(current.take().unwrap());
                } else if let Some(capture) = column.captures(line) {
                    g.at = offset;
                    g.fields.push(capture[1].into());
                }
            }
        }
        if let Some(g) = current {
            if !erd {
                return Err("Unclosed block".into());
            }
            groups.push(g);
        }
        Ok(groups)
    }
    fn add(&self, s: &str) -> String {
        let name = &self.name;
        let nl = newline(s);
        let group = match self.format {
            Format::Dbml => format!("Table {name} {{{nl}  id int [pk]{nl}}}"),
            Format::Nwdiag => format!("  network {name} {{{nl}    {name}_gateway;{nl}  }}"),
            _ => format!("[{name}]{nl}*id"),
        };
        insert(s, self.at, &group)
    }
    fn add_member(&self, s: &str, i: usize, name: &str) -> String {
        let kind = self.kind;
        let field = match self.format {
            Format::Dbml => format!("  {name} {kind}"),
            Format::Nwdiag => format!("    {name};"),
            _ => format!("{name} {{label: \"{kind}\"}}"),
        };
        insert(s, self.groups[i].at, &field)
    }
    fn connect(&self, s: &str, (a, b): (usize, usize), (i, j): (usize, usize)) -> String {
        let source = &self.groups[a];
        let dest = &self.groups[i];
        let relation = match self.format {
            Format::Dbml => format!(
                "Ref: {}.{} > {}.{}",
                source.name, source.fields[b], dest.name, dest.fields[j]
            ),
            Format::Erd => format!("{} *--1 {}", source.name, dest.name),
            _ => return self.add_member(s, i, &source.fields[b]),
        };
        insert(s, self.at, &relation)
    }
    pub fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let mut edit = None;
        let network = self.format == Format::Nwdiag;
        ui.horizontal_wrapped(|ui| {
            field(
                ui,
                &mut self.name,
                if network {
                    "Network name"
                } else {
                    "Table name"
                },
                160.,
            );
            if action(
                ui,
                p,
                if network { "Add network" } else { "Add table" },
                self.groups.len() < 64
                    && simple_identifier(&self.name)
                    && !self.groups.iter().any(|g| g.name == self.name),
            ) {
                edit = Some(self.add(s));
            }
        });
        ui.horizontal_wrapped(|ui| {
            field(
                ui,
                &mut self.member,
                if network { "Host name" } else { "Field name" },
                160.,
            );
            if !network {
                for k in ["int", "varchar", "boolean", "timestamp"] {
                    ui.selectable_value(&mut self.kind, k, k);
                }
            }
        });
        ui.separator();
        ui.small(match self.format {
            Format::Dbml => "Select a foreign key, then the field it references.",
            Format::Nwdiag => "Select a host, then another network to share the host.",
            _ => "Select two table names to create a many-to-one relationship.",
        });
        self.cards(ui, s, p).or(edit)
    }
    fn cards(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let network = self.format == Format::Nwdiag;
        let mut edit = None;
        let mut click = None;
        ui.horizontal_wrapped(|ui| {
            for (i, g) in self.groups.iter().enumerate() {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(158.);
                        if let Some(row) = self.group_rows(ui, i, g) {
                            click = Some((i, row));
                        }
                        if action(
                            ui,
                            p,
                            if network { "+ Host" } else { "+ Field" },
                            g.fields.len() < 128
                                && simple_identifier(&self.member)
                                && !g.fields.contains(&self.member),
                        ) {
                            edit = Some(self.add_member(s, i, &self.member));
                        }
                    });
                });
            }
        });
        click.and_then(|to| self.pick(s, to)).or(edit)
    }
    fn group_rows(&self, ui: &mut Ui, i: usize, g: &Group) -> Option<usize> {
        let active = self.from.is_some_and(|(a, _)| a == i);
        let title = egui::RichText::new(&g.name).strong();
        let header_target =
            self.format == Format::Erd || (self.format == Format::Nwdiag && self.from.is_some());
        let mut selected = if header_target {
            ui.selectable_label(active, title).clicked().then_some(0)
        } else {
            ui.label(title);
            None
        };
        ui.separator();
        for (j, field) in g.fields.iter().enumerate() {
            if ui
                .selectable_label(self.from == Some((i, j)), field)
                .clicked()
            {
                selected = Some(j);
            }
        }
        selected
    }
    fn pick(&mut self, s: &str, to: (usize, usize)) -> Option<String> {
        let Some(from) = self.from.take() else {
            self.from = Some(to);
            return None;
        };
        if from.0 == to.0 {
            return None;
        }
        if self.format == Format::Nwdiag
            && self.groups[to.0]
                .fields
                .contains(&self.groups[from.0].fields[from.1])
        {
            return None;
        }
        Some(self.connect(s, from, to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_table_never_steals_the_parent_insertion_point() {
        assert!(Schema::parse(Format::Dbml, "Table one {\n  Table two {\n  }\n}").is_err());
    }
    #[test]
    fn cards_insert_inside_the_right_scope() {
        for (f, s) in [
            (
                Format::Dbml,
                include_str!("../../../../../docs/examples/diagrams/schema.dbml"),
            ),
            (
                Format::Erd,
                include_str!("../../../../../docs/examples/diagrams/people.er"),
            ),
            (
                Format::Nwdiag,
                include_str!("../../../../../docs/examples/diagrams/service.nwdiag"),
            ),
        ] {
            let mut cards = Schema::parse(f, s).unwrap();
            assert_eq!(cards.groups.len(), 2);
            cards.name = "Extra".into();
            let added = cards.add(s);
            let cards = Schema::parse(f, &added).unwrap();
            let added = cards.add_member(&added, 2, "owner");
            let cards = Schema::parse(f, &added).unwrap();
            assert_eq!(cards.groups[2].fields[1], "owner");
            super::super::tests::render(f, &cards.connect(&added, (2, 1), (0, 0)));
        }
    }
}
