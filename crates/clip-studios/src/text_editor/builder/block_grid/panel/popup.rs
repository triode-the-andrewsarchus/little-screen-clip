use super::*;

impl Blocks {
    fn confirm_remove(&mut self, ui: &mut Ui, p: &AppPalette, pick: Pick) -> Option<Command> {
        ui.strong("Remove this block?");
        ui.label("This also removes its contents and attached links.");
        ui.horizontal(|ui| {
            if ui.add(Secondary.button("Cancel", p).compact()).clicked() {
                self.cancel()
            }
            ui.add(Destructive.button("Remove", p).compact())
                .clicked()
                .then_some(Command::Delete(pick))
        })
        .inner
    }

    fn new_options(&mut self, ui: &mut Ui, p: &AppPalette, at: Place, new: New) -> Option<usize> {
        let t = &mut self.tools;
        if let New::Shape(k) = new
            && let Some(next) = palette(ui, p, STENCILS[k].key)
        {
            let new = New::Shape(next);
            if t.edit == STENCILS[k].label {
                t.edit = new.title().to_owned()
            }
            t.form = Some(Form::Add(at, new));
        }
        let parent = &self.grid.items[at.parent(&self.grid)];
        let max = parent.cols.unwrap_or(MAX_COLUMNS);
        ui.horizontal(|ui| {
            if let Some(n) = counter(
                ui,
                p,
                if new == New::Gap { "Cells" } else { "Span" },
                t.span,
                1,
                max,
            ) {
                t.span = n;
            }
        });
        if !matches!(new, New::Shape(_)) {
            return None;
        }
        let crossing = self
            .map
            .slots
            .iter()
            .find(|slot| slot.place == at)?
            .crossing?;
        let edge = &self.grid.links[crossing].data;
        ui.checkbox(
            &mut t.split,
            format!(
                "Split {} → {}",
                short(&edge.start, 12),
                short(&edge.end, 12)
            ),
        );
        t.split.then_some(crossing)
    }

    fn prompt(&mut self, ui: &mut Ui, p: &AppPalette, form: Form) -> Option<Command> {
        if let Form::Remove(pick) = form {
            return self.confirm_remove(ui, p, pick);
        }
        let gap = matches!(form, Form::Add(_, New::Gap));
        let t = &mut self.tools;
        let (title, action_name) = match form {
            Form::Add(_, new) => (format!("Place {}", new.title().to_lowercase()), "Place"),
            Form::Label(Pick::Link(_)) => ("Link label".into(), "Apply"),
            _ => ("Block label".into(), "Apply"),
        };
        ui.strong(title);
        let entered = !gap
            && text_field(
                ui,
                &mut t.edit,
                "Label",
                &mut t.fresh,
                ui.available_width(),
                200,
            );
        let split = match form {
            Form::Add(at, new) => self.new_options(ui, p, at, new),
            _ => None,
        };
        let t = &mut self.tools;
        let valid = form.accepts(&t.edit);
        if !valid {
            ui.small("Use one line without double quotes.");
        }
        let submitted = ui
            .horizontal(|ui| {
                let chosen = action(ui, p, action_name, valid);
                if ui.add(Secondary.button("Cancel", p).compact()).clicked() {
                    t.clear()
                }
                chosen || valid && entered
            })
            .inner;
        if !submitted {
            return None;
        }
        match t.form? {
            Form::Label(pick) => Some(Command::Label(pick, t.edit.clone())),
            Form::Add(at, new) => Some(Command::Add(at, new, t.edit.clone(), t.span, split)),
            Form::Remove(_) => None,
        }
    }

    pub(in super::super) fn popup(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        view: &mut View,
        r: Rect,
    ) -> Option<String> {
        let form = self.tools.form?;
        let region = match form {
            Form::Add(place, _) => self.place_rect(place)?,
            Form::Label(pick) | Form::Remove(pick) => self.map.focus(pick),
        };
        let mut anchor = view.scene(ui, r, p).rect(region).intersect(r);
        if anchor.is_negative() {
            anchor = Rect::from_center_size(r.center(), Vec2::ZERO)
        }
        let mut open = true;
        let popup = drawing::edit_popup(ui, anchor, &mut open).show(|ui| {
            ui.set_width(300.);
            self.prompt(ui, p, form)
        });
        if !open {
            self.cancel()
        }
        self.execute(s, view, popup?.inner?)
    }
}

impl Form {
    fn accepts(self, text: &str) -> bool {
        match self {
            Self::Add(_, New::Gap) => true,
            Self::Label(Pick::Link(_)) => text.is_empty() || edit::valid(text),
            _ => edit::valid(text),
        }
    }
}
