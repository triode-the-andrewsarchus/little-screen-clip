//! Details of an individual kernel entry, based solely on the pinned observation.
use super::{Document, Fact, Focus, Outcome, WorkbenchColors, visual};
use egui::{RichText, Ui};
use std::borrow::Cow;

impl Fact {
    /// Keep the original text for Fields, search, and copying. The selected
    /// attribute has room below it for separate options and constraints.
    pub fn attribute_value(&self) -> Cow<'_, str> {
        if let Some(names) = self.security_modules() {
            return match names.count() {
                0 => "No security modules reported".into(),
                1 => "1 active security module".into(),
                n => format!("{n} active security modules").into(),
            };
        }
        let reading = self.current_value();
        if !self.retained
            && self.outcome == Outcome::Observed
            && matches!(
                self.label.as_str(),
                "Local CPU bandwidth limit" | "Local hard memory limit" | "Local task limit"
            )
        {
            return reading
                .strip_suffix(" (ancestor constraints may apply)")
                .unwrap_or(reading)
                .into();
        }
        reading.into()
    }

    pub(super) fn check_order(&self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        let Some(names) = self.security_modules() else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 16.;
            ui.colored_label(c.text_secondary, "Check order");
            for (n, name) in names.enumerate() {
                if ui
                    .link(format!("{}  {name}", n + 1))
                    .on_hover_text("Show the complete list in Fields")
                    .clicked()
                {
                    focus.query.clone_from(&self.label);
                }
            }
        });
        ui.weak("The kernel checks these built-in security hooks in the order shown.");
    }
}

pub(super) fn permissions(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let Some(mode) = doc.interface_fact("Permissions") else {
        return;
    };
    let (caption, meaning) = if doc.interface_directory {
        ("Directory mode", "directory search")
    } else {
        ("File mode", "execute")
    };
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{caption}  {}", mode.display_value()));
            if let Some(owner) = doc.interface_fact("Owner") {
                ui.colored_label(c.text_secondary, "Owner · UID:GID");
                if ui
                    .link(owner.display_value())
                    .on_hover_text("Show owner in Fields")
                    .clicked()
                {
                    focus.query = "Owner".into();
                }
            }
        });
        if let Some(bits) = mode.mode_bits() {
            let values = ["Owner", "Group", "Others"]
                .into_iter()
                .zip(bits.split_ascii_whitespace())
                .map(|(name, value)| (name, value, "Permissions"))
                .collect::<Vec<_>>();
            visual::metrics(ui, c, focus, &values);
        }
        ui.colored_label(c.text_secondary, format!("Mode bits describe read, write and {meaning} permissions. Effective access may differ."));
    });
}

impl Document {
    /// A convenience link must resolve to the same mounted parent as the observation.
    pub(super) fn containing_object(&self) -> Option<&crate::system::Relation> {
        let path = self.path.parent()?;
        let source = self.interface_context?;
        self.relations.iter().find(|r| {
            r.target == path
                && r.directory
                && r.system
                && r.context.is_some_and(|target| {
                    target.kind == self.kind && source.object.same_hierarchy_mount(target.object)
                })
        })
    }
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(fact) = doc.selected_fact() else {
        return false;
    };
    fact.check_order(ui, c, focus);
    if let Some(raw) = fact.raw.as_deref()
        && !matches!(fact.semantic, Some(super::Value::Selection { .. }))
        && !fact.retained
        && fact.outcome == Outcome::Observed
        && Some(raw) != fact.value.as_deref()
        && raw.chars().count() <= 90
    {
        ui.horizontal_wrapped(|ui| {
            ui.weak("Raw value");
            ui.add(
                egui::Label::new(RichText::new(raw).monospace())
                    .wrap()
                    .selectable(true),
            );
        });
    }
    if let Some(parent) = doc.containing_object() {
        let name = parent
            .target
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        ui.horizontal_wrapped(|ui| {
            ui.weak("Containing object");
            focus.link(ui, doc, &parent.target, &format!("Inspect {name}"));
        });
    }
    permissions(ui, doc, c, focus);
    if let Some(note) = doc.reading("Passive inspection policy") {
        ui.colored_label(c.text_secondary, note);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::model::Value;

    #[test]
    fn missing_or_old_settings_cannot_describe_the_active_configuration() {
        let mut f = Fact::text(
            "Kernel lockdown selection",
            "[integrity] confidentiality",
            "/sys/kernel/security/lockdown".into(),
        );
        f.semantic = Some(Value::Selection {
            selected: Some("integrity".into()),
            available: vec!["integrity".into(), "confidentiality".into()],
        });
        assert!(f.explanation().unwrap().starts_with("Integrity mode"));
        f.retained = true;
        assert!(f.explanation().is_none());
        f.label = "Kernel-reported security modules".into();
        f.value = Some("alpha,beta".into());
        f.semantic = None;
        assert!(f.security_modules().is_none());
        f.retained = false;
        f.outcome = Outcome::Truncated;
        assert!(f.security_modules().is_none());
    }
}
