//! Semantic action buttons with centrally chosen surfaces and contrast.
//!
//! Use these roles for ordinary application actions. Navigation belongs to
//! [`crate::ui_tabs::TabBar`]; parameter choices and toggles remain distinct.
use crate::icons::Icon;
use crate::ui_appearance::WorkbenchColors;
use crate::ui_ext::{self, StyledButton};
use little_clip_core::palette::AppPalette;

/// Selects an action's emphasis without exposing per-call color choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonRole {
    /// Emphasizes the main affirmative action in a group.
    Primary,
    /// Presents an ordinary action, including Cancel, Reset and navigation commands.
    Secondary,
    /// Identifies an action that deletes or replaces user content.
    Destructive,
}

impl ButtonRole {
    /// Creates a button using shared height, contrast and interaction behavior.
    ///
    /// # Examples
    ///
    /// ```
    /// use clip_ui::buttons::ButtonRole;
    /// let palette = little_clip_core::palette::AppPalette::default();
    /// let _save = ButtonRole::Primary.button("Save", &palette);
    /// ```
    pub fn button(self, label: impl Into<String>, palette: &AppPalette) -> StyledButton<'static> {
        self.button_with_icon(None, label, palette)
    }

    /// Uses the active theme for viewers that receive only an egui context.
    pub fn for_ui(self, ui: &egui::Ui, label: impl Into<String>) -> StyledButton<'static> {
        self.button(label, crate::ui_appearance::palette_for_ui(ui))
    }

    /// Creates a button with an optional embedded SVG icon.
    ///
    /// The caller retains enabled state, tooltip, sizing and action handling.
    pub fn button_with_icon(
        self,
        icon: Option<Icon>,
        label: impl Into<String>,
        palette: &AppPalette,
    ) -> StyledButton<'static> {
        let colors = WorkbenchColors::from_palette(palette);
        match self {
            Self::Primary => ui_ext::action_button_icon(icon, label, colors.accent, palette),
            Self::Secondary => ui_ext::secondary_button_icon(icon, label, colors.raised, palette),
            Self::Destructive => ui_ext::danger_button_icon(icon, label, colors.danger, palette),
        }
    }
}

/// A pressed-state control for actions that must validate or cancel work before changing state.
/// Use [choice] or [toggle] when the button owns the update directly.
pub fn selection_button(
    icon: Option<Icon>,
    label: impl Into<egui::WidgetText>,
    selected: bool,
    palette: &AppPalette,
) -> egui::Button<'static> {
    let label = label.into();
    let button = match icon {
        Some(icon) => {
            let colors = WorkbenchColors::from_palette(palette);
            let tint = if selected {
                ui_ext::contrast_text_c32(colors.accent, None, palette)
            } else {
                colors.text_primary
            };
            egui::Button::image_and_text(icon.image_tinted(ui_ext::CONTROL_ICON_SIZE, tint), label)
        }
        None => egui::Button::new(label),
    };
    button
        .selected(selected)
        .min_size(egui::vec2(0., ui_ext::CONTROL_HEIGHT))
}

/// Presents a framed choice in a toolbar and updates the selected value.
pub fn choice<'a, T: PartialEq>(
    ui: &mut egui::Ui,
    value: &mut T,
    option: T,
    label: impl egui::IntoAtoms<'a>,
) -> egui::Response {
    let selected = *value == option;
    let mut response = ui.add(egui::Button::new(label).selected(selected));
    if response.clicked() && !selected {
        *value = option;
        response.mark_changed();
    }
    response
}

