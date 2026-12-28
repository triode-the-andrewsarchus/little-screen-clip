//! Optional pencil pause gesture. The raw samples remain authoritative
//! until the user releases over a shape they have actually seen.
use super::{Gesture, Kind};
use std::time::Duration;

mod recognize;
#[cfg(test)]
mod tests;

const PAUSE: f64 = 0.58;

#[derive(Default)]
pub(super) struct Pencil {
    pub(super) enabled: bool,
    count: usize,
    deadline: Option<f64>,
    preview: Option<Box<Gesture>>,
}

impl Pencil {
    pub(super) fn options(
        &mut self,
        ui: &mut egui::Ui,
        active: Option<&Gesture>,
        palette: &super::AppPalette,
    ) {
        ui.checkbox(&mut self.enabled, "Hold for shapes")
            .on_hover_text(
                "Pause to turn a stroke into a rectangle, diamond, oval, line or arrow.",
            );
        if self.enabled {
            if let Some(Gesture::Draw { kind, .. }) = self.feedback(active)
                && *kind != Kind::Freedraw
            {
                let link = clip_ui::ui_appearance::WorkbenchColors::from_palette(palette).link;
                let shape = kind.as_str();
                ui.colored_label(
                    link,
                    format!("Release for {shape}. Hold Alt to keep the ink."),
                );
            } else {
                ui.weak(
                    "Pause at the end. Release to accept the shape or hold Alt to keep the ink.",
                );
            }
        }
        ui.add_space(6.);
    }

    pub(super) fn reset(&mut self) {
        self.count = 0;
        self.deadline = None;
        self.preview = None;
    }

    pub(super) fn update(&mut self, ctx: &egui::Context, gesture: &Gesture, scale: f64, alt: bool) {
        let Gesture::Draw {
            kind: Kind::Freedraw,
            points,
            ..
        } = gesture
        else {
            return;
        };
        if !self.enabled || alt {
            self.reset();
            return;
        }
        let (now, down) = ctx.input(|i| (i.time, i.pointer.primary_down()));
        if self.count != points.len() {
            self.preview = None;
            self.count = points.len();
            self.deadline = (points.len() >= 3).then_some(now + PAUSE);
        }
        let Some(deadline) = self.deadline.filter(|_| down) else {
            return;
        };
        if now < deadline {
            ctx.request_repaint_after(Duration::from_secs_f64(deadline - now));
            return;
        }
        self.deadline = None;
        if let Some((kind, start, current)) = recognize::recognize(points, scale) {
            self.preview = Some(Box::new(Gesture::Draw {
                kind,
                start,
                current,
                points: Vec::new(),
            }));
        }
    }

    pub(super) fn feedback<'a>(&'a self, gesture: Option<&'a Gesture>) -> Option<&'a Gesture> {
        gesture.map(|g| self.preview.as_deref().unwrap_or(g))
    }

    pub(super) fn release(&mut self, gesture: Gesture) -> Gesture {
        match self.preview.take() {
            Some(shape)
                if matches!(
                    gesture,
                    Gesture::Draw {
                        kind: Kind::Freedraw,
                        ..
                    }
                ) =>
            {
                *shape
            }
            _ => gesture,
        }
    }
}
