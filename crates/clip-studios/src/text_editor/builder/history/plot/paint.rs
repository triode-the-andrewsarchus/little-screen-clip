use super::*;
use clip_ui::ui_ext::trace_ink;
use egui::Shape;

impl History {
    pub(super) fn paint(
        &self,
        sc: &Scene<'_>,
        p: &AppPalette,
        hover: Option<Hit>,
        target: Option<usize>,
        pt: Option<Pos2>,
    ) {
        sc.background();
        let inks: Vec<_> = (0..self.lanes.len())
            .map(|i| trace_ink(sc.colors.recessed, drawing::series(p, i)))
            .collect();
        let drop = self.drag.zip(target);
        for (i, &ink) in inks.iter().enumerate() {
            self.lane_background(sc, i, ink, drop);
        }
        for (i, &ink) in inks.iter().enumerate() {
            self.track(sc, i, ink);
        }
        for (i, c) in self.commits.iter().enumerate() {
            if let Some(&source) = c.parents.get(1) {
                self.crossing(sc, &inks, source, i);
            }
        }
        for (i, c) in self.commits.iter().enumerate() {
            let pick = Pick::from(i);
            if sc.rect(self.bounds(pick)).intersects(sc.r) {
                self.commit_mark(sc, i, inks[c.lane], hover == Some(Hit::Item(pick)));
            }
        }
        if self.label_offset > 0. {
            let mut gutter = sc.r;
            gutter.max.x = sc.xy(pos2(self.label_offset + LABEL, 0.)).x;
            sc.paint.rect_filled(gutter, 0., sc.colors.recessed);
            sc.paint.vline(
                gutter.right(),
                gutter.y_range(),
                Stroke::new(1., sc.colors.border),
            );
        }
        for (i, &ink) in inks.iter().enumerate() {
            self.badges(sc, i, ink, hover);
        }
        if let Some(from) = self.drag
            && let Some(to) = pt
        {
            let origin = sc.rect(self.bounds(self.selected));
            let start = if matches!(self.selected, Pick::Link(_)) {
                origin.right_center()
            } else {
                origin.center()
            };
            let color = if let Some((_, i)) = drop
                && self.can_drop(from, i).is_err()
            {
                sc.colors.danger
            } else {
                inks[self.lane(self.selected)]
            };
            drawing::drag_arrow(&sc.paint, start, to, Stroke::new(2.8, color));
        }
    }

    fn lane_background(&self, sc: &Scene<'_>, i: usize, ink: Color32, drop: Option<(Drag, usize)>) {
        let r =
            Rect::from_center_size(pos2(self.width() * 0.5, y(i)), vec2(self.width(), ROW - 8.));
        let r = sc.rect(r);
        if let Some((from, target)) = drop
            && i == target
        {
            let color = if self.can_drop(from, i).is_ok() {
                ink
            } else {
                sc.colors.danger
            };
            sc.paint.rect(
                r,
                7.,
                color.gamma_multiply(0.11),
                Stroke::new(1.8, color),
                StrokeKind::Inside,
            );
        } else if self.lane(self.selected) == i {
            sc.paint.rect_filled(r, 7., ink.gamma_multiply(0.045));
        }
        let a = sc.xy(self.label(i).right_center());
        let b = sc.xy(self.add(i));
        sc.paint
            .line_segment([a, b], Stroke::new(1.4, ink.gamma_multiply(0.28)));
    }

    fn badges(&self, sc: &Scene<'_>, i: usize, ink: Color32, hover: Option<Hit>) {
        let k = sc.scale();
        let pick = Pick::Link(i);
        let active = self.selected == pick || hover == Some(Hit::Item(pick));
        let r = sc.rect(self.label(i));
        let fill = sc
            .colors
            .recessed
            .lerp_to_gamma(ink, if active { 0.2 } else { 0.08 });
        sc.paint.rect(
            r,
            6.,
            fill,
            Stroke::new(if active { 2.2 } else { 1. }, ink),
            StrokeKind::Inside,
        );
        if k > 0.32 {
            sc.fitted_text(
                r.center(),
                short(&self.lanes[i].name, 14),
                trace_ink(fill, ink),
                15.,
                r.width() - 10. * k,
            );
            if self.active == i {
                let center = r.center_top() - vec2(0., 12. * k);
                sc.fitted_text(center, "HEAD".into(), ink, 11., r.width());
            }
        }
        let center = sc.xy(self.add(i));
        let fill = if hover == Some(Hit::Add(i)) {
            ink
        } else {
            sc.colors.raised
        };
        let color = trace_ink(fill, ink);
        sc.paint
            .circle(center, 14. * k, fill, Stroke::new(1.6, ink));
        for arm in [Vec2::X, Vec2::Y] {
            let arm = arm * (6.4 * k);
            sc.paint
                .line_segment([center - arm, center + arm], Stroke::new(2. * k, color));
        }
    }

