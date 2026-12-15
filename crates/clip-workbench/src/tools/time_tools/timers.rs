mod dial;
use super::*;
use crate::tools::view::number_size;
use std::time::{Duration, Instant};
#[derive(Default)]
pub(super) struct Watch {
    since: Option<Instant>,
    bank: Duration,
}
impl Watch {
    pub(super) fn running() -> Self {
        Self {
            since: Some(Instant::now()),
            bank: Duration::ZERO,
        }
    }
    pub(super) fn elapsed(&self) -> Duration {
        self.bank + self.since.map_or(Duration::ZERO, |t| t.elapsed())
    }
    fn pause(&mut self) {
        self.bank = self.elapsed();
        self.since = None;
    }
    pub(super) fn play_pause(&mut self, ui: &mut Ui) {
        if self.since.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
            if ui.button("Pause").clicked() {
                self.pause();
            }
        } else if view::primary(
            ui,
            if self.bank.is_zero() {
                "Start"
            } else {
                "Resume"
            },
            true,
        ) {
            self.since = Some(Instant::now());
        }
    }
    fn controls(&mut self, ui: &mut Ui) -> bool {
        self.play_pause(ui);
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
    draft: Countdown,
    timers: Vec<Timer>,
    archived: Option<Timer>,
    saved_laps: Option<(Duration, Vec<Duration>)>,
}
struct Countdown {
    name: String,
    minutes: u32,
    seconds: u32,
}
impl Default for Countdown {
    fn default() -> Self {
        Self {
            name: String::new(),
            minutes: 5,
            seconds: 0,
        }
    }
}

impl Countdown {
    fn edit(&mut self, ui: &mut Ui) -> Option<(String, u64)> {
        ui.horizontal(|ui| {
            dial::countdown(ui, &mut self.minutes, self.seconds);
            ui.vertical(|ui| {
                let name = ui.add(
                    TextEdit::singleline(&mut self.name)
                        .hint_text("Timer name (optional)")
                        .desired_width(f32::INFINITY)
                        .char_limit(60),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        DragValue::new(&mut self.minutes)
                            .min_size(number_size(ui, "88888 min"))
                            .range(0..=10080)
                            .suffix(" min"),
                    );
                    ui.add(
                        DragValue::new(&mut self.seconds)
                            .min_size(number_size(ui, "88 s"))
                            .range(0..=59)
                            .suffix(" s"),
                    );
                });
                let length = u64::from(self.minutes * 60 + self.seconds);
                let start = view::primary(ui, "Start timer", length > 0)
                    || (name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                ui.weak("Drag the dial to set minutes");
                (start && length > 0).then(|| {
                    let label = self.name.trim();
                    (
                        if label.is_empty() { "Timer" } else { label }.to_owned(),
                        length,
                    )
                })
            })
            .inner
        })
        .inner
    }
}

