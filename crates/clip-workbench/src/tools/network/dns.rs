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
    submitted: String,
}
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Results {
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
pub(super) fn lookup(name: &str, kind: &str, server: &str, cancel: &AtomicBool) -> Result<Results> {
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
    pub(super) fn leave(&mut self) {
        self.job.cancel();
    }
    pub fn show(&mut self, ui: &mut Ui) {
        self.job.poll(ui);
        self.query_form(ui);
        self.job.status(ui);
        let Some(Ok(results)) = &self.job.result else {
            if self.job.result.is_none() && self.job.task.is_none() {
                self.choices(ui);
            }
            return;
        };
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            ui.strong(&self.submitted);
            ui.label(format!("{} answers", results.answers.len()));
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
// Standard address lookup interprets a literal address as a reverse query.
fn effective_kind(index: usize, name: &str) -> usize {
    if index == 0 && name.parse::<std::net::IpAddr>().is_ok() {
        TYPES.iter().position(|k| *k == "PTR").unwrap_or(0)
    } else {
        index
    }
}
impl Dns {
    fn query_form(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("DNS lookup");
            let name = ui.add(
                TextEdit::singleline(&mut self.name)
                    .desired_width((ui.available_width() * 0.37).clamp(220., 510.))
                    .hint_text(if TYPES[self.kind] == "PTR" {
                        "IPv4 or IPv6 address"
                    } else {
                        "Domain name or IP address"
                    }),
            );
            ComboBox::from_id_salt("dns_type")
                .selected_text(TYPES[self.kind])
                .width(120.)
                .show_ui(ui, |ui| {
                    for (i, kind) in TYPES.iter().enumerate() {
                        ui.selectable_value(&mut self.kind, i, *kind);
                    }
                });
            ui.label("Resolver");
            let resolver = ui
                .add(
                    TextEdit::singleline(&mut self.server)
                        .hint_text("System DNS")
                        .desired_width(195.),
                )
                .on_hover_text("Override with an IPv4 or IPv6 address");
            let ready = !self.name.trim().is_empty();
            let enter = (name.lost_focus() || resolver.lost_focus())
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui
                .add_enabled(ready, egui::Button::new("Look up"))
                .clicked()
                || ready && enter
            {
                let name = self.name.trim().to_owned();
                let kind = TYPES[effective_kind(self.kind, &name)];
                let server = self.server.trim().to_owned();
                self.submitted = format!("{name}   ·   {kind}");
                self.job.result = None;
                self.job.start(move |c| {
                    super::web::probe(super::web::Probe::Dns(name, kind.into(), server), c)
                });
                ui.ctx().request_repaint();
            }
        });
    }
    fn choices(&mut self, ui: &mut Ui) {
        ui.add_space(10.);
        ui.label("Choose a record type, then press Enter to query. A + AAAA switches to PTR for an IP address.");
        ui.add_space(16.);
        const GROUPS: [(&str, &[(usize, &str)]); 3] = [
            (
                "Addresses",
                &[
                    (0, "IPv4 and IPv6"),
                    (1, "IPv4 only"),
                    (2, "IPv6 only"),
                    (8, "Reverse lookup"),
                    (3, "Canonical name"),
                ],
            ),
            (
                "Domain records",
                &[
                    (4, "Mail exchangers"),
                    (5, "Name servers"),
                    (6, "Text and verification"),
                    (7, "Zone authority"),
                ],
            ),
            (
                "Services and security",
                &[
                    (9, "Service location"),
                    (10, "Certificate authorities"),
                    (11, "HTTPS endpoints"),
                    (12, "Service binding"),
                ],
            ),
        ];
        ui.columns(3, |cols| {
            for (ui, (title, choices)) in cols.iter_mut().zip(GROUPS) {
                ui.strong(title);
                ui.separator();
                for &(index, desc) in choices {
                    let label = format!("{:<9} {desc:<24}", TYPES[index]);
                    if ui
                        .add_sized(
                            [ui.available_width(), 36.],
                            egui::Button::selectable(
                                index == self.kind,
                                RichText::new(label).monospace(),
                            ),
                        )
                        .clicked()
                    {
                        self.kind = index;
                    }
                }
            }
        });
    }
}
#[test]
fn literal_address_uses_ptr_only_for_default_query() {
    for addr in ["192.0.2.1", "2001:db8::1"] {
        assert_eq!(TYPES[effective_kind(0, addr)], "PTR");
    }
    assert_eq!(effective_kind(0, "example.org"), 0);
    assert_eq!(effective_kind(6, "192.0.2.1"), 6);
}
fn records(ui: &mut Ui, rows: &[Row]) {
    let width = ui.available_width();
    TableBuilder::new(ui)
        .striped(true)
        .resizable(true)
        .auto_shrink([false, true])
        .min_scrolled_height(0.)
        .max_scroll_height((38. * rows.len() as f32).min(405.))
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
                            0 => content
                                .strong()
                                .color(crate::tools::view::trace_color(ui, GREEN)),
                            1 => content
                                .strong()
                                .color(crate::tools::view::trace_color(ui, BLUE)),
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
