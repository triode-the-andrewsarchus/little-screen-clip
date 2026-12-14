use super::*;
pub(super) struct Units {
    name: String,
    desc: String,
    cmd: String,
    calendar: String,
    persistent: bool,
    delay: u32,
    preview: Cache<String, String>,
}
impl Default for Units {
    fn default() -> Self {
        Self {
            name: "daily-report".into(),
            desc: "Generate daily report".into(),
            cmd: "/usr/bin/echo Report".into(),
            calendar: "Mon..Fri *-*-* 09:00:00".into(),
            persistent: true,
            delay: 0,
            preview: Default::default(),
        }
    }
}
fn schedule(s: String, cancel: &AtomicBool) -> Result<String> {
    let out = little_clip_core::CommandRequest::new("systemd-analyze")
        .args(["calendar", "--iterations=4", "--", &s])
        .env("LC_ALL", "C")
        .max_output_bytes(8192)
        .timeout(std::time::Duration::from_secs(3))
        .die_with_parent()
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(out.stdout_lossy())
    } else {
        Err(out.stderr_lossy())
    }
}
impl Units {
    fn render(&self) -> Result<(String, String)> {
        if self.name.is_empty()
            || !self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return Err("Use a unit name containing letters, digits, - or _".into());
        }
        if !self.cmd.starts_with('/') || self.calendar.trim().is_empty() {
            return Err("Enter an absolute program path and a schedule".into());
        }
        if [&self.cmd, &self.desc, &self.calendar]
            .iter()
            .any(|v| v.contains(['\n', '\r']) || v.trim_end().ends_with('\\'))
        {
            return Err("Each field must fit on one line".into());
        }
        Ok((
            format!(
                "[Unit]\nDescription={}\n\n[Service]\nType=oneshot\nExecStart={}\n",
                self.desc, self.cmd
            ),
            format!(
                "[Unit]\nDescription=Schedule {}\n\n[Timer]\nOnCalendar={}\nPersistent={}\nRandomizedDelaySec={}s\nUnit={}.service\n\n[Install]\nWantedBy=timers.target\n",
                self.desc, self.calendar, self.persistent, self.delay, self.name
            ),
        ))
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.columns(2, |cols| {
            let [l, r] = cols else {
                return;
            };
            l.heading("User service");
            for (label, text) in [
                ("Name", &mut self.name),
                ("Description", &mut self.desc),
                ("ExecStart · program and arguments", &mut self.cmd),
                ("OnCalendar", &mut self.calendar),
            ] {
                l.label(label);
                l.add(TextEdit::singleline(text).desired_width(f32::INFINITY));
            }
            l.horizontal_wrapped(|ui| {
                for (label, text) in [
                    ("Hourly", "hourly"),
                    ("Daily", "daily"),
                    ("Weekdays", "Mon..Fri 09:00"),
                    ("Monthly", "monthly"),
                ] {
                    if ui.button(label).clicked() {
                        self.calendar = text.into();
                    }
                }
            });
            l.checkbox(&mut self.persistent, "Catch up after downtime");
            l.horizontal(|ui| {
                ui.label("Random delay");
                ui.add(
                    egui::DragValue::new(&mut self.delay)
                        .suffix(" s")
                        .range(0..=86400),
                );
            });
            if let Some(text) = self.preview.get(l, false, self.calendar.clone(), schedule) {
                ScrollArea::vertical().show(l, |ui| {
                    ui.monospace(text);
                });
            }
            match self.render() {
                Ok((service, timer)) => {
                    for (ext, body) in [("service", service), ("timer", timer)] {
                        r.horizontal(|ui| {
                            ui.strong(format!("{}.{ext}", self.name));
                            if ui.button("Copy").clicked() {
                                ui.ctx().copy_text(body.clone());
                            }
                        });
                        r.monospace(body);
                        r.separator();
                    }
                }
                Err(e) => {
                    r.colored_label(r.visuals().error_fg_color, e);
                }
            }
        });
    }
}
#[test]
fn valid_user_pair() {
    let mut s = Units::default();
    assert!(s.render().unwrap().1.contains("Unit=daily-report.service"));
    s.name = "../bad".into();
    assert!(s.render().is_err());
}
