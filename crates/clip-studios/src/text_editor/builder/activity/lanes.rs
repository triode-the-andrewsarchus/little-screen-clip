//! PlantUML changes a swimlane for the rest of the source. Assigning a
//! single action temporarily changes that context, then restores the prior
//! lane. Renaming deliberately touches every occurrence of that lane.
use super::*;
use std::collections::BTreeSet;

impl Flow {
    pub(super) fn lane<'a>(&self, s: &'a str, i: usize) -> Option<&'a str> {
        self.steps[i].lane.map(|n| &s[self.lanes[n].clone()])
    }

    pub(super) fn assign(&self, s: &str, i: usize, name: &str) -> edit::Edit {
        if !plain(name) || self.steps[i].kind != Action {
            return Err("Choose an action and enter a plain lane name.");
        }
        let nl = newline(s);
        let span = self.steps[i].span.clone();
        let Some(current) = self.lane(s, i) else {
            let first = self.steps[0].span.start;
            let directive = format!("|{name}|");
            let anchor = span.start + directive.len() + nl.len();
            return Ok((insert(s, first, &directive), Some(anchor.into())));
        };
        if name == current {
            return Err("This action is already in that lane.");
        }
        let prefix = &s[span.start..trimmed(s, span.clone()).start];
        let directive = format!("{prefix}|{name}|{nl}");
        let anchor = span.start + directive.len();
        let mut changes = vec![(span.start..span.start, directive)];
        let after = s[span.end..].trim_start();
        if !(after.starts_with('|') || after.is_empty() || after.starts_with("@enduml")) {
            changes.push((span.end..span.end, format!("{prefix}|{current}|{nl}")));
        }
        Ok((patches(s, changes), Some(anchor.into())))
    }

    pub(super) fn rename_lane(&self, s: &str, i: usize, name: &str) -> edit::Edit {
        let current = self.lane(s, i).ok_or("Select an action in a lane.")?;
        if !plain(name) || self.lanes.iter().any(|r| &s[r.clone()] == name) {
            return Err("Choose an unused plain lane name.");
        }
        let mut anchor = self.steps[i].span.start;
        let mut changes = Vec::new();
        for lane in self.lanes.iter().filter(|&r| &s[r.clone()] == current) {
            if lane.end <= self.steps[i].span.start {
                anchor = anchor + name.len() - lane.len();
            }
            changes.push((lane.clone(), name.to_owned()));
        }
        Ok((patches(s, changes), Some(anchor.into())))
    }
}

impl Activity {
    fn lane_menu(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let s = panel.source;
        let palette = panel.palette;
        let current = self.flow.lane(s, i);
        let label = current.map_or_else(
            || "Add swimlane".to_owned(),
            |name| format!("Lane   {}", short(name, 23)),
        );
        let button = ui.add(
            ButtonRole::Secondary
                .button_with_icon(Some(Icon::Layers), label, palette)
                .compact(),
        );
        let selected=egui::Popup::menu(&button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(250.);
                ui.strong(if current.is_some() {"Assign to lane"} else {"First swimlane"});
                let lanes=self.flow.lanes.iter().map(|r|&s[r.clone()]).collect::<BTreeSet<_>>();
                if lanes.is_empty() {
                    ui.label("The first lane includes all steps. Assign individual actions after adding it.");
                }
                for name in &lanes {
                    if ui.selectable_label(Some(*name)==current,*name).clicked() {
                        ui.close();
                        return Some(self.flow.assign(s,i,name));
                    }
                }
                field(ui,&mut self.tools.lane,"New lane name",ui.available_width());
                let name=self.tools.lane.trim();
                let valid=plain(name) && !lanes.contains(name);
                ui.horizontal(|ui|{
                    if action(ui,palette,"Add lane",valid) {
                        ui.close();
                        return Some(self.flow.assign(s,i,name));
                    }
                    if current.is_some() && ui.add_enabled(valid,ButtonRole::Secondary.button("Rename lane",palette).compact()).clicked() {
                        ui.close();
                        return Some(self.flow.rename_lane(s,i,name));
                    }
                    None
                }).inner
            }).and_then(|popup|popup.inner);
        if let Some(change) = selected {
            return self.apply(panel.view, change);
        }
        None
    }
    pub(super) fn style(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let mut shape = None;
        let lane = ui
            .horizontal_wrapped(|ui| {
                shape = self.flow.steps[i]
                    .style
                    .as_ref()?
                    .choose_shape(ui, panel.source);
                self.lane_menu(ui, panel, i)
            })
            .inner;
        if lane.is_some() {
            return lane;
        }
        let style = self.flow.steps[i].style.as_ref()?;
        let result = style.fill(ui, panel.source).or(shape)?;
        panel.view.field_focus = Some(self.flow.anchor(Target::Step(i)));
        Some(result)
    }
}
