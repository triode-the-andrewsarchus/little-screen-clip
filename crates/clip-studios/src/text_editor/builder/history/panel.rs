use super::*;
use clip_ui::buttons::{
    ButtonRole::{Destructive, Secondary},
    choice,
};

impl Surface for History {
    fn cancel(&mut self) {
        self.drag = None;
        self.note = None;
    }

    fn selected(&self) -> Option<Pick> {
        Some(self.selected)
    }

    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        self.restore(view);
        ui.add_space(5.);
        let edit = self.header(ui, s, p, view);
        ui.add_space(4.);
        self.plot(ui, s, p, view).or(edit)
    }

    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        match self.selected {
            Pick::Link(i) => self.lane_panel(ui, panel, i),
            Pick::Port(port) => self.commit_panel(ui, panel, port.node),
        }
    }
}

impl History {
    fn header(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            edit = self.title.show(ui, s, p, 18);
            let lane = self.lane(self.selected);
            if ui
                .add_enabled(
                    self.commits.len() < MAX_COMMITS,
                    Secondary.button("+ Commit", p).compact(),
                )
                .on_hover_text(format!("Commit at the tip of {}", self.lanes[lane].name))
                .clicked()
            {
                view.field_focus = Some(self.commits.len().into());
                edit = Some(self.commit(s, lane));
            }
            edit = self.branch_popup(ui, s, p, view).or(edit.take());
            ui.separator();
            ui.small("Output");
            let mut direction = self.direction.as_str();
            for (dir, hint) in [
                ("LR", "Left to right"),
                ("TB", "Top to bottom"),
                ("BT", "Bottom to top"),
            ] {
                if choice(ui, &mut direction, dir, dir)
                    .on_hover_text(hint)
                    .changed()
                {
                    edit = Some(replace(s, self.orientation.clone(), &format!(" {dir}:")));
                    match self.selected {
                        Pick::Link(i) => view.focus = Some(self.lanes[i].name.clone()),
                        Pick::Port(port) => view.field_focus = Some(port),
                    }
                }
            }
            ui.separator();
            view.controls(ui, p);
        });
        edit
    }

    fn branch_popup(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let response = ui
            .add_enabled(
                self.lanes.len() < MAX_BRANCHES,
                Secondary.button("+ Branch", p).compact(),
            )
            .on_hover_text("Branch from the selected commit or branch tip");
        egui::Popup::menu(&response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                let from = match self.selected {
                    Pick::Link(i) => &self.lanes[i].name,
                    Pick::Port(port) => &self.commits[port.node].caption(),
                };
                ui.strong(format!("Branch from {}", short(from, 22)));
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.draft.branch)
                        .hint_text("New branch name")
                        .char_limit(80)
                        .desired_width(220.),
                );
                if response.clicked() {
                    field.request_focus();
                }
                let name = self.draft.branch.trim();
                let problem = self.branch_problem(name);
                if let Some(reason) = problem
                    && !name.is_empty()
                {
                    ui.weak(reason);
                }
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if action(ui, p, "Create branch", problem.is_none()) || enter && problem.is_none() {
                    ui.close();
                    view.focus = Some(name.into());
                    return Some(self.fork(s, name));
                }
                None
            })?
            .inner
    }

    fn lane_panel(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let wide = ui.available_width() >= 850.;
        let mut edit = None;
        let mut jump = None;
        ui.horizontal_wrapped(|ui| {
            let lane = &self.lanes[i];
            let count = self.commits.iter().filter(|c| c.lane == i).count();
            ui.strong(short(&lane.name, 19)).on_hover_text(&lane.name);
            ui.small(units(count, "commit"));
            if let Some(cmd) = &lane.definition {
                panel.line(ui, cmd.line.clone());
            }
            if self.active == i {
                ui.weak("Checked out");
            } else if ui
                .add(Secondary.button("Check out", panel.palette).compact())
                .clicked()
            {
                edit = Some(self.step(panel.source, i, ""));
            }
            if lane.definition.is_some() {
                separate(ui, wide);
                edit = self.lane_actions(ui, panel, i, wide).or(edit.take());
            }
            separate(ui, wide);
            edit = self.destinations(ui, panel).or(edit.take());
            ui.end_row();
            jump = self.timeline(ui, panel.palette, i, wide);
        });
        if let Some(pick) = jump {
            self.select(pick);
            self.reveal = true;
        }
        edit
    }

    fn lane_actions(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
        wide: bool,
    ) -> Option<String> {
        let lane = &self.lanes[i];
        let p = panel.palette;
        let mut edit = None;
        let enter = entry(ui, &mut self.draft.name, "Branch name", 170.);
        let name = self.draft.name.trim();
        let ready = self.branch_problem(name);
        if action(ui, p, "Rename", ready.is_none()) || enter && ready.is_none() {
            panel.view.focus = Some(name.into());
            edit = Some(self.rename(panel.source, i, name));
        }
        if let Some(reason) = ready
            && name != lane.name
        {
            ui.weak(reason);
        }
        if self.lanes.len() > 2 && self.ranks.is_some() {
            separate(ui, wide);
            ui.small("Move lane");
            for (target, label) in [(i.saturating_sub(1), "Up"), (i + 1, "Down")] {
                let allowed = target > 0 && target < self.lanes.len();
                if ui
                    .add_enabled(allowed, Secondary.button(label, p).compact())
                    .on_hover_text("Shift-drag a branch name to change its order")
                    .clicked()
                {
                    edit = self.reorder(panel.source, i, target);
                    panel.view.focus = Some(lane.name.clone());
                }
            }
        }
        if let Some(changes) = self.remove_lane(panel.source, i)
            && ui
                .add(Destructive.button("Delete branch", p).compact())
                .clicked()
        {
            edit = Some(patches(panel.source, changes));
        }
        edit
    }

    fn timeline(&self, ui: &mut Ui, p: &AppPalette, i: usize, wide: bool) -> Option<Pick> {
        let lane = &self.lanes[i];
        let mut jump = None;
        if let Some(base) = lane.fork {
            ui.small("Forked from");
            jump = self.jump_button(ui, p, base);
        }
        if lane.head == lane.fork {
            ui.weak("Click + on this lane to add its first commit.");
            return jump;
        }
        if let Some(head) = lane.head {
            ui.small("Tip");
            jump = self.jump_button(ui, p, head).or(jump);
        }
        separate(ui, wide);
        ui.small("History");
        for (j, c) in self.commits.iter().enumerate() {
            if c.lane == i {
                jump = self.jump_button(ui, p, j).or(jump);
            }
        }
        jump
    }

    fn jump_button(&self, ui: &mut Ui, p: &AppPalette, i: usize) -> Option<Pick> {
        let label = self.commits[i].caption();
        ui.add(Secondary.button(short(&label, 14), p).compact())
            .on_hover_text(format!("{} · {label}", self.commits[i].data.branch))
            .clicked()
            .then(|| i.into())
    }

    fn destinations(&self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        if self.lanes.len() < 2 {
            ui.weak("Select a commit and choose + Branch to fork it.");
            return None;
        }
        let title = match self.selected {
            Pick::Link(_) => "Merge into",
            Pick::Port(_) => "Cherry-pick onto",
        };
        let mut edit = None;
        ui.small(title);
        for (i, lane) in self.lanes.iter().enumerate() {
            if self.lane(self.selected) == i {
                continue;
            }
            let valid = self.can_join(self.selected, i);
            let button = Secondary
                .button(short(&lane.name, 16), panel.palette)
                .compact();
            if ui
                .add_enabled(valid.is_ok(), button)
                .on_disabled_hover_text(valid.err().unwrap_or_default())
                .on_hover_text(&lane.name)
                .clicked()
            {
                edit = self.join(panel.source, self.selected, i).ok();
                panel.view.field_focus = Some(self.commits.len().into());
            }
        }
        edit
    }

    fn commit_panel(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let wide = ui.available_width() >= 960.;
        let p = panel.palette;
        let mut jump = None;
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            let c = &self.commits[i];
            ui.strong(format!("{} {}", c.kind(), i + 1));
            if ui
                .add(Secondary.button(short(&c.data.branch, 16), p).compact())
                .clicked()
            {
                jump = Some(Pick::Link(c.lane));
            }
            panel.line(ui, c.cmd.line.clone());
            ui.end_row();
            let enter = self.draft.fields(ui, p, c, wide);
            edit = self.commit_actions(ui, panel, i, enter);
            ui.end_row();
            jump = self.parents(ui, p, i, wide).or(jump);
            if self.commits[i].data.commit_type != PICK {
                if !self.commits[i].parents.is_empty() {
                    separate(ui, wide);
                }
                edit = self.destinations(ui, panel).or(edit.take());
            }
        });
        if let Some(pick) = jump {
            self.select(pick);
            self.reveal = true;
        }
        edit
    }

    fn commit_actions(
        &self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
        enter: bool,
    ) -> Option<String> {
        let c = &self.commits[i];
        let update = self.update(panel.source, i);
        let apply = action(ui, panel.palette, "Apply", matches!(update, Ok(Some(_))));
        if ui
            .add_enabled(
                self.leaf(i),
                Destructive.button("Delete", panel.palette).compact(),
            )
            .on_disabled_hover_text("A later commit or branch depends on this commit.")
            .clicked()
        {
            panel.view.focus = Some(c.data.branch.clone());
            return Some(replace(panel.source, c.cmd.deletion(panel.source), ""));
        }
        match update {
            Ok(Some(changes)) if enter || apply => {
                panel.view.field_focus = Some(i.into());
                Some(patches(panel.source, changes))
            }
            Err(reason) => {
                ui.weak(reason);
                None
            }
            _ => None,
        }
    }

    fn parents(&mut self, ui: &mut Ui, p: &AppPalette, i: usize, wide: bool) -> Option<Pick> {
        let c = &self.commits[i];
        if c.parents.is_empty() {
            return None;
        }
        let mut jump = None;
        ui.small(if c.data.commit_type == MERGE {
            "Parents"
        } else {
            "Parent"
        });
        for (n, &parent) in c.parents.iter().enumerate() {
            if n == 1 && c.data.commit_type == PICK {
                ui.small("Picked from");
            }
            jump = self.jump_button(ui, p, parent).or(jump);
        }
        if c.data.commit_type == MERGE {
            separate(ui, wide);
            ui.small("Pick base");
            for (n, &parent) in c.parents.iter().enumerate() {
                let label = self.commits[parent].caption();
                choice(ui, &mut self.draft.parent, n, short(&label, 12)).on_hover_text(format!(
                    "Use {label} as parent when cherry-picking this merge"
                ));
            }
        }
        jump
    }
}

