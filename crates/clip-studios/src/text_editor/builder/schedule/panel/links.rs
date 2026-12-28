use super::*;

impl Schedule {
    pub(super) fn links(
        &mut self,
        ui: &mut Ui,
        panel: &drawing::Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let (s, p) = (panel.source, panel.palette);
        let job = &self.jobs[i];
        ui.strong(short(job.label(), 46));
        let blocked = self.reachable(i);
        let mut jump = None;
        let mut edit = None;
        let mut add = None;
        let mut remove = None;
        for link in [Link::After, Link::Until] {
            let ids = link.ids(job);
            if let Some(k) = self.choose_link(ui, link, ids, &blocked) {
                add = Some((link, k));
            }
            let first = if link == Link::After {
                0
            } else {
                job.incoming().len()
            };
            for &k in &job.depends[first..first + ids.len()] {
                let other = &self.jobs[k];
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(false, short(other.label(), 24))
                        .on_hover_text(other.label())
                        .clicked()
                    {
                        jump = Some(k);
                    }
                    if ui
                        .add(Secondary.button("Detach", p).compact())
                        .on_hover_text("Keep the current date when the final dependency is removed")
                        .clicked()
                    {
                        remove = Some((link, k));
                    }
                });
            }
        }
        if !job.successors.is_empty() {
            ui.strong("Used by");
            for &k in &job.successors {
                let other = &self.jobs[k];
                if ui
                    .selectable_label(false, short(other.label(), 38))
                    .on_hover_text(other.label())
                    .clicked()
                {
                    jump = Some(k);
                }
            }
        }
        if let Some((link, k)) = remove {
            edit = self.detach(s, i, &self.jobs[k].task.id, link);
            if edit.is_none() {
                self.note = Some("That date is too precise for this date format.".into());
            }
        }
        if let Some((link, k)) = add {
            match self.attach(s, k, i, link) {
                Ok(next) => edit = Some(next),
                Err(e) => self.note = Some(e),
            }
        }
        if let Some(k) = jump {
            self.reveal(k);
            self.tab = Tab::Links;
        }
        edit
    }
    fn choose_link(
        &self,
        ui: &mut Ui,
        link: Link,
        ids: &[String],
        blocked: &[bool],
    ) -> Option<usize> {
        let mut selected = None;
        let add_label = if link == Link::After {
            "Add predecessor"
        } else {
            "End at task start"
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(link.title());
            ComboBox::from_id_salt(("add_dependency", link.title()))
                .selected_text(add_label)
                .show_ui(ui, |ui| {
                    for (k, other) in self
                        .jobs
                        .iter()
                        .enumerate()
                        .filter(|(k, j)| !blocked[*k] && !ids.contains(&j.task.id))
                    {
                        let name = format!(
                            "{} · {}",
                            short(other.label(), 25),
                            short(&other.task.id, 12)
                        );
                        if ui.selectable_label(false, name).clicked() {
                            selected = Some(k);
                        }
                    }
                })
                .response
                .on_hover_text(if link == Link::After {
                    "Start at the latest finish of all predecessors"
                } else {
                    "Replace this duration or end with the earliest start of these tasks"
                });
        });
        selected
    }
}
