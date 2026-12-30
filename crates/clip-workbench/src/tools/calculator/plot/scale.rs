use egui::Ui;
use egui_plot::{Plot, PlotUi};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Scale {
    #[default]
    Linear,
    Log,
    Exp,
}
impl Scale {
    pub fn project(self, v: f64) -> Option<f64> {
        let n = match self {
            Self::Linear => v,
            Self::Log => v.log10(),
            Self::Exp => 10f64.powf(v),
        };
        (n.is_finite() && !(self == Self::Exp && n == 0.)).then_some(n)
    }
    pub fn original(self, n: f64) -> Option<f64> {
        match self {
            Self::Linear => Self::Linear,
            Self::Log => Self::Exp,
            Self::Exp => Self::Log,
        }
        .project(n)
    }
    pub fn domain(self, [mut lo, hi]: [f64; 2]) -> Option<[f64; 2]> {
        // A logarithmic plot cannot start at zero. Start with three decades.
        if self == Self::Log && lo <= 0. {
            lo = hi / 1000.
        }
        let a = self.project(lo)?;
        let b = self.project(hi)?;
        (a < b && (b - a).is_finite()).then_some([a, b])
    }
    fn tick(self, v: f64) -> String {
        self.original(v)
            .map(super::snap::number)
            .unwrap_or_default()
    }
    fn name(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Log => "Log",
            Self::Exp => "Exp",
        }
    }
}
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Axes {
    pub x: Scale,
    pub y: Scale,
}
impl Axes {
    pub fn menu(&mut self, ui: &mut Ui, domain: [f64; 2]) -> bool {
        let before = *self;
        let mut reset = false;
        let icon = crate::Icon::Settings.image_tinted(17., ui.visuals().text_color());
        ui.menu_image_button(icon, |ui| {
            ui.strong("Axis scales");
            for (name, axis) in [("X", &mut self.x), ("Y", &mut self.y)] {
                ui.horizontal(|ui| {
                    ui.strong(name);
                    for (choice, label) in [
                        (Scale::Linear, "Linear"),
                        (Scale::Log, "Log (10)"),
                        (Scale::Exp, "Exponential"),
                    ] {
                        ui.add_enabled_ui(name == "Y" || choice.domain(domain).is_some(), |ui| {
                            ui.selectable_value(axis, choice, label);
                        });
                    }
                });
            }
            ui.small("Log uses positive values only. Exponential uses base 10.");
            if ui.button("Reset view").clicked() {
                *self = Self::default();
                reset = true;
                ui.close();
            }
        })
        .response
        .on_hover_text(
            "Graph settings · Drag to pan · Ctrl+Scroll to zoom · Double-click to reset",
        );
        if *self != Self::default() {
            ui.strong(format!("X {}  ·  Y {}", self.x.name(), self.y.name()));
        }
        reset || *self != before
    }
    pub fn format(self, mut plot: Plot<'_>) -> Plot<'_> {
        if self.x != Scale::Linear {
            plot = plot.x_axis_formatter(move |mark, _| self.x.tick(mark.value));
        }
        if self.y != Scale::Linear {
            plot = plot.y_axis_formatter(move |mark, _| self.y.tick(mark.value));
        }
        plot
    }
}

pub(super) fn should_wheel_zoom(hovered: bool, modifiers: egui::Modifiers) -> bool {
    hovered && (modifiers.ctrl || modifiers.command)
}

pub(super) fn wheel(p: &mut PlotUi<'_>) {
    let modifiers = p.ctx().input(|i| i.modifiers);
    if !should_wheel_zoom(p.response().hovered(), modifiers) {
        return;
    }
    // egui_plot handles the native zoom delta, which omits Start.
    // Use the same speed if the shortcut produces ordinary scroll instead.
    let start = clip_ui::ui_ext::wheel_start_delta(p.ctx()).y;
    let speed = p
        .ctx()
        .options(|options| options.input_options.scroll_zoom_speed);
    let scroll = p
        .ctx()
        .input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
    let amount = (start + scroll) * speed;
    if amount != 0. {
        p.zoom_bounds_around_hovered(egui::Vec2::splat(amount.clamp(-1., 1.).exp()));
        p.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modifier_wheel_zooms_once_per_step_including_the_start() {
        use clip_ui::test_support::{run_ui, scroll};
        use egui::{Event, Modifiers, RawInput, TouchPhase, pos2, vec2};

        for modifiers in [
            Modifiers::NONE,
            Modifiers::CTRL,
            Modifiers::COMMAND,
            Modifiers::CTRL | Modifiers::COMMAND,
        ] {
            let ctx = egui::Context::default();
            let frame = |events| {
                let mut width = 0.;
                let input = RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(500., 320.),
                    )),
                    ..Default::default()
                };
                let _ = run_ui(&ctx, input, |ui| {
                    let response = Plot::new("zoom-steps")
                        .default_x_bounds(-5., 5.)
                        .default_y_bounds(-5., 5.)
                        .allow_scroll(false)
                        .show(ui, wheel);
                    width = response.transform.bounds().width();
                });
                width
            };
            let step = |phase| {
                let mut e = scroll(vec2(0., -80.));
                if let Event::MouseWheel {
                    phase: p,
                    modifiers: m,
                    ..
                } = &mut e
                {
                    *p = phase;
                    *m = modifiers;
                }
                e
            };
            let initial = frame(vec![
                Event::ModifiersChanged(modifiers),
                Event::PointerMoved(pos2(230., 140.)),
            ]);
            let first = frame(vec![step(TouchPhase::Start)]);
            let second = frame(vec![step(TouchPhase::Move)]);
            if modifiers == Modifiers::NONE {
                assert_eq!((first, second), (initial, initial));
                continue;
            }
            assert!(first > initial);
            assert!(
                (first / initial - second / first).abs() < 1e-5,
                "{modifiers:?}: {initial} {first} {second}"
            );
        }
    }

    #[test]
    fn scales_round_trip_and_respect_domains() {
        for scale in [Scale::Linear, Scale::Log, Scale::Exp] {
            for value in [0.01, 1., 3.5] {
                assert!(
                    (scale.original(scale.project(value).unwrap()).unwrap() - value).abs() < 1e-12
                );
            }
        }
        assert_eq!(Scale::Log.domain([-1., 1000.]), Some([0., 3.]));
        assert_eq!(Scale::Log.domain([-5., 0.]), None);
        assert_eq!(Scale::Exp.project(500.), None);
        assert!(!should_wheel_zoom(true, egui::Modifiers::NONE));
        assert!(!should_wheel_zoom(false, egui::Modifiers::CTRL));
        assert!(should_wheel_zoom(true, egui::Modifiers::CTRL));
        assert!(should_wheel_zoom(true, egui::Modifiers::COMMAND));
    }
}