pub(super) fn precise(d: Duration) -> String {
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
            } else {
                ctx.request_repaint_after(left);
            }
        }
        let finished = self.timers.iter().filter(|t| t.finished).count();
        if finished > 0 {
            egui::Panel::bottom("timer_alert").show(root, |ui| self.alert(ui, finished));
        }
    }
    fn alert(&mut self, ui: &mut Ui, finished: usize) {
        let names = self
            .timers
            .iter()
            .filter(|t| t.finished)
            .map(|t| t.label.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let (title, button) = if finished == 1 {
            (format!("{names} finished"), "Dismiss")
        } else {
            (
                format!("{finished} timers finished · {names}"),
                "Dismiss all",
            )
        };
        ui.horizontal(|ui| {
            if ui.button(button).clicked() {
                for timer in &mut self.timers {
                    timer.finished = false;
                }
            }
            ui.add(Label::new(RichText::new(title).heading()).truncate());
        });
    }
    fn add(&mut self, label: String, length: u64) {
        self.timers.push(Timer {
            label,
            length,
            watch: Watch::running(),
            finished: false,
        });
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.columns(2, |cols| {
            let [l, r] = cols else {
                return;
            };
            view::panel(l, |ui| self.new_timer(ui));
            l.add_space(6.);
            let mut archive = None;
            for (i, t) in self.timers.iter_mut().enumerate().rev() {
                l.push_id(i, |ui| {
                    view::panel(ui, |ui| {
                        if t.card(ui) {
                            archive = Some(i);
                        }
                    })
                });
            }
            if let Some(i) = archive {
                let mut t = self.timers.remove(i);
                t.watch.pause();
                self.archived = Some(t);
            }
            self.stopwatch(r);
        });
    }
    fn new_timer(&mut self, ui: &mut Ui) {
        view::heading(ui, "Countdown", |ui| {
            if self.archived.is_some()
                && ui.button("Restore removed").clicked()
                && let Some(timer) = self.archived.take()
            {
                self.timers.push(timer);
            }
        });
        if let Some((label, length)) = self.draft.edit(ui) {
            self.add(label, length);
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for (name, min) in [("Focus", 25), ("Break", 5), ("Long break", 15)] {
                if ui.button(format!("{name} · {min} min")).clicked() {
                    self.add(name.into(), min * 60);
                }
            }
        });
        ui.weak("Timers run while the workbench stays open.");
    }
    fn stopwatch(&mut self, ui: &mut Ui) {
        view::panel(ui, |ui| {
            view::heading(ui, "Stopwatch", |ui| {
                view::copy_action(ui, "Copy laps", !self.laps.is_empty(), || {
                    let mut text = String::from("Lap\tSplit\tTotal\n");
                    for (i, t) in self.laps.iter().enumerate() {
                        text.push_str(&format!(
                            "{}\t{}\t{}\n",
                            i + 1,
                            precise(self.split(i)),
                            precise(*t)
                        ));
                    }
                    text
                });
            });
            ui.horizontal(|ui| {
                let elapsed = self.watch.elapsed();
                dial::stopwatch(ui, elapsed);
                ui.vertical(|ui| {
                    let size = (ui.available_width() / 7.5).clamp(26., 51.);
                    display(ui, &precise(elapsed), size);
                    self.lap_controls(ui, elapsed);
                    if let Some(last) = self.laps.last() {
                        ui.weak(format!(
                            "Current lap   {}",
                            precise(elapsed.saturating_sub(*last))
                        ));
                    }
                });
            });
        });
        self.lap_table(ui);
    }
    fn lap_controls(&mut self, ui: &mut Ui, elapsed: Duration) {
        ui.horizontal_wrapped(|ui| {
            self.watch.play_pause(ui);
            if ui
                .add_enabled(self.watch.since.is_some(), egui::Button::new("Lap"))
                .clicked()
            {
                self.laps.push(self.watch.elapsed());
            }
            if elapsed.is_zero() && self.saved_laps.is_some() {
                if ui.button("Undo reset").clicked()
                    && let Some((bank, laps)) = self.saved_laps.take()
                {
                    self.watch.bank = bank;
                    self.laps = laps;
                }
            } else if ui
                .add_enabled(!elapsed.is_zero(), egui::Button::new("Reset"))
                .clicked()
            {
                self.saved_laps = Some((elapsed, std::mem::take(&mut self.laps)));
                self.watch = Watch::default();
            }
        });
    }
    fn lap_table(&self, ui: &mut Ui) {
        use egui_extras::{Column, TableBuilder};
        let n = self.laps.len();
        let Some(fastest) = (0..n).min_by_key(|i| self.split(*i)) else {
            return;
        };
        let longest = (0..n).map(|i| self.split(i)).max().unwrap_or_default();
        ui.add_space(6.);
        if n > 1 {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{n} laps"));
                ui.label(format!(
                    "Fastest   #{}   {}",
                    fastest + 1,
                    precise(self.split(fastest))
                ));
                ui.weak(format!("Mean   {}", precise(self.laps[n - 1] / n as u32)));
            });
        }
        let height = (ui.clip_rect().bottom() - ui.cursor().top() - 30.).max(128.);
        TableBuilder::new(ui)
            .striped(true)
            .column(Column::exact(48.))
            .column(Column::remainder())
            .column(Column::exact(136.))
            .max_scroll_height(height)
            .header(26., |mut row| {
                for title in ["Lap", "Split", "Total"] {
                    row.col(|ui| {
                        ui.strong(title);
                    });
                }
            })
            .body(|body| {
                body.rows(30., n, |mut row| {
                    let i = n - row.index() - 1;
                    let split = self.split(i);
                    row.col(|ui| {
                        ui.label((i + 1).to_string());
                    });
                    row.col(|ui| {
                        let fraction =
                            split.as_secs_f32() / longest.as_secs_f32().max(f32::EPSILON);
                        let mut rect = ui.max_rect().shrink2(vec2(0., 2.));
                        rect.set_width(rect.width() * fraction);
                        let accent = ui.visuals().hyperlink_color;
                        ui.painter()
                            .rect_filled(rect, 3., accent.gamma_multiply(0.15));
                        let mut time = RichText::new(precise(split)).monospace();
                        if i == fastest && n > 1 {
                            time = time.color(accent);
                        }
                        ui.add_space(6.);
                        ui.label(time);
                    });
                    row.col(|ui| {
                        ui.monospace(precise(self.laps[i]));
                    });
                })
            });
    }
    fn split(&self, i: usize) -> Duration {
        self.laps[i]
            - if i == 0 {
                Duration::ZERO
            } else {
                self.laps[i - 1]
            }
    }
}
#[test]
fn pause_includes_previous_elapsed_time_once() {
    let mut watch = Watch {
        since: Some(Instant::now() - Duration::from_secs(3)),
        bank: Duration::from_secs(6),
    };
    watch.pause();
    assert!(watch.elapsed() >= Duration::from_secs(9));
    assert_eq!(watch.elapsed(), watch.bank);
}

