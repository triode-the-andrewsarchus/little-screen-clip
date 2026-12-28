use super::*;

const TICKS: &[i64] = &[
    1,
    5,
    10,
    50,
    100,
    500,
    SECOND,
    5 * SECOND,
    10 * SECOND,
    30 * SECOND,
    MINUTE,
    5 * MINUTE,
    10 * MINUTE,
    15 * MINUTE,
    30 * MINUTE,
    HOUR,
    2 * HOUR,
    3 * HOUR,
    6 * HOUR,
    12 * HOUR,
    DAY,
    2 * DAY,
    3 * DAY,
    5 * DAY,
    7 * DAY,
    14 * DAY,
];

impl Sheet {
    pub(super) fn axis(&self, root: &Painter, calendar: &Calendar, c: WorkbenchColors) {
        let rail = Rect::from_min_max(self.rect.min, self.plot.min).shrink2(vec2(10., 0.));
        let first = self.time(self.plot.left()).max(0);
        let base = shift(self.first, first).unwrap_or(self.first);
        let day_px = self.x(DAY) - self.x(0);
        let detail = if calendar.anchor.is_some() {
            "Time of day".to_string()
        } else if calendar.clock && day_px > 110. {
            base.format("%B %-d, %Y").to_string()
        } else {
            base.format("%B %Y").to_string()
        };
        fitted_line(
            Align2::LEFT_CENTER,
            root,
            rail,
            &detail,
            14.,
            c.text_primary,
        );
        let p = root.with_clip_rect(Rect::from_min_max(
            pos2(self.plot.left(), self.rect.top()),
            self.rect.max,
        ));
        p.rect_filled(
            Rect::from_min_max(
                pos2(self.plot.left(), self.rect.top()),
                self.plot.right_top(),
            ),
            0.,
            c.panel,
        );
        let span = self.time(self.plot.right()) - self.time(self.plot.left());
        let spacing = if calendar.clock && day_px > 110. {
            if calendar.grain < SECOND { 88. } else { 65. }
        } else if day_px < 2. {
            50.
        } else {
            36.
        };
        let min = (span as f32 * spacing / self.plot.width()) as i64;
        if day_px >= 4. {
            self.days(&p, calendar, c, day_px);
        }
        let end = self.time(self.plot.right());
        for (ms, t, tick) in self.ticks(first, end, min) {
            let x = self.x(ms);
            let w = self.x(ms + tick) - x;
            if x < self.plot.left() - 1. || x + spacing - 3. > self.plot.right() {
                continue;
            }
            p.vline(x, self.rect.y_range(), Stroke::new(1., c.border_subtle));
            let header = Rect::from_min_size(
                pos2(x, self.rect.top()),
                vec2(
                    w.min(self.plot.right() - x),
                    self.body.top() - self.rect.top(),
                ),
            );
            Self::tick(&p, c, tick, t, header, ms, calendar);
        }
    }

    fn ticks(&self, first: i64, end: i64, min: i64) -> Vec<(i64, Stamp, i64)> {
        if let Some(tick) = TICKS.iter().copied().find(|&t| t >= min && t >= self.step) {
            return (first / tick..=end / tick)
                .filter_map(|i| {
                    let ms = i * tick;
                    Some((ms, shift(self.first, ms)?, tick))
                })
                .collect();
        }
        // Month and year ticks must use actual boundaries. A 30-day stride
        // drifts backward and can print the same month twice.
        let Some(start) = shift(self.first, first) else {
            return Vec::new();
        };
        let needed = min.unsigned_abs().div_ceil((28 * DAY) as u64).max(1) as i32;
        let step = [1, 2, 3, 6, 12, 24, 36, 60, 120]
            .into_iter()
            .find(|&n| n >= needed)
            .unwrap_or_else(|| (needed / 120 + 1) * 120);
        let index = start.year() * 12 + start.month0() as i32;
        let mut month = index.div_euclid(step) * step;
        let mut result = Vec::new();
        while let Some(day) =
            Date::from_ymd_opt(month.div_euclid(12), month.rem_euclid(12) as u32 + 1, 1)
        {
            let stamp = day.and_hms_opt(0, 0, 0).unwrap();
            let ms = elapsed(self.first, stamp);
            if ms > end {
                break;
            }
            let Some(next) = stamp.checked_add_months(chrono::Months::new(step as u32)) else {
                break;
            };
            result.push((ms, stamp, elapsed(stamp, next)));
            month += step;
        }
        result
    }
    fn days(&self, p: &Painter, cal: &Calendar, c: WorkbenchColors, px: f32) {
        let first = self.first.date().and_hms_opt(0, 0, 0).unwrap();
        let start = elapsed(self.first, first);
        let left = self.time(self.plot.left());
        let right = self.time(self.plot.right());
        for i in (left - start).div_euclid(DAY)..=(right - start).div_euclid(DAY) {
            let Some(date) = shift(first, i * DAY).map(|t| t.date()) else {
                continue;
            };
            let x = self.x(start + i * DAY);
            let r = Rect::from_min_size(pos2(x, self.plot.top()), vec2(px, self.plot.height()));
            if cal.excluded(date) {
                p.rect_filled(r, 0., c.warning.gamma_multiply(0.095));
                p.hline(
                    r.x_range(),
                    r.top() + 1.,
                    Stroke::new(2., c.warning.gamma_multiply(0.62)),
                );
            } else if cal.excludes.is_empty() && cal.weekend(date) {
                p.rect_filled(r, 0., c.hover.gamma_multiply(0.35));
            }
            if px > 12. {
                p.vline(x, self.plot.y_range(), Stroke::new(1., c.border_subtle));
            }
        }
    }
    fn tick(
        p: &Painter,
        c: WorkbenchColors,
        tick: i64,
        date: Stamp,
        header: Rect,
        ms: i64,
        calendar: &Calendar,
    ) {
        let (top, bottom) = if tick < SECOND {
            ("%H:%M:%S", "%.3f")
        } else if tick < MINUTE {
            ("%b %-d", "%H:%M:%S")
        } else if tick < DAY {
            ("%b %-d", "%H:%M")
        } else if tick >= 28 * DAY {
            ("%Y", "%b")
        } else if ms == 0 || tick > DAY || date.day() == 1 {
            ("%b", "%-d")
        } else {
            ("%a", "%-d")
        };
        let (align, area) = if tick != DAY {
            let mut r = header;
            r.min.x += 5.;
            (Align2::LEFT_CENTER, r)
        } else {
            (Align2::CENTER_CENTER, header)
        };
        let (upper, lower) = if calendar.anchor.is_some() {
            let label = if ms == 0 {
                "Start".to_owned()
            } else {
                format!("+{}", interval(ms))
            };
            (label, calendar.time(date))
        } else {
            (
                date.format(top).to_string(),
                date.format(bottom).to_string(),
            )
        };
        fitted_line(
            align,
            p,
            area.translate(vec2(0., -10.)),
            &upper,
            11.5,
            c.text_secondary,
        );
        fitted_line(
            align,
            p,
            area.translate(vec2(0., 9.)),
            &lower,
            13.,
            c.text_primary,
        );
    }
}
