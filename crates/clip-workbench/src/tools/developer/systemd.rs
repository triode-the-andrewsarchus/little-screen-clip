use super::*;
use crate::tools::view::number_size;
pub(super) struct Units {
    name: String,
    desc: String,
    cmd: String,
    calendar: String,
    persistent: bool,
    delay: u32,
    preview: Cache<String, Schedule>,
    utc: bool,
    timer: bool,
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
            timer: true,
            utc: false,
        }
    }
}
enum Schedule {
    Runs(Vec<Run>),
    Invalid,
    Unavailable,
}
struct Run {
    local: String,
    utc: Option<String>,
    relative: Option<String>,
}
fn elapses(text: &str) -> Vec<Run> {
    let mut runs = Vec::<Run>::new();
    for (key, value) in text.lines().filter_map(|line| line.trim().split_once(':')) {
        let value = value.trim();
        if key == "Next elapse" || key.starts_with("Iteration #") {
            runs.push(Run {
                local: value.into(),
                utc: None,
                relative: None,
            });
        } else if let Some(run) = runs.last_mut() {
            match key {
                "(in UTC)" => run.utc = Some(value.into()),
                "From now" => run.relative = Some(value.into()),
                _ => {}
            }
        }
    }
    runs
}

fn schedule(s: String, cancel: &AtomicBool) -> Result<Schedule> {
    let Ok(out) = little_clip_core::CommandRequest::new("systemd-analyze")
        .args(["calendar", "--iterations=4", "--", &s])
        .env("LC_ALL", "C")
        .max_output_bytes(8192)
        .timeout(std::time::Duration::from_secs(3))
        .die_with_parent()
        .run_cancellable(cancel)
    else {
        return Ok(Schedule::Unavailable);
    };
    if !out.status.success() {
        return Ok(Schedule::Invalid);
    }
    let runs = elapses(&out.stdout_lossy());
    Ok(if runs.is_empty() {
        Schedule::Unavailable
    } else {
        Schedule::Runs(runs)
    })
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
        if !self.cmd.starts_with('/') {
            return Err("Start ExecStart with the full path to the program".into());
        }
        if self.calendar.trim().is_empty() {
            return Err("Choose a schedule or enter an OnCalendar expression".into());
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
    fn settings(&mut self, ui: &mut Ui) {
        panel(ui, |ui| {
            for (label, text) in [
                ("Unit name", &mut self.name),
                ("Description", &mut self.desc),
                ("ExecStart", &mut self.cmd),
            ] {
                input(ui, label, text);
            }
        });
        ui.add_space(6.);
        panel(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (label, text) in [
                    ("Hourly", "hourly"),
                    ("Daily", "daily"),
                    ("Weekdays", "Mon..Fri *-*-* 09:00:00"),
                    ("Weekly", "weekly"),
                    ("Monthly", "monthly"),
                ] {
                    if ui.selectable_label(self.calendar == text, label).clicked() {
                        self.calendar = text.into();
                    }
                }
            });
            input(ui, "OnCalendar", &mut self.calendar);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.persistent, "Catch up after downtime");
                ui.label("Random delay");
                ui.add(
                    egui::DragValue::new(&mut self.delay)
                        .min_size(number_size(ui, "88888 s"))
                        .suffix(" s")
                        .range(0..=86400),
                );
            });
        });
        ui.add_space(6.);
    }

    fn upcoming(&mut self, ui: &mut Ui) -> bool {
        if self.calendar.trim().is_empty() {
            return false;
        }
        heading(ui, "Upcoming runs", |ui| {
            if ui.button("Refresh").clicked() {
                self.preview = Cache::default();
            }
            ui.selectable_value(&mut self.utc, true, "UTC");
            ui.selectable_value(&mut self.utc, false, "Local");
        });
        let Some(preview) = self.preview.get(ui, false, self.calendar.clone(), schedule) else {
            return false;
        };
        match preview {
            Schedule::Invalid => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    "Invalid OnCalendar expression. Choose a preset or check the date and time.",
                );
                return false;
            }
            Schedule::Unavailable => {
                ui.weak("No local preview. Check the schedule with systemd-analyze before use.");
            }
            Schedule::Runs(runs) if runs[0].local == "never" => {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "No future runs for this schedule.",
                );
            }
            Schedule::Runs(runs) => {
                for run in runs {
                    ui.horizontal_wrapped(|ui| {
                        let time = if self.utc {
                            run.utc.as_ref().unwrap_or(&run.local)
                        } else {
                            &run.local
                        };
                        ui.monospace(time);
                        if let Some(left) = &run.relative {
                            ui.weak(left);
                        }
                    });
                }
                if self.delay != 0 {
                    ui.weak(format!("Each run can start up to {} s later.", self.delay));
                }
            }
        }
        true
    }

    fn output(&mut self, ui: &mut Ui, valid: bool) {
        let (service, timer) = match self.render() {
            Ok(pair) => pair,
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                return;
            }
        };
        ui.weak("~/.config/systemd/user/");
        let stacked = ui.available_height() > 535.;
        if !stacked {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.timer, true, "Timer");
                ui.selectable_value(&mut self.timer, false, "Service");
            });
        }
        for (is_timer, ext, text) in [(true, "timer", timer), (false, "service", service)] {
            if !stacked && is_timer != self.timer {
                continue;
            }
            ui.push_id(ext, |ui| {
                ui.horizontal(|ui| {
                    let name = format!("{}.{ext}", self.name);
                    let width = (ui.available_width() - 149.).max(88.);
                    view::aligned(
                        ui,
                        width,
                        30.,
                        egui::Label::new(egui::RichText::new(&name).strong())
                            .truncate()
                            .selectable(true),
                    )
                    .on_hover_text(&name);
                    view::copy_action(ui, &format!("Copy {ext}"), !is_timer || valid, || {
                        text.clone()
                    });
                });
                let h = ui.available_height();
                code(ui, &text, if stacked && is_timer { h * 0.54 } else { h });
            });
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.columns(2, |cols| {
            let [l, r] = cols else { return };
            let valid = ScrollArea::vertical()
                .id_salt("service")
                .show(l, |ui| {
                    self.settings(ui);
                    self.upcoming(ui)
                })
                .inner;
            self.output(r, valid);
        });
    }
}
fn input(ui: &mut Ui, label: &str, text: &mut String) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [110., 30.],
            egui::Label::new(label).halign(egui::Align::Min),
        );
        ui.add(
            TextEdit::singleline(text)
                .desired_width(f32::INFINITY)
                .char_limit(4096),
        );
    });
}
#[test]
fn preview_pairs_local_utc_and_relative_times_per_run() {
    let runs = elapses(
        "Next elapse: Mon 09:00 CST\n(in UTC): Mon 15:00 UTC\nFrom now: 7h left\nIteration #2: Tue 09:00 CST",
    );
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].local, "Mon 09:00 CST");
    assert_eq!(runs[0].utc.as_deref(), Some("Mon 15:00 UTC"));
    assert_eq!(runs[0].relative.as_deref(), Some("7h left"));
    assert_eq!(runs[1].local, "Tue 09:00 CST");
    assert_eq!(runs[1].utc, None);
    assert_eq!(elapses("Next elapse: never")[0].local, "never");
}
#[test]
fn valid_user_pair() {
    let mut s = Units::default();
    assert!(s.render().unwrap().1.contains("Unit=daily-report.service"));
    s.name = "../bad".into();
    assert!(s.render().is_err());
}
