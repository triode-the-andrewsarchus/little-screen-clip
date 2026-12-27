use super::*;
use ButtonRole::{Destructive, Secondary};

fn entry(ui: &mut Ui, draft: &mut String, hint: &str, focus: bool) -> bool {
    let mut text = egui::TextEdit::singleline(draft)
        .hint_text(hint)
        .char_limit(180)
        .desired_width(ui.available_width())
        .show(ui);
    if focus {
        clip_ui::ui_ext::focus_text(ui.ctx(), &mut text, draft.chars().count());
    }
    text.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

fn initial_actions(
    ui: &mut Ui,
    spec: &mut edit::NewStep,
    kind: Kind,
    adding: bool,
    focus: bool,
) -> bool {
    let (first, second) = match kind {
        Decision => ("Yes action", "No action"),
        Fork | Split => ("First path", "Second path"),
        Switch => ("Case one", "Case two"),
        _ => ("First action", ""),
    };
    let mut enter = false;
    if adding || kind.branches() {
        ui.small("Initial actions (optional)");
    }
    if adding {
        enter |= entry(ui, &mut spec.primary, first, focus);
    }
    if kind.branches() {
        enter |= entry(ui, &mut spec.secondary, second, !adding && focus);
    }
    enter
}

impl Activity {
    pub(super) fn popup(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        r: Rect,
    ) -> Option<String> {
        let form = self.tools.popup?;
        let rect = match form {
            Form::Add(gap, _) => self
                .map
                .slots
                .iter()
                .find(|slot| slot.gap == gap)
                .map(|slot| slot.rect),
            Form::Edit(target) => self.map.focus(target),
            Form::Wrap(i, _) | Form::Branch(i, _) => self.map.focus(Target::Step(i)),
        }?;
        let anchor = view.scene(ui, r, p).rect(rect);
        let mut open = true;
        let popup = egui::Popup::new(
            ui.scope_id().with("activity_form"),
            ui.ctx().clone(),
            anchor,
            ui.layer_id(),
        )
        .open_bool(&mut open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(255.);
            let focus = std::mem::take(&mut self.tools.fresh);
            match form {
                Form::Edit(target) => {
                    ui.strong(match target {
                        Target::Step(_) => "Edit step",
                        Target::Path(_) => "Edit path",
                    });
                    self.inputs(ui, s, p, view, target, focus)
                }
                Form::Add(..) | Form::Wrap(..) => self.new_step(ui, s, p, view, form, focus),
                Form::Branch(i, otherwise) => {
                    if self.branch_input(ui, p, self.flow.steps[i].kind, otherwise, focus) {
                        self.apply(
                            view,
                            self.flow.branch(s, i, otherwise, &self.tools.new_step),
                        )
                    } else {
                        None
                    }
                }
            }
        });
        if !open {
            self.cancel();
        }
        popup?.inner
    }

    fn choose_kind(&mut self, ui: &mut Ui, form: Form) -> (Kind, Option<Gap>) {
        let (mut kind, gap) = match form {
            Form::Add(gap, kind) => (kind, Some(gap)),
            Form::Wrap(_, kind) => (kind, None),
            Form::Edit(_) | Form::Branch(..) => unreachable!(),
        };
        let mut kinds = vec![
            Action, Decision, Fork, While, Repeat, Switch, Split, Group, Start, Stop, End,
        ];
        kinds.retain(|&k| gap.map_or(k.composite(), |g| self.flow.accepts(g, k)));
        let before = kind;
        ui.horizontal(|ui| {
            ui.strong(if gap.is_some() { "Insert" } else { "Wrap in" });
            egui::ComboBox::from_id_salt("kind")
                .selected_text(kind.name())
                .show_ui(ui, |ui| {
                    for k in kinds {
                        ui.selectable_value(&mut kind, k, k.name());
                    }
                });
        });
        if before != kind {
            self.tools.popup = Some(match form {
                Form::Wrap(i, _) => Form::Wrap(i, kind),
                Form::Add(gap, _) => Form::Add(gap, kind),
                Form::Edit(_) | Form::Branch(..) => unreachable!(),
            });
        }
        (kind, gap)
    }

    fn confirm(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        text: &str,
        valid: bool,
        enter: bool,
    ) -> bool {
        ui.horizontal(|ui| {
            let submit = action(ui, p, text, valid);
            if ui.add(Secondary.button("Cancel", p).compact()).clicked() {
                self.cancel();
                return false;
            }
            submit || (enter && valid)
        })
        .inner
    }

    fn branch_input(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        kind: Kind,
        otherwise: bool,
        focus: bool,
    ) -> bool {
        let prompt = match kind {
            Decision if !otherwise => Some("Condition"),
            Switch => Some("Case label"),
            _ => None,
        };
        ui.strong("Add path");
        let spec = &mut self.tools.new_step;
        let mut enter = prompt.is_some_and(|hint| entry(ui, &mut spec.label, hint, focus));
        enter |= entry(
            ui,
            &mut spec.primary,
            "First action (optional)",
            focus && prompt.is_none(),
        );
        let valid = (prompt.is_none() || edit::valid(&spec.label))
            && (spec.primary.is_empty() || edit::valid(&spec.primary));
        self.confirm(ui, p, "Add path", valid, enter)
    }

    fn new_step(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        form: Form,
        focus: bool,
    ) -> Option<String> {
        let (kind, gap) = self.choose_kind(ui, form);
        let spec = &mut self.tools.new_step;
        let mut enter = kind.needs_label() && entry(ui, &mut spec.label, kind.prompt(), focus);
        if kind.composite() {
            enter |= initial_actions(ui, spec, kind, gap.is_some(), focus && !kind.needs_label());
        }
        let valid = spec.valid(kind);
        if !valid && (!spec.label.is_empty() || !kind.needs_label()) {
            ui.small("Use balanced parentheses and no semicolons.");
        }
        let label = if gap.is_some() { "Insert" } else { "Wrap" };
        if self.confirm(ui, p, label, valid, enter) {
            let spec = &self.tools.new_step;
            let result = match self.tools.popup? {
                Form::Add(dest, _) => self.flow.insert(s, dest, kind, spec),
                Form::Wrap(i, _) => self.flow.wrap(s, i, kind, spec),
                _ => return None,
            };
            return self.apply(view, result);
        }
        None
    }

    fn inputs(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        target: Target,
        focus: bool,
    ) -> Option<String> {
        let fields = self.flow.fields(target);
        if fields.is_empty() {
            return None;
        }
        let mut changed = false;
        let mut enter = false;
        let mut valid = true;
        for (n, (field, value)) in fields.iter().zip(&mut self.tools.draft).enumerate() {
            ui.horizontal(|ui| {
                if fields.len() > 1 {
                    ui.label(field.name);
                }
                enter |= entry(ui, value, field.name, n == 0 && focus);
            });
            if s[field.span.clone()] != *value {
                changed = true;
                valid &= edit::valid(value);
            }
        }
        if !valid {
            ui.small("Use one line, balanced parentheses and no semicolons.");
        }
        let submit = if matches!(self.tools.popup, Some(Form::Edit(_))) {
            self.confirm(ui, p, "Apply", changed && valid, enter)
        } else {
            action(ui, p, "Apply", changed && valid) || changed && valid && enter
        };
        if submit {
            return self.apply(view, self.flow.change(s, target, &self.tools.draft));
        }
        None
    }

    pub(super) fn panel(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        if self.tools.popup.is_some() {
            ui.disable();
        }
        let p = panel.palette;
        let s = panel.source;
        let Some(target) = self.tools.selected else {
            self.overview(ui, s);
            return None;
        };
        let title = match target {
            Target::Step(i) => self.flow.steps[i].kind.name(),
            Target::Path(_) => "Path",
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(title);
            panel.line(ui, self.flow.head(target));
            if ui.add(Secondary.button("All steps", p).compact()).clicked() {
                self.select(s, None);
            }
        });
        self.tools.selected?;
        if let Some(change) = self.inputs(ui, s, p, panel.view, target, false) {
            return Some(change);
        }
        match target {
            Target::Step(i) => self.step_controls(ui, panel, i),
            Target::Path(j) => self.path_controls(ui, panel, j),
        }
    }

    fn overview(&mut self, ui: &mut Ui, s: &str) {
        ui.horizontal(|ui| {
            let title = self
                .flow
                .title
                .as_ref()
                .map_or("Activity", |r| &s[r.clone()]);
            ui.strong(short(title, 26));
            ui.weak(units(self.flow.steps.len(), "step"));
        });
        field(
            ui,
            &mut self.tools.search,
            "Find a step or lane",
            ui.available_width(),
        );
        let query = self.tools.search.to_lowercase();
        let mut found = false;
        for (i, step) in self.flow.steps.iter().enumerate() {
            let target = Target::Step(i);
            let name = self.flow.label(s, target);
            let lane = self.flow.lane(s, i).unwrap_or("");
            if !query.is_empty()
                && ![name, lane, step.kind.name()]
                    .iter()
                    .any(|v| v.to_lowercase().contains(&query))
            {
                continue;
            }
            found = true;
            let arm = &self.flow.paths[step.path];
            let prefix = arm.owner.map(|id| {
                let owner = &self.flow.steps[id];
                if !owner.kind.branches() {
                    return owner.kind.name().to_string();
                }
                let n = owner.arms.iter().position(|&j| j == step.path).unwrap();
                self.flow.arm_label(s, id, n)
            });
            let row = ui.horizontal(|ui| {
                if let Some(branch) = prefix {
                    ui.add_space(12.);
                    ui.weak(short(&branch, 10));
                } else if step.kind.composite() && !step.fields.is_empty() {
                    ui.weak(step.kind.name());
                }
                ui.selectable_label(false, short(name, 29))
                    .on_hover_text(name)
            });
            if row.inner.clicked() {
                self.select(s, Some(target));
                self.tools.reveal = true;
                break;
            }
        }
        if !found {
            ui.weak("No matching steps");
        }
    }

    fn branch_picker(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) {
        let s = panel.source;
        let mut picked = None;
        ui.horizontal_wrapped(|ui| {
            for (n, &j) in self.flow.steps[i].arms.iter().enumerate() {
                let caption = self.flow.arm_label(s, i, n);
                if ui
                    .add(
                        Secondary
                            .button(short(&caption, 14), panel.palette)
                            .compact(),
                    )
                    .clicked()
                {
                    picked = Some(Target::Path(j));
                }
            }
        });
        if picked.is_some() {
            self.select(s, picked);
            self.tools.reveal = true;
            return;
        }
        self.path_buttons(ui, panel, i);
    }

    fn step_controls(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let p = panel.palette;
        let s = panel.source;
        let step = &self.flow.steps[i];
        let kind = step.kind;
        if kind.branches() {
            self.branch_picker(ui, panel, i);
            if self.tools.selected != Some(Target::Step(i)) {
                return None;
            }
        }
        if kind == Action
            && let Some(edit) = self.style(ui, panel, i)
        {
            return Some(edit);
        }
        if self.flow.movable(i) {
            let change = ui
                .horizontal_wrapped(|ui| {
                    for (icon, tip, delta) in [
                        (Icon::ArrowUp, "Earlier", -1),
                        (Icon::ArrowDown, "Later", 1),
                    ] {
                        if ui
                            .add_enabled(
                                self.flow.adjacent(i, delta).is_some(),
                                Secondary.button_with_icon(Some(icon), "", p).compact(),
                            )
                            .on_hover_text(tip)
                            .clicked()
                        {
                            return self.adjacent(s, panel.view, i, delta);
                        }
                    }
                    if ui
                        .add(
                            Secondary
                                .button_with_icon(Some(Icon::Copy), "Duplicate", p)
                                .compact(),
                        )
                        .clicked()
                    {
                        return self.apply(panel.view, self.flow.duplicate(s, i));
                    }
                    if kind == Action && ui.add(Secondary.button("Wrap…", p).compact()).clicked()
                    {
                        self.open(Form::Wrap(i, Decision));
                    }
                    None
                })
                .inner;
            if change.is_some() {
                return change;
            }
        }
        if ui
            .add(
                Destructive
                    .button(
                        if self.tools.confirm {
                            "Remove entire block"
                        } else {
                            "Remove"
                        },
                        p,
                    )
                    .compact(),
            )
            .clicked()
        {
            return self.delete(s, panel.view, i);
        }
        None
    }

    fn path_buttons(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) {
        let step = &self.flow.steps[i];
        let missing = step.kind == Decision && !self.flow.otherwise(*step.arms.last().unwrap());
        let label = match step.kind {
            Decision => "Add else if…",
            Switch => "Add case…",
            _ => "Add path…",
        };
        ui.horizontal_wrapped(|ui| {
            if missing && action(ui, panel.palette, "Add else…", true) {
                self.open(Form::Branch(i, true));
            }
            if action(ui, panel.palette, label, true) {
                self.open(Form::Branch(i, false));
            }
        });
    }

    fn path_controls(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        j: usize,
    ) -> Option<String> {
        let arm = &self.flow.paths[j];
        let owner = arm.owner?;
        let p = panel.palette;
        let s = panel.source;
        let target = Target::Step(owner);
        if ui
            .add(
                Secondary
                    .button_with_icon(
                        Some(Icon::ArrowLeft),
                        short(self.flow.label(s, target), 22),
                        p,
                    )
                    .compact(),
            )
            .clicked()
        {
            self.select(s, Some(target));
            self.tools.reveal = true;
            return None;
        }
        if arm.items.is_empty()
            && self.flow.steps[owner].arms[0] != j
            && ui
                .add(Destructive.button("Remove path", p).compact())
                .clicked()
        {
            return self.apply(panel.view, self.flow.remove_path(s, j));
        }
        self.path_buttons(ui, panel, owner);
        None
    }
}
