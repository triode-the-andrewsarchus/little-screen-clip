//! Simple ANSI Verilog and VHDL ports. Preserve types, comments and bus widths.
use super::*;
use regex::Regex;

struct Port {
    name: String,
    dir: usize,
    span: Range<usize>,
}
pub(super) struct Ports {
    ports: Vec<Port>,
    vhdl: bool,
    at: usize,
    name: String,
    direction: usize,
    width: usize,
}
const DIRS: [&str; 3] = ["Input", "Output", "Bidirectional"];
impl Ports {
    pub fn parse(s: &str) -> Result<Self, String> {
        let vhdl = Regex::new(r"(?i)\bport\s*\(").unwrap().find(s);
        let start = if let Some(m) = vhdl {
            m.end()
        } else {
            Regex::new(r"\bmodule\s+\w+\s*(?:#\s*\([^;]*?\)\s*)?\(")
                .unwrap()
                .find(s)
                .ok_or("Use a module with inline port declarations.")?
                .end()
        };
        let vhdl = vhdl.is_some();
        let tail = &s[start..];
        let end = Regex::new(r"(?m)^\s*\)\s*;")
            .unwrap()
            .find(tail)
            .map(|m| m.start())
            .or_else(|| tail.find(");"))
            .ok_or("No end to the port list")?;
        let body = tail[..end].trim_end();
        let pattern = if vhdl {
            r"(?i)^([\w, ]+)\s*:\s*(inout|in|out)\s+"
        } else {
            r"^(input|output|inout)\s+(?:(?:wire|reg|logic|signed)\s+)*(?:\[[^\]]+\]\s*)?(\w+)\s*,?$"
        };
        let re = Regex::new(pattern).unwrap();
        let mut ports = vec![];
        let mut at = start;
        let mut insertion = start;
        for raw in body.split_inclusive('\n') {
            let line = raw.trim();
            let offset = at + raw.len() - raw.trim_start().len();
            at += raw.len();
            if line.starts_with("//") || line.starts_with("--") || line.is_empty() {
                continue;
            }
            insertion = offset + line.len();
            let cap = re
                .captures(line)
                .ok_or("Use one port declaration per line without trailing comments.")?;
            let keyword = cap.get(if vhdl { 2 } else { 1 }).unwrap();
            let dir = match keyword.as_str().to_ascii_lowercase().as_str() {
                "input" | "in" => 0,
                "output" | "out" => 1,
                _ => 2,
            };
            ports.push(Port {
                name: cap[if vhdl { 1 } else { 2 }].trim().into(),
                dir,
                span: offset + keyword.start()..offset + keyword.end(),
            });
        }
        if ports.len() > 128 {
            return Err("The port panel supports up to 128 rows.".into());
        }
        Ok(Self {
            ports,
            vhdl,
            at: insertion,
            name: String::new(),
            direction: 0,
            width: 1,
        })
    }
    fn keyword(&self, i: usize) -> &'static str {
        if self.vhdl {
            ["in", "out", "inout"][i]
        } else {
            ["input", "output", "inout"][i]
        }
    }
    fn add(&self, s: &str) -> String {
        let dir = self.keyword(self.direction);
        let n = self.width - 1;
        let name = &self.name;
        let decl = match (self.vhdl, n) {
            (true, 0) => format!("{name} : {dir} std_logic"),
            (true, _) => format!("{name} : {dir} std_logic_vector({n} downto 0)"),
            (false, 0) => format!("{dir} wire {name}"),
            (false, _) => format!("{dir} wire [{n}:0] {name}"),
        };
        let sep = if self.ports.is_empty() || s[..self.at].ends_with([',', ';']) {
            ""
        } else if self.vhdl {
            ";"
        } else {
            ","
        };
        replace(s, self.at..self.at, &format!("{sep}{}  {decl}", newline(s)))
    }
    fn composer(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.name, "Port name", 120.);
            ui.add(
                egui::DragValue::new(&mut self.width)
                    .range(1..=256)
                    .suffix(" bits"),
            );
            for (i, label) in DIRS.iter().enumerate() {
                ui.selectable_value(&mut self.direction, i, *label);
            }
            let valid = self.ports.len() < 128
                && simple_identifier(&self.name)
                && !self
                    .ports
                    .iter()
                    .flat_map(|v| v.name.split(','))
                    .any(|n| n.trim().eq_ignore_ascii_case(&self.name));
            if action(ui, p, "Add port", valid) {
                edit = Some(self.add(s));
            }
        });
        edit
    }
    pub fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let mut edit = self.composer(ui, s, p);
        ui.separator();
        ui.small("Select a direction to move a port. Review the implementation in Source after changing its interface.");
        egui::Grid::new("port_directions")
            .striped(true)
            .spacing([18., 6.])
            .show(ui, |ui| {
                for port in &self.ports {
                    ui.monospace(&port.name);
                    let reg = !self.vhdl && s[port.span.end..].trim_start().starts_with("reg ");
                    for (i, label) in DIRS.iter().enumerate() {
                        if ui
                            .add_enabled(
                                !reg || i == 1,
                                egui::Button::selectable(port.dir == i, *label),
                            )
                            .clicked()
                        {
                            edit = Some(replace(s, port.span.clone(), self.keyword(i)));
                        }
                    }
                    ui.end_row();
                }
            });
        edit
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn append_before_trailing_comments_and_reuse_existing_separator() {
        for comma in ["", ","] {
            let s = format!("module example(\n  input wire clk{comma}\n  // reserved\n);");
            let mut ports = Ports::parse(&s).unwrap();
            ports.name = "aux".into();
            assert_eq!(
                ports.add(&s),
                "module example(\n  input wire clk,\n  input wire aux\n  // reserved\n);"
            );
        }
    }

    #[test]
    fn preserves_parameterized_buses_and_groups() {
        for src in [
            include_str!("../../../../../docs/examples/diagrams/module.symbolator.v"),
            include_str!("../../../../../docs/examples/diagrams/entity.symbolator.vhdl"),
            include_str!("../../../../../docs/examples/diagrams/component.symbolator.vhdl"),
        ] {
            let mut ports = Ports::parse(src).unwrap();
            ports.name = "aux".into();
            ports.width = 8;
            let edit = ports.add(src);
            assert_eq!(
                Ports::parse(&edit).unwrap().ports.len(),
                ports.ports.len() + 1
            );
            super::super::tests::render(Format::Symbolator, &edit);
        }
    }
}
