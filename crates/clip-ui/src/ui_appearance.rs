//! Shared Light/Dark appearance roles for workbench chrome.

use egui::{self, Color32};
use little_clip_core::config::WorkbenchAppearance;
use little_clip_core::palette::AppPalette;

use crate::hex_to_c32;
use crate::ui_ext::contrast_text_c32;

/// Semantic desktop roles resolved from the shared fixed Light/Dark palette.
#[derive(Debug, Clone, Copy)]
pub struct WorkbenchColors {
    pub canvas: Color32,
    pub panel: Color32,
    pub recessed: Color32,
    pub raised: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub border: Color32,
    pub border_subtle: Color32,
    pub hover: Color32,
    pub tab_hover: Color32,
    pub accent: Color32,
    pub focus: Color32,
    pub link: Color32,
    pub danger: Color32,
    pub success: Color32,
    pub warning: Color32,
}

impl WorkbenchColors {
    pub fn from_palette(palette: &AppPalette) -> Self {
        Self {
            canvas: hex_to_c32(&palette.colors.canvas),
            panel: hex_to_c32(&palette.colors.surface_panel),
            recessed: hex_to_c32(&palette.colors.surface_recessed),
            raised: hex_to_c32(&palette.colors.surface_raised),
            text_primary: hex_to_c32(&palette.colors.text_primary),
            text_secondary: hex_to_c32(&palette.colors.text_secondary),
            text_muted: hex_to_c32(&palette.colors.text_muted),
            border: hex_to_c32(&palette.chrome_border),
            border_subtle: if palette.is_dark {
                Color32::from_gray(58)
            } else {
                Color32::from_gray(208)
            },
            hover: if palette.is_dark {
                Color32::from_gray(64)
            } else {
                Color32::from_gray(244)
            },
            tab_hover: if palette.is_dark {
                Color32::from_gray(44)
            } else {
                Color32::from_gray(236)
            },
            accent: hex_to_c32(&palette.left_hand_border),
            focus: hex_to_c32(&palette.cursor_border),
            link: hex_to_c32(&palette.url_color),
            danger: hex_to_c32(&palette.diff_del),
            success: hex_to_c32(&palette.diff_add),
            warning: hex_to_c32(&palette.harmonies.warm_attention),
        }
    }
}

pub fn palette(appearance: WorkbenchAppearance) -> AppPalette {
    AppPalette::for_appearance(appearance)
}

/// Resolve the fixed desktop theme for controls embedded in an egui-only viewer.
pub fn palette_for_ui(ui: &egui::Ui) -> &'static AppPalette {
    use std::sync::LazyLock;
    static LIGHT: LazyLock<AppPalette> = LazyLock::new(|| palette(WorkbenchAppearance::Light));
    static DARK: LazyLock<AppPalette> = LazyLock::new(|| palette(WorkbenchAppearance::Dark));
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

