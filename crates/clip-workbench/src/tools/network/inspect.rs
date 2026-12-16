use super::{Duration, Instant, Job, Ui, command, view};
use egui::TextEdit;
use egui_extras::Column;

const HEADERS: [&str; 7] = [
    "Type", "State", "Recv-Q", "Send-Q", "Local", "Peer", "Process",
];
struct Row {
    cells: [String; 7],
    search: String,
}
impl Row {
    fn matches(&self, mode: usize, protocol: usize, needle: &str) -> bool {
        let kind = match protocol {
            1 => self.cells[0] == "tcp",
            2 => self.cells[0] == "udp",
            _ => true,
        };
        let state = match mode {
            1 => matches!(self.cells[1].as_str(), "LISTEN" | "UNCONN"),
            2 => self.cells[1] == "ESTAB",
            _ => true,
        };
        kind && state && self.search.contains(needle)
    }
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
    protocol: usize,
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
            ui.strong("Local sockets");
            ui.add(
                TextEdit::singleline(&mut self.filter)
                    .desired_width(
                        ((ui.available_width() - 740.).clamp(185., 350.))
                            .min((ui.available_width() - 72.).max(80.)),
                    )
                    .hint_text("Address, port, process or PID"),
            );
            view::clear_text(ui, &mut self.filter);
            for (i, name) in ["All", "Listening / bound", "Connected"].iter().enumerate() {
                ui.selectable_value(&mut self.mode, i, *name);
            }
            ui.separator();
            for (i, name) in ["Both", "TCP", "UDP"].iter().enumerate() {
                ui.selectable_value(&mut self.protocol, i, *name);
            }
            ui.separator();
            ui.toggle_value(&mut self.paused, "Pause")
                .on_hover_text("Pause the two-second refresh interval");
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
            ui.ctx().request_repaint();
        }
        if !self.paused
            && self.job.task.is_none()
            && let Some(next) = self.next
        {
            ui.ctx()
                .request_repaint_after(next.saturating_duration_since(Instant::now()));
        }
        let Some(Ok(all)) = &self.job.result else {
            self.job.status(ui);
            return;
        };
        let needle = self.filter.to_lowercase();
        let rows: Vec<_> = all
            .iter()
            .filter(|r| r.matches(self.mode, self.protocol, needle.trim()))
            .collect();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{} of {} sockets", rows.len(), all.len()));
            if ui
                .add_enabled(!rows.is_empty(), egui::Button::new("Copy table"))
                .clicked()
            {
                let rows = std::iter::once(HEADERS.join("\t"))
                    .chain(rows.iter().map(|row| row.cells.join("\t")))
                    .collect::<Vec<_>>();
                ui.ctx().copy_text(rows.join("\n"));
            }
            ui.weak("Click a cell to copy   ·   Process visibility depends on permissions");
        });
        if rows.is_empty() {
            ui.label("No sockets match these filters.");
            return;
        }
        self.table(ui, rows.as_slice());
    }
    fn table(&self, ui: &mut Ui, rows: &[&Row]) {
        let endpoint = ((ui.available_width() - 380.) * 0.32).clamp(147., 340.);
        super::table(
            ui,
            HEADERS,
            [
                Column::initial(55.),
                Column::initial(105.),
                Column::initial(70.),
                Column::initial(70.),
                Column::initial(endpoint),
                Column::initial(endpoint),
                Column::remainder(),
            ],
            rows,
            |row| row.cells.each_ref().map(String::as_str),
        );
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
fn socket_filters_combine_protocol_status_and_search() {
    let r = Row::parse("tcp LISTEN 0 12 [::]:22 [::]:*").unwrap();
    assert!(r.matches(1, 1, ":22"));
    assert!(!r.matches(1, 2, ":22"));
    assert!(!r.matches(2, 1, ":22"));
}
