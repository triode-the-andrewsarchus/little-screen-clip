//! Selection and route previews use the same world geometry as a commit.
use super::*;

impl Link {
    pub(super) fn ink(&self, hot: bool) -> Option<Color32> {
        if hot {
            return None;
        }
        self.style.as_ref()?.ink().and_then(color)
    }

    pub(super) fn annotations(&self, sc: &Scene, path: &[Pos2]) {
        let Some(Style::Ux(panel)) = &self.style else {
            return;
        };
        let last = path.len() - 1;
        for (key, a, b) in [("m1", path[0], path[1]), ("m2", path[last], path[last - 1])] {
            let Some(text) = panel.value(key) else {
                continue;
            };
            let direction = (b - a).normalized();
            let mut normal = direction.rot90();
            if normal.y > 0. || (normal.y == 0. && normal.x < 0.) {
                normal = -normal;
            }
            let center = a + direction * 24. + normal * 13.;
            sc.fitted_text(
                sc.xy(center),
                short(&text, 8),
                sc.colors.text_primary,
                12.,
                44. * sc.scale(),
            );
        }
    }
}

impl Layout {
    pub(super) fn terminals(&self, sc: &Scene, index: usize) {
        let line = &self.links[index];
        if !line.reattachable() {
            return;
        }
        let path = line.project(&self.shapes, None, line.base.clone());
        for &pt in [&path[0], &path[path.len() - 1]] {
            let at = sc.xy(pt);
            sc.paint.circle(
                at,
                6.,
                sc.colors.recessed,
                Stroke::new(2., sc.colors.accent),
            );
            sc.paint.circle_filled(at, 2.5, sc.colors.accent);
        }
    }

    pub(super) fn feedback(&self, sc: &Scene, cursor: Option<Pos2>, place: Option<Kind>) {
        if let Some(kind) = place
            && let Some(pt) = cursor
        {
            let corner = self.tools.grid(pt - self.tools.initial_size(kind) * 0.5);
            let bounds = Rect::from_min_size(corner, self.tools.initial_size(kind));
            let ink = self.destination_hint(sc, bounds, None);
            symbol(
                sc,
                sc.rect(bounds),
                kind,
                ink.gamma_multiply(0.17),
                Stroke::new(2., ink),
                None,
            );
            return;
        }
        if let Some((i, bounds)) = self.tools.moving() {
            self.destination_hint(sc, bounds, Some(&self.shapes[i]));
            return;
        }
        let keyboard = self.tools.target.map(|i| self.shapes[i].rect().center());
        let Some(pt) = keyboard.or(cursor) else {
            return;
        };
        match self.tools.drag {
            Some(Drag::Reattach(i, side)) => self.rewire_hint(sc, i, side, pt),
            Some(Drag::Join(i)) => self.join_hint(sc, i, pt),
            _ => {
                if let Some(i) = self.tools.connect {
                    self.join_hint(sc, i, pt);
                }
            }
        }
    }

    fn destination_hint(&self, sc: &Scene, bounds: Rect, own: Option<&Shape>) -> Color32 {
        let valid = self
            .process
            .as_ref()
            .is_none_or(|p| p.drop_allowed(&self.shapes, own, bounds));
        if !valid {
            mark(sc, bounds, sc.colors.danger);
            return sc.colors.danger;
        }
        if let Some(frame) = self.container_at(bounds.center(), own)
            && frame.rect().contains_rect(bounds)
            && frame
                .frame
                .is_some_and(|f| !f.band(frame.rect()).intersects(bounds))
            && own.is_none_or(|v| v.frame.is_none())
        {
            mark(sc, frame.rect(), sc.colors.success);
        }
        sc.colors.accent
    }

    fn rewire_hint(&self, sc: &Scene, i: usize, side: usize, pt: Pos2) {
        let line = &self.links[i];
        if let Some(path) = self.free_path(i, side, pt) {
            sc.line(&path, line.tips, true, true, None);
            return;
        }
        let Some(ends) = line.endpoints() else { return };
        let anchor = ends[1 - side];
        let target = self.shape_at(pt);
        let path = if let Some(j) = target
            && let Some([a, b]) = self.candidate(i, side, j)
        {
            mark(sc, self.shapes[j].rect(), sc.colors.success);
            self.connection_path(a, b, Some(i))
        } else {
            if let Some(j) = target
                && j != ends[side]
            {
                mark(sc, self.shapes[j].rect(), sc.colors.danger);
            }
            let shape = &self.shapes[anchor];
            let mut free = vec![link::border(shape.rect(), pt, shape.kind), pt];
            if side == 0 {
                free.reverse();
            }
            free
        };
        sc.line(&path, line.tips, true, true, None);
    }

    fn join_hint(&self, sc: &Scene, i: usize, pt: Pos2) {
        let a = &self.shapes[i];
        let target = self.shape_at(pt);
        let path = if let Some(j) = target
            && self.can_link(i, j)
        {
            mark(sc, self.shapes[j].rect(), sc.colors.success);
            self.connection_path(i, j, None)
        } else {
            if let Some(j) = target
                && i != j
            {
                mark(sc, self.shapes[j].rect(), sc.colors.danger);
            }
            vec![link::border(a.rect(), pt, a.kind), pt]
        };
        sc.line(&path, [Tip::Line, Tip::Arrow], true, true, None);
    }
}

fn mark(sc: &Scene, r: Rect, ink: Color32) {
    sc.paint.rect(
        sc.rect(r).expand(4.),
        5.,
        ink.gamma_multiply(0.06),
        Stroke::new(2., ink),
        StrokeKind::Outside,
    );
}
