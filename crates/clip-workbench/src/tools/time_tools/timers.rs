use super::*;
use std::time::{Duration, Instant};
#[derive(Default)]
struct Watch {
    since: Option<Instant>,
    bank: Duration,
}
impl Watch {
    fn elapsed(&self) -> Duration {
        self.bank + self.since.map_or(Duration::ZERO, |t| t.elapsed())
    }
    fn pause(&mut self) {
        self.bank = self.elapsed();
        self.since = None;
    }
    fn controls(&mut self, ui: &mut Ui) -> bool {
        if self.since.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
            if ui.button("Pause").clicked() {
                self.pause();
            }
        } else if ui
            .button(if self.bank.is_zero() {
                "Start"
            } else {
                "Resume"
            })
            .clicked()
        {
            self.since = Some(Instant::now());
        }
        if ui.button("Reset").clicked() {
            *self = Self::default();
            return true;
        }
        false
    }
}
struct Timer {
    label: String,
    length: u64,
    watch: Watch,
    finished: bool,
}
#[derive(Default)]
pub(super) struct Timers {
    watch: Watch,
    laps: Vec<Duration>,
    name: String,
    minutes: u32,
    seconds: u32,
    timers: Vec<Timer>,
    task: String,
    current: Option<(String, Instant)>,
    entries: Vec<(String, Duration)>,
}
fn precise(d: Duration) -> String {
    format!(
        "{}.{:02}",
        stamp(d.as_secs() as i64),
        d.subsec_millis() / 10
    )
}
impl Timers {
    pub(super) fn tick(&mut self, root: &mut Ui) {
        let ctx = root.ctx();
        for t in &mut self.timers {
            if t.watch.since.is_none() {
                continue;
            }
            let left = Duration::from_secs(t.length).saturating_sub(t.watch.elapsed());
            if left.is_zero() {
                t.finished = true;
                t.watch.pause();
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                    egui::UserAttentionType::Informational,
                ));
            } else {
                ctx.request_repaint_after(left);
            }
        }
        if self.timers.iter().any(|t| t.finished) {
            egui::Panel::bottom("timer_alert").show(root, |ui| {
                for t in &mut self.timers {
                    if t.finished {
                        ui.horizontal(|ui| {
                            ui.heading(format!("{} finished", t.label));
                            if ui.button("Dismiss").clicked() {
                                t.finished = false;
                            }
                        });
                    }
                }
            });
        }
    }
    fn add(&mut self, label: String, length: u64) {
        self.timers.push(Timer {
            label,
            length,
            watch: Watch {
                since: Some(Instant::now()),
                ..Default::default()
            },
            finished: false,
        });
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.columns(2, |c| {
            let ui = &mut c[0];
            ui.heading("Countdown");
            ui.weak("Timers run while the workbench stays open.");
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.name)
                        .hint_text("Label")
                        .desired_width(125.),
                );
                ui.add(
                    DragValue::new(&mut self.minutes)
                        .range(0..=10080)
                        .suffix(" min"),
                );
                ui.add(DragValue::new(&mut self.seconds).range(0..=59).suffix(" s"));
                let length = u64::from(self.minutes * 60 + self.seconds);
                if ui
                    .add_enabled(length > 0, egui::Button::new("Start"))
                    .clicked()
                {
                    self.add(
                        if self.name.trim().is_empty() {
                            "Timer".into()
                        } else {
                            self.name.clone()
                        },
                        length,
                    );
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (name, min) in [("Focus", 25), ("Break", 5), ("Long break", 15)] {
                    if ui.button(format!("{name} · {min}m")).clicked() {
                        self.add(name.into(), min * 60);
                    }
                }
            });
            self.timers.retain_mut(|t| {
                ui.separator();
                ui.strong(&t.label);
                let left = (t.length as f64 - t.watch.elapsed().as_secs_f64()).max(0.);
                ui.add(
                    egui::ProgressBar::new(1. - left as f32 / t.length as f32)
                        .text(stamp(left.ceil() as i64)),
                );
                ui.horizontal_wrapped(|ui| {
                    if left == 0. {
                        if ui.button("Restart").clicked() {
                            t.watch = Watch {
                                bank: Duration::ZERO,
                                since: Some(Instant::now()),
                            };
                            t.finished = false;
                        }
                    } else if t.watch.controls(ui) {
                        t.finished = false;
                    }
                    !ui.button("Remove").clicked()
                })
                .inner
            });
            let ui = &mut c[1];
            ui.heading("Stopwatch");
            ui.label(
                egui::RichText::new(precise(self.watch.elapsed()))
                    .monospace()
                    .size(36.),
            );
            ui.horizontal(|ui| {
                if self.watch.controls(ui) {
                    self.laps.clear();
                }
                if ui
                    .add_enabled(self.watch.since.is_some(), egui::Button::new("Lap"))
                    .clicked()
                {
                    self.laps.push(self.watch.elapsed());
                }
            });
            if !self.laps.is_empty() {
                egui::Grid::new("laps").striped(true).show(ui, |ui| {
                    for s in ["Lap", "Split", "Total"] {
                        ui.strong(s);
                    }
                    ui.end_row();
                    for (i, &v) in self.laps.iter().enumerate().rev() {
                        ui.label((i + 1).to_string());
                        ui.monospace(precise(
                            v - if i > 0 {
                                self.laps[i - 1]
                            } else {
                                Duration::ZERO
                            },
                        ));
                        ui.monospace(precise(v));
                        ui.end_row();
                    }
                });
            }
        });
    }
    fn stop(&mut self) {
        if let Some((name, t)) = self.current.take() {
            self.entries.push((name, t.elapsed()));
        }
    }
    pub(super) fn log(&mut self, ui: &mut Ui) {
        ui.heading("Session time log");
        ui.horizontal_wrapped(|ui| {
            let field = ui.add(TextEdit::singleline(&mut self.task).hint_text("Activity"));
            let start = ui
                .button(if self.current.is_some() {
                    "Switch task"
                } else {
                    "Start"
                })
                .clicked()
                || field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if start && !self.task.trim().is_empty() {
                self.stop();
                self.current = Some((std::mem::take(&mut self.task), Instant::now()));
            }
        });
        if let Some((name, t)) = &self.current {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            let stop = ui
                .horizontal(|ui| {
                    ui.heading(name);
                    ui.monospace(precise(t.elapsed()));
                    ui.button("Stop and log").clicked()
                })
                .inner;
            if stop {
                self.stop();
            }
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "Logged   {}",
                precise(self.entries.iter().map(|e| e.1).sum())
            ));
            if ui.button("Copy TSV").clicked() {
                let mut text = "Task\tSeconds\n".to_string();
                for (name, t) in &self.entries {
                    text.push_str(&format!(
                        "{}\t{:.3}\n",
                        name.replace(['\t', '\n', '\r'], " "),
                        t.as_secs_f64()
                    ));
                }
                ui.ctx().copy_text(text);
            }
        });
        let mut restart = None;
        for (name, t) in self.entries.iter_mut().rev() {
            ui.horizontal(|ui| {
                ui.monospace(precise(*t));
                ui.text_edit_singleline(name);
                if ui.button("Restart").clicked() {
                    restart = Some(name.clone());
                }
            });
        }
        if let Some(name) = restart {
            self.stop();
            self.current = Some((name, Instant::now()));
        }
        ui.weak("Copy the log before closing the workbench.");
    }
}
#[test]
fn task_switch_logs_elapsed_time_once() {
    let mut t = Timers {
        current: Some(("Mix".into(), Instant::now() - Duration::from_secs(30))),
        ..Default::default()
    };
    t.stop();
    t.stop();
    assert_eq!(t.entries.len(), 1);
    assert!(t.entries[0].1 >= Duration::from_secs(30));
    let mut watch = Watch {
        since: Some(Instant::now() - Duration::from_secs(3)),
        bank: Duration::from_secs(6),
    };
    watch.pause();
    assert!(watch.elapsed() >= Duration::from_secs(9));
    assert_eq!(watch.elapsed(), watch.bank);
}
