use super::*;
use crate::popup::x11;
use egui::{Color32, TextureHandle, TextureOptions, vec2};

struct Screen<T> {
    name: String,
    image: Option<([usize; 2], T)>,
}
#[derive(Default)]
pub(super) struct Selector {
    job: Option<Task<Result<Vec<Screen<ColorImage>>, String>>>,
    cards: Option<Result<Vec<Screen<TextureHandle>>, String>>,
}
fn thumbnail(image: ColorImage) -> ([usize; 2], ColorImage) {
    let [w, h] = image.resolution();
    let scale = (320. / w as f32).min(180. / h as f32).min(1.);
    let size = [w, h].map(|v| ((v as f32 * scale).round() as usize).max(1));
    let pixels = (0..size[0] * size[1])
        .map(|i| image[(i % size[0] * w / size[0], i / size[0] * h / size[1])])
        .collect();
    (image.resolution(), ColorImage::new(size, pixels))
}
fn snapshots(cancel: &AtomicBool) -> Result<Vec<Screen<ColorImage>>, String> {
    let x = detect_session_kind() == SessionKind::X11;
    let outputs = if x {
        x11::displays()?
    } else {
        wayland::displays()
    };
    Ok(outputs
        .into_iter()
        .take_while(|_| !cancel.load(Ordering::Relaxed))
        .map(|name| {
            let image = if x {
                x11::capture(Some(&name), true).ok().map(|(i, _)| i)
            } else {
                wayland::capture(Some(&name)).ok()
            };
            Screen {
                name,
                image: image.map(thumbnail),
            }
        })
        .collect())
}
impl Selector {
    pub fn dismiss(&mut self) -> bool {
        self.job.take().is_some() || self.cards.take().is_some()
    }
    pub fn toggle(&mut self, ui: &mut Ui, source: &Source) {
        let open = self.job.is_some() || self.cards.is_some();
        if ui
            .selectable_label(
                open,
                format!(
                    "Display · {} {}",
                    source.name(),
                    if open { "▴" } else { "▾" }
                ),
            )
            .clicked()
        {
            if open {
                *self = Self::default();
            } else {
                let timeout = Duration::from_secs(8);
                self.job = Some(
                    Task::start(BackgroundJobs::global(), timeout, snapshots)
                        .with_response_deadline(timeout),
                );
            }
        }
    }
    pub fn show(&mut self, ui: &mut Ui, source: &mut Source) {
        if let Some(result) = self.job.as_ref().and_then(Task::poll) {
            self.job = None;
            self.cards = Some(
                result
                    .map_err(|e| e.to_string())
                    .and_then(|r| r)
                    .map(|cards| {
                        cards
                            .into_iter()
                            .map(|s| Screen {
                                image: s.image.map(|(size, img)| {
                                    (
                                        size,
                                        ui.ctx().load_texture(&s.name, img, TextureOptions::LINEAR),
                                    )
                                }),
                                name: s.name,
                            })
                            .collect()
                    }),
            );
        }
        if self.job.is_some() {
            ui.spinner();
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
        let Some(cards) = &self.cards else { return };
        let mut close = false;
        ui.horizontal(|ui| {
            close |= ui
                .selectable_value(source, Source::Auto, "Automatic")
                .clicked();
            if detect_session_kind() != SessionKind::X11 {
                close |= ui
                    .selectable_value(source, Source::Portal, "Desktop portal")
                    .clicked();
            }
        });
        match cards {
            Err(e) => {
                ui.label(e);
            }
            Ok(list) if list.is_empty() => {
                ui.weak("No individual previews available. Use the desktop portal to capture.");
            }
            Ok(list) => {
                egui::ScrollArea::horizontal().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for s in list {
                            let option = Source::Output(s.name.clone());
                            if s.card(ui, *source == option) {
                                *source = option;
                                close = true;
                            }
                        }
                    })
                });
            }
        }
        if close {
            *self = Self::default();
        }
    }
}
impl Screen<TextureHandle> {
    fn card(&self, ui: &mut Ui, selected: bool) -> bool {
        let (rect, response) = ui.allocate_exact_size(vec2(192., 148.), egui::Sense::click());
        let style = ui.style().interact_selectable(&response, selected);
        let p = ui.painter_at(rect);
        p.rect(
            rect,
            6.,
            style.bg_fill,
            style.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let center = rect.center_top() + vec2(0., 53.);
        let detail = if let Some(([w, h], texture)) = &self.image {
            let size = texture.resolution_vec2();
            let fit = size * (176. / size.x).min(90. / size.y);
            p.image(
                texture.id(),
                egui::Rect::from_center_size(center, fit),
                egui::Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
            format!("{w} × {h}")
        } else {
            "Preview unavailable".into()
        };
        for (y, text) in [(112., &self.name), (132., &detail)] {
            p.text(
                rect.center_top() + vec2(0., y),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(14.),
                style.fg_stroke.color,
            );
        }
        response.clicked()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portrait_preview_preserves_aspect_and_orientation() {
        let mut im = ColorImage::filled([400, 800], Color32::BLUE);
        im[(0, 0)] = Color32::RED;
        let (_, thumb) = thumbnail(im);
        assert_eq!(thumb.resolution(), [90, 180]);
        assert_eq!(thumb[(0, 0)], Color32::RED);
        assert_eq!(thumb[(89, 179)], Color32::BLUE);
    }
}