    fn track(&self, sc: &Scene<'_>, i: usize, ink: Color32) {
        let lane = &self.lanes[i];
        let Some(head) = lane.head else {
            return;
        };
        let tip = self.node(head);
        if let Some(base) = lane.fork {
            let start = self.node(base);
            let blank = base == head;
            let end = if blank { self.add(i) } else { tip };
            let x = start.x + self.fork_gap(i, base);
            route(
                sc,
                &[start, pos2(x, start.y), pos2(x, end.y), end],
                ink,
                blank,
            );
        } else if let Some(n) = self.commits.iter().position(|c| c.lane == i)
            && n != head
        {
            route(sc, &[self.node(n), tip], ink, false);
        }
    }

    // Spread sibling forks inside the gap between two neighboring columns.
    // Take the outermost lane down first to avoid crossing the inner forks.
    fn fork_gap(&self, i: usize, base: usize) -> f32 {
        let row = self.commits[base].lane;
        let siblings = self
            .lanes
            .iter()
            .enumerate()
            .filter(|(j, l)| l.fork == Some(base) && (*j < row) == (i < row));
        let mut farther = 0;
        let mut total = 0;
        for (other, _) in siblings {
            total += 1;
            farther += usize::from(other.abs_diff(row) > i.abs_diff(row));
        }
        let spread = (total - 1) as f32;
        let gutter = self.pitch() * 0.22;
        self.pitch() * 0.5 + (farther as f32 - spread * 0.5) * (gutter / spread.max(1.)).min(9.)
    }

    fn crossing(&self, sc: &Scene<'_>, inks: &[Color32], source: usize, dest: usize) {
        let a = self.node(source);
        let b = self.node(dest);
        let x = b.x - self.pitch() * 0.5;
        if let Some(lane) = self.commits[dest].merged_lane {
            // A named but still empty lane inherits a tip from another row.
            // Start on the lane that the merge command actually references.
            let start = pos2(a.x, y(lane));
            route(
                sc,
                &[start, pos2(x, start.y), pos2(x, b.y), b],
                inks[lane],
                false,
            );
            return;
        }
        let ink = inks[self.commits[source].lane];
        if dest == source + 1 {
            route(sc, &[a, pos2(x, a.y), pos2(x, b.y), b], ink, true);
            return;
        }
        // A pick can jump over later commits. Leave the node at an angle
        // clear of any existing fork and use the gutter between rows.
        let sign = (b.y - a.y).signum();
        let gutter = a.y + sign * (ROW * 0.46);
        let left = a.x + self.pitch() * 0.36;
        let offset = vec2(15., sign * 14.);
        route(
            sc,
            &[
                a,
                a + offset,
                pos2(left, a.y + offset.y),
                pos2(left, gutter),
                pos2(x, gutter),
                pos2(x, b.y - offset.y),
                b - offset,
                b,
            ],
            ink,
            true,
        );
    }