/// Presents a framed toggle in a toolbar and updates its pressed state.
pub fn toggle<'a>(
    ui: &mut egui::Ui,
    value: &mut bool,
    label: impl egui::IntoAtoms<'a>,
) -> egui::Response {
    let mut response = ui.add(egui::Button::new(label).selected(*value));
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_ext::{CONTROL_HEIGHT, configure_workbench_style};
    use little_clip_core::config::WorkbenchAppearance;

    #[test]
    fn shared_buttons_preserve_native_padding_and_compact_height() {
        let palette = AppPalette::default();
        let ctx = egui::Context::default();
        configure_workbench_style(&ctx);
        for _ in 0..2 {
            let _ = crate::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let native = ui.add(egui::Button::new("Action")).rect.size();
                            let shared = ui
                                .add(ButtonRole::Secondary.button("Action", &palette))
                                .rect
                                .size();
                            assert!(
                                (native - shared).length() < 0.001,
                                "standard padding changed: {native:?} / {shared:?}"
                            );
                            let native_small =
                                ui.add(egui::Button::new("Action").small()).rect.size();
                            let shared_small = ui
                                .add(ButtonRole::Secondary.button("Action", &palette).small())
                                .rect
                                .size();
                            assert!(
                                (native_small - shared_small).length() < 0.001,
                                "compact padding changed: {native_small:?} / {shared_small:?}"
                            );
                            assert!(shared_small.y < CONTROL_HEIGHT);
                            let compact =
                                ui.add(ButtonRole::Secondary.button("Action", &palette).compact());
                            assert_eq!(
                                compact.rect.height(),
                                crate::ui_ext::COMPACT_CONTROL_HEIGHT
                            );
                        });
                    })
                });
            });
        }
    }

    #[test]
    fn disabled_actions_use_label_ink_for_the_neutral_surface() {
        for appearance in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = AppPalette::for_appearance(appearance);
            let ctx = egui::Context::default();
            configure_workbench_style(&ctx);
            crate::ui_appearance::apply_visuals(&ctx, &palette);
            let mut expected = egui::Color32::TRANSPARENT;
            let output = crate::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        expected = ui.visuals().text_color();
                        ui.add_enabled(
                            false,
                            ButtonRole::Primary.button("Add field", &palette).compact(),
                        );
                    })
                });
            });
            let actual = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "Add field" => {
                    Some(text.galley.job.sections[0].format.color)
                }
                _ => None,
            });
            assert_eq!(actual, Some(expected), "{appearance:?}");
        }
    }

    #[test]
    fn semantic_buttons_keep_native_keyboard_activation_and_disabled_behavior() {
        for appearance in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            for role in [
                ButtonRole::Primary,
                ButtonRole::Secondary,
                ButtonRole::Destructive,
            ] {
                for enabled in [true, false] {
                    let palette = AppPalette::for_appearance(appearance);
                    let ctx = egui::Context::default();
                    configure_workbench_style(&ctx);
                    crate::ui_appearance::apply_visuals(&ctx, &palette);
                    for frame in 0..3 {
                        let mut clicked = false;
                        let mut input = egui::RawInput::default();
                        if frame == 2 {
                            input.events.push(egui::Event::Key {
                                key: egui::Key::Enter,
                                physical_key: None,
                                pressed: true,
                                repeat: false,
                                modifiers: egui::Modifiers::NONE,
                            });
                        }
                        let _ = crate::test_support::run_frame(&ctx, input, |ctx| {
                            ctx.root_ui(|ui| {
                                egui::CentralPanel::default().show(ui, |ui| {
                                    let response = ui.add_enabled(
                                        enabled,
                                        role.button_with_icon(Some(Icon::Copy), "Action", &palette),
                                    );
                                    assert_eq!(response.enabled(), enabled);
                                    assert!(response.rect.height() >= CONTROL_HEIGHT);
                                    if frame == 1 && enabled {
                                        response.request_focus();
                                    }
                                    clicked = response.clicked();
                                })
                            });
                        });
                        assert_eq!(clicked, frame == 2 && enabled, "{appearance:?} {role:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn toggle_reflects_pressed_state_and_flips_on_click() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut harness = Harness::builder()
            .with_context_setup(configure_workbench_style)
            .build_ui_state(
                |ui, (flag, change_count): &mut (bool, usize)| {
                    if toggle(ui, flag, "Grid").changed() {
                        *change_count += 1;
                    }
                },
                (false, 0),
            );

        harness.run();
        assert!(!harness.state().0);
        let has_selection_fill = |h: &Harness<'_, (bool, usize)>| {
            let selection_fill = h.ctx.global_style().visuals.selection.bg_fill;
            h.output().shapes.iter().any(|s| match &s.shape {
                egui::Shape::Rect(r) => r.fill == selection_fill,
                _ => false,
            })
        };
        assert!(
            !has_selection_fill(&harness),
            "OFF toggle should not paint selection fill"
        );

        harness.get_by_label("Grid").click();
        harness.run();
        assert!(harness.state().0);
        assert_eq!(harness.state().1, 1);
        assert!(
            has_selection_fill(&harness),
            "ON toggle must paint selection fill"
        );

        harness.get_by_label("Grid").click();
        harness.run();
        assert!(!harness.state().0);
        assert_eq!(harness.state().1, 2);
        assert!(
            !has_selection_fill(&harness),
            "OFF toggle must clear selection fill"
        );
    }
}
