use super::{Duration, Instant, Job, Ui, command};
use egui::{ComboBox, TextEdit};
use egui_extras::{Column, TableBuilder};

struct Row {
    cells: [String; 7],
    search: String,
}
impl Row {
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split_whitespace();
        let mut cells = std::array::from_fn(|_| String::new());
        for cell in &mut cells[..6] {
            *cell = fields.next()?.into();
        }
        cells[6] = fields
            .collect::<Vec<_>>()
            .join(" ")
            .trim_start_matches("users:")
            .replace(['(', ')', '"'], "");
        let search = cells.join(" ").to_lowercase();
        Some(Self { cells, search })
    }
}

#[derive(Default)]
pub(super) struct Connections {
    job: Job<Vec<Row>>,
    filter: String,
    mode: usize,
    paused: bool,
    next: Option<Instant>,
}
impl Connections {
    pub fn suspend(&mut self) {
        self.job.task = None;
        self.next = None;
    }
    pub fn show(&mut self, ui: &mut Ui) {
        self.job.poll(ui);
        ui.horizontal_wrapped(|ui| {
            ui.heading("Local sockets");
            ui.add(
                TextEdit::singleline(&mut self.filter)
                    .desired_width(210.)
                    .hint_text("Address, port, process or PID"),
            );
            for (i, name) in ["All", "Listening / bound", "Connected", "TCP", "UDP"]
                .iter()
                .enumerate()
            {
                ui.selectable_value(&mut self.mode, i, *name);
            }
            ui.toggle_value(&mut self.paused, "Pause");
            if ui.button("Refresh").clicked() {
                self.next = None;
            }
        });
        if self.job.task.is_none()
            && self
                .next
                .is_none_or(|t| !self.paused && t <= Instant::now())
        {
            self.job.start(|c| {
                Ok(command("ss", &["-H", "-n", "-a", "-t", "-u", "-p"], 4, c)?
                    .lines()
                    .filter_map(Row::parse)
                    .collect())
            });
            self.next = Some(Instant::now() + Duration::from_secs(2));
        }
        if !self.paused {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        self.job.status(ui);
        let Some(Ok(all)) = &self.job.result else {
            return;
        };
        let needle = self.filter.to_lowercase();
        let rows: Vec<_> = all
            .iter()
            .filter(|r| {
                let mode = match self.mode {
                    1 => matches!(r.cells[1].as_str(), "LISTEN" | "UNCONN"),
                    2 => r.cells[1] == "ESTAB",
                    3 => r.cells[0] == "tcp",
                    4 => r.cells[0] == "udp",
                    _ => true,
                };
                mode && r.search.contains(&needle)
            })
            .collect();
        ui.weak(format!(
            "{} of {} sockets · process details depend on permissions · click a cell to copy",
            rows.len(),
            all.len()
        ));
        let height = (ui.clip_rect().bottom() - ui.cursor().top()).max(160.);
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .max_scroll_height(height)
            .column(Column::initial(55.))
            .column(Column::initial(87.))
            .columns(Column::initial(70.), 2)
            .columns(Column::initial(170.).clip(true), 2)
            .column(Column::remainder().clip(true))
            .header(26., |mut header| {
                for title in [
                    "Type", "State", "Recv-Q", "Send-Q", "Local", "Peer", "Process",
                ] {
                    header.col(|ui| {
                        ui.strong(title);
                    });
                }
            })
            .body(|body| {
                body.rows(25., rows.len(), |mut row| {
                    let record = rows[row.index()];
                    for text in &record.cells {
                        row.col(|ui| {
                            let text = if text.is_empty() { "—" } else { text };
                            if ui
                                .add(
                                    egui::Label::new(text)
                                        .truncate()
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_text(text)
                                .clicked()
                            {
                                ui.ctx().copy_text(text.to_owned());
                            }
                        });
                    }
                })
            });
    }
}

#[derive(Default)]
pub(super) struct Dns {
    name: String,
    kind: usize,
    server: String,
    job: Job<String>,
}
const TYPES: [&str; 10] = [
    "A", "AAAA", "CNAME", "MX", "NS", "TXT", "SOA", "PTR", "SRV", "CAA",
];
fn lookup(
    name: &str,
    kind: &str,
    server: &str,
    cancel: &super::AtomicBool,
) -> super::Result<String> {
    let mut args = vec![
        "-r",
        "+time=2",
        "+tries=1",
        "+noall",
        "+comments",
        "+answer",
        "+authority",
        "+stats",
    ];
    let resolver = format!("@{server}");
    if !server.is_empty() {
        server
            .parse::<std::net::IpAddr>()
            .map_err(|_| "Enter the resolver's IP address")?;
        args.push(&resolver);
    }
    if kind == "PTR" {
        name.parse::<std::net::IpAddr>()
            .map_err(|_| "PTR needs an IP address")?;
        args.extend(["-x", name]);
    } else {
        if name.is_empty()
            || name.len() > 254
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        {
            return Err("Enter a DNS name, using punycode for international domains".into());
        }
        args.extend(["-t", kind, "-q", name]);
    }
    command("dig", &args, 6, cancel)
}

impl Dns {
    pub fn show(&mut self, ui: &mut Ui) {
        ui.heading("DNS lookup");
        self.job.poll(ui);
        ui.horizontal_wrapped(|ui| {
            let field = ui.add(
                TextEdit::singleline(&mut self.name)
                    .desired_width(255.)
                    .hint_text("Domain or reverse lookup IP"),
            );
            ComboBox::from_id_salt("dns_type")
                .selected_text(TYPES[self.kind])
                .show_ui(ui, |ui| {
                    for (i, kind) in TYPES.iter().enumerate() {
                        ui.selectable_value(&mut self.kind, i, *kind);
                    }
                });
            ui.add(
                TextEdit::singleline(&mut self.server)
                    .hint_text("System resolver")
                    .desired_width(190.),
            );
            if ui.button("Look up").clicked()
                || field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                let (name, kind, server) = (
                    self.name.trim().to_owned(),
                    TYPES[self.kind],
                    self.server.trim().to_owned(),
                );
                self.job.result = None;
                self.job.start(move |c| lookup(&name, kind, &server, c));
            }
        });
        self.job.status(ui);
        if let Some(Ok(text)) = &self.job.result {
            if ui.button("Copy response").clicked() {
                ui.ctx().copy_text(text.clone());
            }
            ui.separator();
            ui.monospace(text);
        } else {
            ui.weak("Uses dig. Leave the server field blank to use the machine’s resolver. Answers include TTL, class, type and value.");
        }
    }
}
#[test]
fn socket_rows_keep_ipv6_and_optional_ownership() {
    let r = Row::parse("tcp LISTEN 0 12 [::]:22 [::]:*").unwrap();
    assert_eq!(r.cells[4], "[::]:22");
    assert!(r.cells[6].is_empty());
    assert!(
        Row::parse("udp UNCONN 0 0 *:1 *:* users:((\"my app\",pid=32,fd=4))")
            .unwrap()
            .search
            .contains("my app,pid=32")
    );
}

#[test]
fn malformed_dns_queries_are_rejected_before_launch() {
    let cancel = super::AtomicBool::new(false);
    for (name, kind, server) in [
        ("-f /tmp/file", "A", ""),
        ("example.org", "PTR", ""),
        ("example.org", "TXT", "-v"),
    ] {
        assert!(lookup(name, kind, server, &cancel).is_err());
    }
}