    fn commit_mark(&self, sc: &Scene<'_>, i: usize, ink: Color32, hover: bool) {
        let c = &self.commits[i];
        let pt = sc.xy(self.node(i));
        let k = sc.scale();
        let selected = self.selected == Pick::from(i);
        if selected || hover {
            sc.paint.circle(
                pt,
                17. * k,
                ink.gamma_multiply(0.2),
                Stroke::new(if selected { 2.2 } else { 1. }, ink),
            );
        }
        glyph(sc, pt, c, ink);
        if k < 0.32 {
            return;
        }
        let width = (self.pitch() * 0.80) * k;
        let fg = if selected {
            ink
        } else {
            sc.colors.text_primary
        };
        sc.fitted_text(
            pt + vec2(0., 30. * k),
            short(&c.caption(), (self.pitch() / 7.) as usize),
            fg,
            14.5,
            width,
        );
        if let Some(tag) = c.data.tags.first() {
            let text = if c.cmd.tags().next().is_none() {
                let src = &self.commits[c.parents[1]];
                format!("← {}", short(&src.caption(), 7))
            } else if c.data.tags.len() > 1 {
                format!("{} +{}", short(tag, 5), c.data.tags.len() - 1)
            } else {
                short(tag, 10)
            };
            let center = pt - vec2(0., 31. * k);
            let w = (text.chars().count() as f32 * 7. + 15.).min(self.pitch() * 0.80);
            let rect = Rect::from_center_size(center, vec2(w, 19.) * k);
            let fill = sc.colors.recessed.lerp_to_gamma(ink, 0.17);
            sc.paint.rect_filled(rect, 4., fill);
            sc.fitted_text(
                center,
                text,
                trace_ink(fill, ink),
                12.,
                rect.width() - 6. * k,
            );
        }
    }
}

fn glyph(sc: &Scene<'_>, pt: Pos2, c: &Commit, ink: Color32) {
    let k = sc.scale();
    let p = &sc.paint;
    let bg = sc.colors.recessed;
    if c.data.commit_type == PICK {
        p.circle_filled(pt, 12. * k, ink);
        for dx in [-4., 4.] {
            let cherry = pt + vec2(dx, 3.) * k;
            p.line_segment([pt + vec2(1., -7.) * k, cherry], Stroke::new(1.5 * k, bg));
            p.circle_filled(cherry, 3.1 * k, bg);
        }
        return;
    }
    let merge = c.data.commit_type == MERGE;
    if c.style() == 2 {
        p.rect_filled(Rect::from_center_size(pt, Vec2::splat(22. * k)), 2., ink);
    } else {
        p.circle_filled(pt, 11. * k, ink);
    }
    if merge {
        p.circle_filled(pt, 7. * k, bg);
    }
    if c.style() == 1 {
        for sign in [-1., 1.] {
            let d = vec2(1., sign) * (4.6 * k);
            p.line_segment(
                [pt - d, pt + d],
                Stroke::new(2.4 * k, if merge { ink } else { bg }),
            );
        }
    }
}

/// Round orthogonal turns, clipping distant runs before generating dashes.
/// Outside elbows stay offscreen even when zoomed into a very long history.
fn route(sc: &Scene<'_>, points: &[Pos2], ink: Color32, dashed: bool) {
    let k = sc.scale();
    let stroke = Stroke::new((k * if dashed { 2.3 } else { 4.2 }).max(1.), ink);
    let clip = sc.r.expand(24. * k);
    let pts: Vec<_> = points.iter().map(|&p| clip.clamp(sc.xy(p))).collect();
    if !sc.r.intersects(Rect::from_points(&pts)) {
        return;
    }
    let mut path = vec![pts[0]];
    for corner in pts.windows(3) {
        let (before, p, after) = (corner[0], corner[1], corner[2]);
        let radius = (k * 17.).min(0.48 * p.distance(before).min(p.distance(after)));
        let a = (before - p).normalized() * radius;
        let b = (after - p).normalized() * radius;
        for n in 0..=6 {
            let t = n as f32 / 6.;
            path.push(p + a * (1. - t).powi(2) + b * t * t);
        }
    }
    path.push(pts[pts.len() - 1]);
    // Use the canvas background to separate crossing tracks. Only nodes
    // connect the tracks, never an intersection between unrelated lanes.
    if pts.len() > 2 {
        sc.paint.add(Shape::line(
            path.clone(),
            Stroke::new(stroke.width + k * 4.6, sc.colors.recessed),
        ));
    }
    if dashed {
        sc.paint.extend(Shape::dashed_line(&path, stroke, 6., 4.));
    } else {
        sc.paint.add(Shape::line(path, stroke));
    }
}
