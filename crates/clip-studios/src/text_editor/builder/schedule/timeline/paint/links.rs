//! Dependencies travel between bands, with the active task's paths on top.
//! Use an open column when one exists between source and destination bars.
use super::*;

impl Sheet {
    pub(super) fn dependencies(
        &self,
        p: &Painter,
        chart: &Schedule,
        c: WorkbenchColors,
        hover: Option<usize>,
    ) {
        let selected = chart
            .drag
            .as_ref()
            .and_then(|g| g.forecast.target())
            .or(chart.selected)
            .or(hover);
        let mut focus = Vec::new();
        let mut count = 0;
        for (i, job) in chart.jobs.iter().enumerate() {
            for (k, &from) in job.depends.iter().enumerate() {
                let active = selected == Some(i) || selected == Some(from);
                if !active && count >= 140 {
                    continue;
                }
                let (a, b) = (&self.rows[from], &self.rows[i]);
                if !self.plot.intersects(a.bounds.union(b.bounds)) {
                    continue;
                }
                let until = k >= job.incoming().len();
                let points = self.path(from, i, k, until);
                let ink = if until { c.warning } else { c.accent };
                if active {
                    focus.push((points, ink));
                } else {
                    let color = if until { ink } else { c.text_muted };
                    let opacity = if selected.is_some() { 0.42 } else { 0.87 };
                    draw(p, points, Stroke::new(1.3, color.gamma_multiply(opacity)));
                    count += 1;
                }
            }
        }
        for (points, color) in focus {
            p.add(Shape::line(points.clone(), Stroke::new(4., c.recessed)));
            draw(p, points, Stroke::new(2., color));
        }
    }

    fn path(&self, from: usize, to: usize, k: usize, until: bool) -> Vec<Pos2> {
        let a = &self.rows[from];
        let b = &self.rows[to];
        let (source, target, sign) = if until {
            (a.bar.left_center(), b.bar.right_center(), -1.)
        } else {
            (a.pin, b.bar.left_center(), 1.)
        };
        let dir = if from < to { 1. } else { -1. };
        let lead = if until { source.x - 10. } else { source.x };
        let tip = target.x - sign * 10.;
        let dy = 19. + (k % 3) as f32 * 3.;
        let start = source.y + dir * dy;
        let end = target.y - dir * dy;
        let bend = self.corridor(lead, tip, from, to, k);
        vec![
            source,
            pos2(lead, source.y),
            pos2(lead, start),
            pos2(bend, start),
            pos2(bend, end),
            pos2(tip, end),
            pos2(tip, target.y),
            target,
        ]
    }
    fn corridor(&self, lead: f32, tip: f32, from: usize, to: usize, k: usize) -> f32 {
        let range = from.min(to) + 1..from.max(to);
        let Some(rows) = self.rows.get(range) else {
            return lead;
        };
        if rows.is_empty() {
            return lead;
        }
        let candidate = |x: f32| {
            rows.iter()
                .all(|b| x < b.bar.left() - 6. || x > b.pin.x + 9.)
        };
        let bump = 7. * (k % 3) as f32;
        let left = rows
            .iter()
            .map(|b| b.bar.left() - 9. - bump)
            .fold(f32::INFINITY, f32::min);
        let right = rows
            .iter()
            .map(|b| b.pin.x + 12. + bump)
            .fold(f32::NEG_INFINITY, f32::max);
        [
            lead + bump,
            tip - bump,
            lead - 16.,
            tip + 16.,
            (lead + tip) * 0.5,
            left,
            right,
        ]
        .into_iter()
        .filter(|&x| candidate(x))
        .min_by(|&a, &b| {
            let cost = |x: f32| {
                (x - lead).abs()
                    + (x - tip).abs()
                    + if self.plot.x_range().contains(x) {
                        0.
                    } else {
                        self.plot.width()
                    }
            };
            cost(a).total_cmp(&cost(b))
        })
        .unwrap_or(lead + bump)
    }
}

fn draw(p: &Painter, mut points: Vec<Pos2>, stroke: Stroke) {
    let Some(end) = points.pop() else { return };
    let Some(&tip) = points.last() else { return };
    points.dedup();
    p.add(Shape::line(points, stroke));
    let sign = (end.x - tip.x).signum();
    let before = end - vec2(5. * sign, 0.);
    p.line_segment([tip, before], stroke);
    p.add(Shape::convex_polygon(
        vec![end, before + vec2(0., 3.), before - vec2(0., 3.)],
        stroke.color,
        Stroke::NONE,
    ));
}
