//! Replace a run of bends without replacing the enclosing geometry. Preserve
//! terminal waypoint nodes, coordinates in parent space, and decorated points.
use super::*;

impl Waypoint {
    pub(super) fn delete(&self) -> Option<Patch> {
        self.plain.then(|| (self.span.clone(), String::new()))
    }
}

impl Link {
    pub(in crate::text_editor::builder::layout) fn endpoints(&self) -> Option<[usize; 2]> {
        Some([self.from?, self.to?])
    }

    pub(in crate::text_editor::builder::layout) fn reattachable(&self) -> bool {
        match self.route {
            Route::Explicit { .. } => self.endpoints().is_some() && !self.remove.is_empty(),
            Route::Draw { .. } => self.bindings.is_some(),
            Route::Uml { .. } => true,
        }
    }

    fn replace_path(&self, edits: &mut Vec<Patch>, path: &[Pos2]) -> Option<()> {
        let end = self.base.len() - 1;
        let last = path.len() - 1;
        let (bends, origin) = match &self.route {
            Route::Uml { .. } => {
                self.changed_points(edits, path);
                return Some(());
            }
            Route::Draw { bends, origin, .. } => (bends.as_slice(), *origin),
            Route::Explicit { points, .. } => {
                put_pair(edits, &points[0].xy, self.base[0], path[0]);
                put_pair(edits, &points[end].xy, self.base[end], path[last]);
                (&points[1..end], Vec2::ZERO)
            }
        };
        let middle = &path[1..last];
        for (k, pt) in bends.iter().enumerate() {
            if let Some(new) = middle.get(k) {
                put_pair(edits, &pt.xy, self.base[k + 1] - origin, *new - origin);
            } else {
                edits.push(pt.delete()?);
            }
        }
        if middle.len() > bends.len() {
            edits.push(self.add(end, &middle[bends.len()..])?);
        }
        if let Some(label) = &self.label_box {
            let old = canvas::link_label("x", &self.base)?.center();
            let new = canvas::link_label("x", path)?.center();
            label.change(edits, label.rect.translate(new - old));
        }
        Some(())
    }

    /// Rebind changed semantic references. A reversed BPMN edge can insert
    /// an incoming reference exactly where its outgoing reference starts.
    /// Schedule deletions first so edits at this shared offset remain safe.
    fn bind(&self, plan: &Layout, next: [usize; 2], edits: &mut Vec<Patch>) -> Option<()> {
        let Some(bindings) = &self.bindings else {
            return Some(());
        };
        let old = self.endpoints()?;
        let explicit = !self.dashed
            && plan
                .process
                .as_ref()
                .is_some_and(|p| p.refers_to_flows(&plan.shapes[old[0]]));
        let changed = || (0..2).filter(|&k| old[k] != next[k]);
        if explicit {
            for k in changed() {
                let prev = &plan.shapes[old[k]].source;
                for r in self
                    .remove
                    .iter()
                    .skip(2)
                    .filter(|r| prev.contains(&r.start))
                {
                    edits.push((r.clone(), String::new()));
                }
            }
        }
        for k in changed() {
            let to = &plan.shapes[next[k]];
            edits.push((bindings[k].clone(), escape(&to.id)));
            if explicit {
                edits.push(to.anchors.as_ref()?.reference(&self.id, k == 1));
            }
        }
        Some(())
    }
}

impl Layout {
    /// A UXF connector may terminate in open space. During a drag use the
    /// same snapped point or contacted border for feedback and installation.
    pub(in crate::text_editor::builder::layout) fn free_path(
        &self,
        index: usize,
        side: usize,
        point: Pos2,
    ) -> Option<Vec<Pos2>> {
        let line = &self.links[index];
        let hit = self.shape_at(point);
        if self.format != Format::Umlet || hit.is_some() && line.endpoints().is_some() {
            return None;
        }
        let mut path = line.base.clone();
        let end = side * (path.len() - 1);
        let neighbor = if side == 0 { 1 } else { end - 1 };
        path[end] = match hit {
            Some(i) => {
                let shape = &self.shapes[i];
                border(shape.rect(), path[neighbor], shape.kind)
            }
            None => self.tools.grid(point),
        };
        Some(path)
    }

    pub(in crate::text_editor::builder::layout) fn can_change_ends(
        &self,
        index: usize,
        [from, to]: [usize; 2],
    ) -> bool {
        let link = &self.links[index];
        if !link.reattachable() || !self.allowed(from, to) {
            return false;
        }
        if self.format != Format::Bpmn {
            return true;
        }
        // The semantic record belongs to a specific process or collaboration.
        // Retargeting never silently turns a sequence flow into a message.
        let owner = self.shapes[from].owner;
        if link.dashed {
            owner != self.shapes[to].owner
        } else {
            owner == self.shapes[to].owner
                && link.from.is_some_and(|i| self.shapes[i].owner == owner)
        }
    }

    pub(in crate::text_editor::builder::layout) fn reroute(
        &self,
        s: &str,
        index: usize,
        ends: [usize; 2],
        direct: bool,
    ) -> Option<String> {
        let line = &self.links[index];
        let mut edits = vec![];
        if line.endpoints()? != ends {
            if !self.can_change_ends(index, ends) {
                return None;
            }
            line.bind(self, ends, &mut edits)?;
        }
        let [from, to] = ends;
        if from == to {
            return None;
        }
        let (a, b) = (&self.shapes[from], &self.shapes[to]);
        let path = if direct {
            vec![
                border(a.rect(), b.rect().center(), a.kind),
                border(b.rect(), a.rect().center(), b.kind),
            ]
        } else {
            self.connection_path(from, to, Some(index))
        };
        line.replace_path(&mut edits, &path)?;
        if let Some(Style::Mx(style)) = &line.style {
            let routing = if direct {
                "noEdgeStyle=1;".to_owned()
            } else {
                let ports = route::mx_ports(&path, a.rect(), b.rect());
                format!("edgeStyle=orthogonalEdgeStyle;{ports}")
            };
            edits.push(style::mx_route(style, &routing)?);
        }
        let result = patches(s, edits);
        (result != s).then_some(result)
    }
}