#[test]
fn removed_countdown_returns_paused_and_watch_reset_can_restore_split_times() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut state = Timers::default();
    state.watch.bank = Duration::from_secs(10);
    state.laps = vec![Duration::from_secs(3), Duration::from_secs(9)];
    let mut h = Harness::builder()
        .with_size([942., 680.])
        .build_ui_state(|ui, state| state.show(ui), state);
    h.get_by_label("Reset").click();
    h.run();
    assert!(h.state().laps.is_empty());
    h.get_by_label("Undo reset").click();
    h.run();
    assert_eq!(h.state().split(1), Duration::from_secs(6));
    assert_eq!(h.state().watch.elapsed(), Duration::from_secs(10));
    h.get_by_label("Start timer").click();
    h.step();
    h.step();
    assert_eq!(h.state().timers[0].length, 300);
    h.get_by_label("Remove").click();
    h.step();
    h.run();
    assert!(h.state().timers.is_empty());
    h.get_by_label("Restore removed").click();
    h.run();
    assert!(h.state().timers[0].watch.since.is_none());
}

impl Timer {
    fn card(&mut self, ui: &mut Ui) -> bool {
        let left = (self.length as f64 - self.watch.elapsed().as_secs_f64()).max(0.);
        ui.horizontal(|ui| {
            display(ui, &stamp(left.ceil() as i64), 30.);
            ui.add(Label::new(RichText::new(&self.label).strong()).truncate());
        });
        ui.add(egui::ProgressBar::new(1. - left as f32 / self.length as f32).desired_height(7.));
        ui.horizontal_wrapped(|ui| {
            if left == 0. {
                if view::primary(ui, "Restart", true) {
                    self.watch = Watch::running();
                    self.finished = false;
                }
            } else if self.watch.controls(ui) {
                self.finished = false;
            }
            let remove = ui.button("Remove").clicked();
            ui.weak(format!("of {}", stamp(self.length as i64)));
            remove
        })
        .inner
    }
}