/// Apply desktop widget states from semantic workbench roles.
pub fn apply_visuals(ctx: &egui::Context, palette: &AppPalette) {
    let colors = WorkbenchColors::from_palette(palette);
    let theme = if palette.is_dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    let mut visuals = theme.default_visuals();

    visuals.panel_fill = colors.canvas;
    visuals.window_fill = colors.panel;
    visuals.extreme_bg_color = colors.recessed;
    visuals.faint_bg_color = colors.panel;
    visuals.window_stroke = egui::Stroke::new(1.0_f32, colors.border_subtle);
    visuals.window_corner_radius = egui::CornerRadius::from(crate::ui_ext::CARD_CORNER_RADIUS);
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if palette.is_dark { 90 } else { 36 }),
    };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(if palette.is_dark { 64 } else { 28 }),
    };
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.6 };

    visuals.widgets.noninteractive.bg_fill = colors.panel;
    // egui fades disabled content toward this color. Keep that fade on the
    // workbench canvas instead of inheriting egui's unrelated gray defaults.
    visuals.widgets.noninteractive.weak_bg_fill = colors.canvas;
    visuals.widgets.noninteractive.fg_stroke.color =
        contrast_text_c32(colors.panel, Some(colors.text_primary), palette);
    visuals.widgets.noninteractive.bg_stroke.color = colors.border_subtle;

    visuals.widgets.inactive.bg_fill = colors.raised;
    visuals.widgets.inactive.weak_bg_fill = colors.raised;
    visuals.widgets.inactive.fg_stroke.color =
        contrast_text_c32(colors.raised, Some(colors.text_secondary), palette);
    visuals.widgets.inactive.bg_stroke.color = colors.border_subtle;

    visuals.widgets.hovered.bg_fill = colors.hover;
    visuals.widgets.hovered.weak_bg_fill = colors.hover;
    visuals.widgets.hovered.fg_stroke.color =
        contrast_text_c32(colors.hover, Some(colors.text_primary), palette);
    visuals.widgets.hovered.bg_stroke.color = colors.accent;

    visuals.widgets.active.bg_fill = colors.raised;
    visuals.widgets.active.weak_bg_fill = colors.raised;
    visuals.widgets.active.fg_stroke.color =
        contrast_text_c32(colors.raised, Some(colors.text_primary), palette);
    visuals.widgets.active.bg_stroke.color = colors.focus;

    visuals.widgets.open.bg_fill = colors.raised;
    visuals.widgets.open.weak_bg_fill = colors.raised;
    visuals.widgets.open.fg_stroke.color =
        contrast_text_c32(colors.raised, Some(colors.text_primary), palette);
    visuals.widgets.open.bg_stroke.color = colors.focus;

    visuals.selection.bg_fill = colors.accent;
    visuals.selection.stroke.color =
        contrast_text_c32(colors.accent, Some(colors.text_primary), palette);
    visuals.hyperlink_color = colors.link;
    visuals.warn_fg_color = colors.warning;
    visuals.error_fg_color = colors.danger;
    visuals.text_cursor.stroke.color = colors.focus;

    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = egui::CornerRadius::from(crate::ui_ext::CONTROL_CORNER_RADIUS);
        widget.bg_stroke.width = 1.0;
        widget.expansion = 0.0;
    }
    ctx.set_visuals_of(theme, visuals);
    ctx.set_theme(theme);
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::palette::contrast_ratio;

    #[test]
    fn text_roles_remain_readable_on_every_workbench_surface() {
        for appearance in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = palette(appearance);
            assert_eq!(palette.is_dark, appearance == WorkbenchAppearance::Dark);
            for surface in [
                &palette.colors.canvas,
                &palette.colors.surface_raised,
                &palette.colors.surface_panel,
                &palette.colors.surface_recessed,
            ] {
                let (r, g, b, _) = palette.rgba(surface);
                for foreground in [
                    &palette.colors.text_primary,
                    &palette.colors.text_secondary,
                    &palette.colors.text_muted,
                ] {
                    let (fr, fg, fb, _) = palette.rgba(foreground);
                    assert!(
                        contrast_ratio((r, g, b), (fr, fg, fb)) >= 4.5,
                        "{appearance:?} {foreground} on {surface} lacks contrast"
                    );
                }
            }
        }
    }

    #[test]
    fn workbench_and_studio_custom_labels_have_readable_contrast() {
        for appearance in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = palette(appearance);
            let colors = WorkbenchColors::from_palette(&palette);
            let ratio = |a: Color32, b: Color32| {
                contrast_ratio((a.r(), a.g(), a.b()), (b.r(), b.g(), b.b()))
            };

            // The workbench brand is a large heading, so WCAG's large-text threshold applies.
            assert!(
                ratio(colors.canvas, hex_to_c32(&palette.left_hand_border)) >= 3.0,
                "{appearance:?} workbench brand label lacks 3:1 contrast"
            );
            // Studio footer readouts use the accent as small monospace body text.
            assert!(
                ratio(colors.recessed, colors.accent) >= 4.5,
                "{appearance:?} studio footer readout accent lacks 4.5:1 contrast"
            );
        }
    }

    #[test]
    fn widget_foregrounds_meet_contrast_on_their_actual_fills() {
        fn ratio(a: Color32, b: Color32) -> f32 {
            contrast_ratio((a.r(), a.g(), a.b()), (b.r(), b.g(), b.b()))
        }

        for appearance in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = palette(appearance);
            let colors = WorkbenchColors::from_palette(&palette);
            let ctx = egui::Context::default();
            apply_visuals(&ctx, &palette);
            let visuals = ctx.global_style().visuals.clone();
            assert!(ratio(colors.canvas, colors.text_primary) >= 4.5);
            assert!(ratio(colors.panel, colors.text_secondary) >= 4.5);
            assert!(ratio(colors.recessed, colors.text_muted) >= 4.5);
            assert!(ratio(colors.recessed, colors.accent) >= 3.0);
            assert!(ratio(colors.recessed, colors.border) >= 3.0);
            assert!(ratio(colors.panel, colors.border) >= 3.0);
            assert!(ratio(colors.panel, colors.link) >= 4.5);
            assert!(ratio(colors.panel, colors.accent) >= 3.0);
            for (name, foreground) in [
                ("warning", colors.warning),
                ("danger", colors.danger),
                ("success", colors.success),
            ] {
                let contrast = ratio(colors.panel, foreground);
                assert!(
                    contrast >= 4.5,
                    "{appearance:?} {name} text contrast is {contrast:.2}"
                );
            }
            assert_eq!(visuals.warn_fg_color, colors.warning);
            assert_eq!(visuals.error_fg_color, colors.danger);
            assert_eq!(visuals.text_cursor.stroke.color, colors.focus);
            assert_eq!(
                visuals.widgets.noninteractive.weak_bg_fill, colors.canvas,
                "{appearance:?} disabled content should fade toward the workbench canvas"
            );
            for widget in [
                visuals.widgets.noninteractive,
                visuals.widgets.inactive,
                visuals.widgets.hovered,
                visuals.widgets.active,
                visuals.widgets.open,
            ] {
                assert!(
                    ratio(widget.bg_fill, widget.fg_stroke.color) >= 4.5,
                    "{appearance:?} widget foreground lacks contrast"
                );
            }
            assert!(ratio(visuals.selection.bg_fill, visuals.selection.stroke.color) >= 4.5);
        }
    }
}
