//! Navigate the original element hierarchy and follow incoming/outgoing
//! connections while preserving the current camera and source selection.
use super::*;

impl Layout {
    pub(super) fn parent(&self, i: usize) -> Option<usize> {
        let shape = &self.shapes[i];
        let id = match &shape.placement {
            Some(p) => p.ancestors.first()?.as_str(),
            None => self.process.as_ref()?.parent(shape)?,
        };
        self.shapes.iter().position(|v| v.id == id)
    }

    pub(in crate::text_editor::builder::layout) fn tree(&self) -> Vec<(usize, usize)> {
        let mut children = vec![vec![]; self.shapes.len()];
        let mut stack = vec![];
        for i in (0..self.shapes.len()).rev() {
            match self.parent(i) {
                Some(parent) => children[parent].push(i),
                None => stack.push((i, 0)),
            }
        }
        let mut rows = Vec::with_capacity(self.shapes.len());
        while let Some((i, depth)) = stack.pop() {
            rows.push((i, depth));
            stack.extend(children[i].iter().map(|&j| (j, depth + 1)));
        }
        rows
    }

    pub(super) fn outline(&mut self, ui: &mut Ui) {
        outline_heading(ui, "shape", self.shapes.len(), self.links.len());
        let mut enter = false;
        if self.shapes.len() + self.links.len() >= 5 || !self.tools.search.is_empty() {
            let width = ui.available_width();
            enter = text_field(
                ui,
                &mut self.tools.search,
                "Find shape, connection or ID",
                &mut false,
                width,
                80,
            );
        }
        let query = self.tools.search.trim().to_lowercase();
        let matches = |s: &str| query.is_empty() || s.to_lowercase().contains(&query);
        let mut next = None;
        let mut first = None;
        for (i, depth) in self.tree() {
            let shape = &self.shapes[i];
            if ![shape.name(), shape.kind.title(), &shape.id]
                .into_iter()
                .any(matches)
            {
                continue;
            }
            let pick = Pick::Port(i.into());
            first.get_or_insert(pick);
            if outline_shape(ui, shape, depth) {
                next = Some(pick);
            }
        }
        for (i, line) in self.links.iter().enumerate() {
            let endpoint = |id: Option<usize>| id.map_or("Free", |j| self.shapes[j].name());
            let (a, b) = (endpoint(line.from), endpoint(line.to));
            if ![a, b, &line.caption.value, &line.id]
                .into_iter()
                .any(matches)
            {
                continue;
            }
            let pick = Pick::Link(i);
            first.get_or_insert(pick);
            let text = format!(
                "{}  →  {}    {}",
                short(a, 13),
                short(b, 13),
                short(&line.caption.value, 12)
            );
            if ui
                .selectable_label(false, text)
                .on_hover_text(format!("{a} → {b}   ·   {}", line.id))
                .clicked()
            {
                next = Some(pick);
            }
        }
        if first.is_none() {
            ui.small("No matching shapes or connections.");
        }
        if let Some(pick) = next.or(first.filter(|_| enter)) {
            self.jump(pick);
        }
    }

    pub(super) fn neighbors(&mut self, ui: &mut Ui, i: usize) {
        let mut next = None;
        if let Some(parent) = self.parent(i) {
            let v = &self.shapes[parent];
            if ui
                .selectable_label(
                    false,
                    format!("{}   ·   {}", v.kind.title(), short(v.name(), 24)),
                )
                .on_hover_text("Go to containing shape")
                .clicked()
            {
                next = Some(Pick::Port(parent.into()));
            }
        }
        if self.shapes[i].frame.is_some() {
            for j in (0..self.shapes.len()).filter(|&j| self.parent(j) == Some(i)) {
                if ui
                    .selectable_label(false, format!("↳   {}", short(self.shapes[j].name(), 32)))
                    .clicked()
                {
                    next = Some(Pick::Port(j.into()));
                }
            }
        }
        for (index, line) in self.links.iter().enumerate() {
            let (arrow, other) = if line.from == Some(i) {
                ("→", line.to)
            } else if line.to == Some(i) {
                ("←", line.from)
            } else {
                continue;
            };
            let Some(j) = other else { continue };
            ui.horizontal_wrapped(|ui| {
                let caption = if line.caption.value.is_empty() {
                    "Link".to_owned()
                } else {
                    short(&line.caption.value, 14)
                };
                if ui
                    .selectable_label(false, format!("{arrow}  {caption}"))
                    .on_hover_text("Select connection")
                    .clicked()
                {
                    next = Some(Pick::Link(index));
                }
                if ui
                    .selectable_label(false, short(self.shapes[j].name(), 24))
                    .on_hover_text("Go to shape")
                    .clicked()
                {
                    next = Some(Pick::Port(j.into()));
                }
            });
        }
        if let Some(pick) = next {
            self.jump(pick);
        }
    }
}

fn outline_shape(ui: &mut Ui, shape: &Shape, depth: usize) -> bool {
    let mut label = egui::RichText::new(short(shape.name(), 28));
    if shape.frame.is_some() {
        label = label.strong();
    }
    ui.horizontal(|ui| {
        if depth > 0 {
            ui.add_space(13. * depth.min(5) as f32);
        }
        let chosen = ui
            .selectable_label(false, label)
            .on_hover_text(format!("{}   ·   {}", shape.kind.title(), shape.id))
            .clicked();
        if shape.name() != shape.kind.title() {
            ui.small(shape.kind.title());
        }
        chosen
    })
    .inner
}
