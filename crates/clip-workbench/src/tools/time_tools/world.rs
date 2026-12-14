use super::*;
use chrono::{DateTime, Timelike};
pub(super) struct Clocks {
    zones: Vec<Tz>,
    search: String,
    meeting: String,
    base: Tz,
    later: bool,
    anchor: Option<chrono::DateTime<Utc>>,
    last_valid: Option<DateTime<Utc>>,
}
impl Default for Clocks {
    fn default() -> Self {
        use chrono_tz::{America, Asia, Europe, UTC};
        Self {
            zones: vec![UTC, America::Chicago, Europe::London, Asia::Tokyo],
            search: String::new(),
            meeting: String::new(),
            base: UTC,
            later: false,
            anchor: None,
            last_valid: None,
        }
    }
}
impl Clocks {
    fn select(&mut self, when: DateTime<Utc>) {
        let local = when.with_timezone(&self.base);
        self.meeting = local.format("%Y-%m-%d %H:%M").to_string();
        self.later = self
            .base
            .from_local_datetime(&local.naive_local())
            .earliest()
            != Some(local);
    }
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Plan in");
            ui.label(self.base.name());
            if ui
                .selectable_label(self.meeting.is_empty(), "Live")
                .clicked()
            {
                self.meeting.clear();
            }
            if ui
                .button("Freeze")
                .on_hover_text("Set the meeting to the current minute")
                .clicked()
            {
                self.select(Utc::now());
            }
            let edit = ui.add(
                TextEdit::singleline(&mut self.meeting)
                    .desired_width(195.)
                    .hint_text("YYYY-MM-DD HH:MM")
                    .char_limit(16),
            );
            if edit.changed() {
                self.later = false;
            }
            ui.separator();
            ui.add(
                TextEdit::singleline(&mut self.search)
                    .hint_text("Add city or time zone")
                    .desired_width(200.),
            );
        });
        if !self.search.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Clear").clicked() {
                    self.search.clear();
                }
                let query = self.search.to_lowercase().replace(' ', "_");
                let mut found = false;
                for tz in chrono_tz::TZ_VARIANTS
                    .into_iter()
                    .filter(|tz| tz.name().to_lowercase().contains(&query))
                    .take(6)
                {
                    found = true;
                    if ui
                        .add_enabled(!self.zones.contains(&tz), egui::Button::new(tz.name()))
                        .clicked()
                    {
                        self.zones.push(tz);
                        self.search.clear();
                    }
                }
                if !found {
                    ui.weak("No matching time zone");
                }
            });
        }
    }
    fn instant(&mut self, ui: &mut Ui) -> Option<DateTime<Utc>> {
        if self.meeting.is_empty() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
            return Some(Utc::now());
        }
        let Some(t) = NaiveDateTime::parse_from_str(&self.meeting, "%Y-%m-%d %H:%M")
            .ok()
            .filter(|d| (1..=9999).contains(&d.year()))
        else {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Use YYYY-MM-DD HH:MM in 24-hour time",
            );
            return None;
        };
        match self.base.from_local_datetime(&t) {
            chrono::LocalResult::None => {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "The clock skips this local time. Pick a time outside the transition.",
                );
                None
            }
            chrono::LocalResult::Ambiguous(a, b) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Repeated hour");
                    ui.selectable_value(
                        &mut self.later,
                        false,
                        a.format("Earlier · %Z %:z").to_string(),
                    );
                    ui.selectable_value(
                        &mut self.later,
                        true,
                        b.format("Later · %Z %:z").to_string(),
                    );
                });
                Some(if self.later { b } else { a }.to_utc())
            }
            chrono::LocalResult::Single(t) => Some(t.to_utc()),
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        self.controls(ui);
        if let Some(when) = self.instant(ui) {
            self.last_valid = Some(when);
            self.comparison(ui, when);
        } else if let Some(previous) = self.last_valid {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Showing the previous time");
                let t = previous.with_timezone(&self.base);
                if ui
                    .button(format!("Restore {}", t.format("%Y-%m-%d %H:%M %Z")))
                    .clicked()
                {
                    self.select(previous);
                }
            });
            ui.add_enabled_ui(false, |ui| self.comparison(ui, previous));
        }
    }

    fn comparison(&mut self, ui: &mut Ui, when: DateTime<Utc>) {
        ui.horizontal_wrapped(|ui| {
            ui.weak("Local");
            ui.strong(
                when.with_timezone(&Local)
                    .format("%a %d %b   %T   %:z")
                    .to_string(),
            );
            for (label, amount) in [("−24 h", -24), ("−1 h", -1), ("+1 h", 1), ("+24 h", 24)] {
                if ui.button(label).clicked() {
                    self.select(when + TimeDelta::hours(amount));
                }
            }
            view::copy(
                ui,
                "Copy UTC",
                &when.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            );
        });
        ui.separator();
        let anchor = self.anchor.unwrap_or_else(|| start(when, self.base));
        let mut remove = None;
        let mut select = None;
        let mut base = None;
        for &tz in &self.zones {
            let local = when.with_timezone(&tz);
            ui.horizontal(|ui| {
                let w = (ui.available_width() * 0.24).clamp(175., 300.);
                if ui
                    .add_sized(
                        [w, 34.],
                        egui::Button::selectable(self.base == tz, tz.name().replace('_', " "))
                            .truncate(),
                    )
                    .on_hover_text("Use this zone for meeting input")
                    .clicked()
                {
                    base = Some(tz);
                }
                display(ui, &local.format("%T").to_string(), 24.);
                ui.label(local.format("%a %d %b   %Z   %:z").to_string());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(tz != self.base, egui::Button::new("Remove"))
                        .on_hover_text(
                            "Select another planning zone before removing the active one",
                        )
                        .clicked()
                    {
                        remove = Some(tz);
                    }
                    view::copy(
                        ui,
                        "Copy",
                        &local.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
                    );
                });
            });
            if let Some(t) = ruler(ui, anchor, when, tz) {
                select = Some(t);
            }
            ui.add_space(4.);
        }
        if let Some(tz) = base {
            self.base = tz;
            if !self.meeting.is_empty() {
                self.select(when);
            }
        }
        self.zones.retain(|z| Some(*z) != remove);
        if let Some(t) = select {
            self.select(t);
            self.anchor = Some(anchor);
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.anchor = None;
        }
        ui.weak("Select a zone to plan there. Drag any timeline to compare times. Shading marks weekdays from 09:00 to 17:00.");
    }
}
fn start(when: DateTime<Utc>, base: Tz) -> DateTime<Utc> {
    let t = when.with_timezone(&base);
    when - TimeDelta::hours(8)
        - TimeDelta::minutes(t.minute().into())
        - TimeDelta::seconds(t.second().into())
        - TimeDelta::nanoseconds(t.nanosecond().into())
}
fn ruler(
    ui: &mut Ui,
    origin: DateTime<Utc>,
    when: DateTime<Utc>,
    zone: Tz,
) -> Option<DateTime<Utc>> {
    let h = ((ui.clip_rect().height() - 310.) / 5.).clamp(34., 61.);
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::click_and_drag());
    let p = ui.painter_at(r);
    p.rect_filled(r, 4., ui.visuals().extreme_bg_color);
    let x = |m: f32| r.left() + r.width() * m / 1440.;
    let work = ui.visuals().selection.bg_fill.gamma_multiply(0.23);
    for i in 0..96 {
        let local = (origin + TimeDelta::minutes(i * 15)).with_timezone(&zone);
        let start = x(i as f32 * 15.);
        if weekday(local.date_naive()) && (9..17).contains(&local.hour()) {
            p.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(start, r.top()),
                    egui::pos2(x((i + 1) as f32 * 15.), r.bottom()),
                ),
                0.,
                work,
            );
        }
    }
    for i in 0..24 {
        let local = (origin + TimeDelta::hours(i)).with_timezone(&zone);
        let pos = x(i as f32 * 60.);
        p.vline(
            pos,
            r.y_range(),
            (1., ui.visuals().weak_text_color().gamma_multiply(0.25)),
        );
        if local.minute() == 0 || i % 2 == 0 {
            let fmt = if local.minute() == 0 { "%H" } else { "%H:%M" };
            p.text(
                egui::pos2(pos + 5., r.center().y),
                egui::Align2::LEFT_CENTER,
                local.format(fmt),
                egui::FontId::monospace(14.),
                ui.visuals().text_color(),
            );
        }
    }
    let now = x((when - origin).num_seconds() as f32 / 60.);
    p.vline(now, r.y_range(), (2.5, ui.visuals().hyperlink_color));
    p.circle_filled(
        egui::pos2(now, r.top() + 3.),
        4.,
        ui.visuals().hyperlink_color,
    );
    let pos = response
        .hover_pos()
        .or_else(|| response.interact_pointer_pos())?;
    let minute = (((pos.x - r.left()) / r.width() * 96.).round() as i64).clamp(0, 96) * 15;
    let value = origin + TimeDelta::minutes(minute);
    let clicked = response.clicked() || response.dragged();
    response
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text(
            value
                .with_timezone(&zone)
                .format("%a %d %b · %H:%M %Z")
                .to_string(),
        );
    clicked.then_some(value)
}
#[test]
fn fallback_keeps_later_occurrence_and_absolute_ruler() {
    let mut clocks = Clocks {
        base: chrono_tz::America::New_York,
        ..Default::default()
    };
    let time = Utc.with_ymd_and_hms(2025, 11, 2, 6, 30, 0).unwrap();
    clocks.select(time);
    assert!(clocks.later);
    assert_eq!(clocks.meeting, "2025-11-02 01:30");
    assert_eq!(start(time, clocks.base), time - TimeDelta::minutes(510));
}

#[test]
fn invalid_local_time_keeps_a_disabled_comparison_and_can_be_restored() {
    use egui_kittest::{Harness, kittest::Queryable};
    let clocks = Clocks {
        base: chrono_tz::America::Chicago,
        meeting: "2026-03-08 01:30".into(),
        ..Default::default()
    };
    let mut h = Harness::builder()
        .with_size([960., 700.])
        .build_ui_state(|ui, state| state.show(ui), clocks);
    let previous = h.state().last_valid;
    h.state_mut().meeting = "2026-03-08 02:30".into();
    h.run();
    assert_eq!(previous, h.state().last_valid);
    h.get_by_label("Showing the previous time");
    h.get_by_label("Asia/Tokyo");
    h.get_by_label("Restore 2026-03-08 01:30 CST").click();
    h.run();
    assert_eq!(h.state().meeting, "2026-03-08 01:30");
    assert!(h.query_by_label("Showing the previous time").is_none());
}