fn separate(ui: &mut Ui, wide: bool) {
    if wide {
        ui.separator();
    } else {
        ui.end_row();
    }
}

fn entry(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> bool {
    let field = ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .char_limit(120)
            .desired_width(width),
    );
    field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

impl Draft {
    fn fields(&mut self, ui: &mut Ui, p: &AppPalette, c: &Commit, wide: bool) -> bool {
        let mut enter = false;
        if c.data.commit_type != PICK {
            ui.small("ID");
            let width = if wide {
                140.
            } else {
                (ui.available_width() - 40.).clamp(105., 300.)
            };
            enter |= entry(ui, &mut self.name, "Automatic commit ID", width);
            if c.data.commit_type != MERGE {
                if !wide {
                    ui.end_row();
                }
                enter |= entry(
                    ui,
                    &mut self.message,
                    "Commit message",
                    if wide { 180. } else { width + 19. },
                );
            }
            separate(ui, wide);
            for (index, label) in ["Normal", "Reverse", "Highlight"].into_iter().enumerate() {
                choice(ui, &mut self.style, index, label);
            }
            separate(ui, wide);
        }
        if self.tags.is_empty() {
            self.tags.push(String::new());
        }
        for tag in &mut self.tags {
            enter |= entry(ui, tag, "Tag", 142.);
        }
        if ui
            .add_enabled(
                self.tags.len() < MAX_TAGS,
                Secondary.button("+ Tag", p).compact(),
            )
            .clicked()
        {
            self.tags.push(String::new());
        }
        enter
    }
}
