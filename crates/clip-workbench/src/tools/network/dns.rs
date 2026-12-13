use super::{
    AtomicBool, Job, Result, Ui,
    chart::{BLUE, GREEN},
    resolver,
};
use egui::{ComboBox, RichText, TextEdit};
use egui_extras::{Column, TableBuilder};
use hickory_proto::rr::{Record, RecordType};

const TYPES: [&str; 13] = [
    "A + AAAA", "A", "AAAA", "CNAME", "MX", "NS", "TXT", "SOA", "PTR", "SRV", "CAA", "HTTPS",
    "SVCB",
];
const HEADERS: [&str; 6] = [
    "Name",
    "Type",
    "Class",
    "TTL",
    "Address / value",
    "Nameserver",
];
type Row = [String; 6];
#[derive(Default)]
pub(super) struct Dns {
    name: String,
    kind: usize,
    server: String,
    job: Job<Results>,
}
#[derive(Default)]
struct Results {
    answers: Vec<Row>,
    authorities: Vec<Row>,
    notes: Vec<String>,
}
fn row(record: &Record, server: &str) -> Row {
    [
        record.name.to_string(),
        record.record_type().to_string(),
        record.dns_class.to_string(),
        format!("{}s", record.ttl),
        record.data.to_string(),
        server.into(),
    ]
}
fn lookup(name: &str, kind: &str, server: &str, cancel: &AtomicBool) -> Result<Results> {
    let servers = resolver::servers(server)?;
    let mut results = Results::default();
    for part in kind.split(" + ") {
        let ty = part.parse::<RecordType>().map_err(|e| e.to_string())?;
        let q = resolver::name(name, ty)?;
        match resolver::lookup(q, ty, &servers, cancel) {
            Err(e) => results.notes.push(format!("{part} · {e}")),
            Ok(reply) => {
                let server = reply.server.to_string();
                let msg = reply.message;
                results.notes.push(format!(
                    "{part}  ·  {:?}  ·  {:.2} ms  ·  {}",
                    msg.metadata.response_code,
                    reply.elapsed.as_secs_f32() * 1000.,
                    if reply.tcp { "TCP" } else { "UDP" }
                ));
                results
                    .answers
                    .extend(msg.answers.iter().map(|r| row(r, &server)));
                results
                    .authorities
                    .extend(msg.authorities.iter().map(|r| row(r, &server)));
            }
        }
    }
    Ok(results)
}
impl Dns {
    pub fn show(&mut self, ui: &mut Ui) {
        ui.heading("DNS lookup");
        self.job.poll(ui);
        ui.horizontal_wrapped(|ui| {
            let name = ui.add(
                TextEdit::singleline(&mut self.name)
                    .desired_width(245.)
                    .hint_text("Domain or reverse lookup IP"),
            );
            ComboBox::from_id_salt("dns_type")
                .selected_text(TYPES[self.kind])
                .show_ui(ui, |ui| {
                    for (i, kind) in TYPES.iter().enumerate() {
                        ui.selectable_value(&mut self.kind, i, *kind);
                    }
                });
            let resolver = ui.add(
                TextEdit::singleline(&mut self.server)
                    .hint_text("System resolver")
                    .desired_width(185.),
            );
            if ui.button("Look up").clicked()
                || (name.lost_focus() || resolver.lost_focus())
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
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
        let Some(Ok(results)) = &self.job.result else {
            if self.job.result.is_none() && self.job.task.is_none() {
                ui.weak("Look up both IPv4 and IPv6 addresses, or choose a record type. Leave the resolver blank to use system DNS.");
            }
            return;
        };
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} answers", results.answers.len()));
            if !results.answers.is_empty() && ui.button("Copy table").clicked() {
                let text = std::iter::once(HEADERS.join("\t"))
                    .chain(results.answers.iter().map(|r| r.join("\t")))
                    .collect::<Vec<_>>()
                    .join("\n");
                ui.ctx().copy_text(text);
            }
            for note in &results.notes {
                ui.weak(note);
            }
        });
        if !results.answers.is_empty() {
            records(ui, &results.answers);
        }
        if !results.authorities.is_empty() {
            ui.collapsing("Authority records", |ui| records(ui, &results.authorities));
        }
    }
}
fn records(ui: &mut Ui, rows: &[Row]) {
    let width = ui.available_width();
    TableBuilder::new(ui)
        .striped(true)
        .resizable(true)
        .column(Column::initial(width * 0.20).clip(true))
        .column(Column::initial(72.).clip(true))
        .columns(Column::initial(58.).clip(true), 2)
        .column(Column::remainder().clip(true))
        .column(Column::initial(width * 0.21).clip(true))
        .header(34., |mut header| {
            for title in HEADERS {
                header.col(|ui| {
                    ui.strong(title);
                });
            }
        })
        .body(|body| {
            body.rows(34., rows.len(), |mut line| {
                for (i, text) in rows[line.index()].iter().enumerate() {
                    line.col(|ui| {
                        let content = RichText::new(text).monospace();
                        let label = match i {
                            0 => content.strong().color(GREEN),
                            1 => content.strong().color(BLUE),
                            _ => content,
                        };
                        if ui
                            .add(
                                egui::Label::new(label)
                                    .truncate()
                                    .sense(egui::Sense::click()),
                            )
                            .on_hover_text(format!("{text}\nClick to copy"))
                            .clicked()
                        {
                            ui.ctx().copy_text(text.clone());
                        }
                    });
                }
            })
        });
}
