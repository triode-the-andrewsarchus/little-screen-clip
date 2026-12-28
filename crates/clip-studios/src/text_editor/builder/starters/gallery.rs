//! Starter navigation uses the session's native, cancellable preview. Only
//! one candidate can render at a time. A selection becomes a single undo step.
use super::*;
use crate::diagram_preview::Preview;
use clip_ui::{buttons::selection_button, ui_appearance::WorkbenchColors};
use egui::{Color32, Key, ScrollArea};

mod ink;

#[derive(Default)]
pub(in crate::text_editor) struct Gallery {
    filter: String,
    reset_scroll: bool,
    current: Option<&'static str>,
}

#[derive(Clone, Copy)]
struct Example {
    name: &'static str,
    body: &'static str,
}

impl Example {
    fn action(self, ui: &mut Ui, p: &AppPalette) -> bool {
        ui.add(ButtonRole::Primary.button(format!("Start with {}", self.name), p))
            .clicked()
    }

    fn card(self, ui: &mut Ui, p: &AppPalette, size: Vec2, selected: bool) -> egui::Response {
        let c = WorkbenchColors::from_palette(p);
        let mut button = selection_button(None, "", false, p);
        if selected {
            button = button.stroke(Stroke::new(1.6, c.accent));
        }
        let r = ui.add_sized(size, button);
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, self.name)
        });
        if ui.is_rect_visible(r.rect) {
            let mut art = r.rect.shrink2(vec2(6., 5.));
            art.max.y -= 23.;
            let paint = ui.painter_at(r.rect);
            ink::draw(ui, &paint, art, self.name, &c);
            paint.text(
                r.rect.center_bottom() - vec2(0., 8.),
                Align2::CENTER_BOTTOM,
                self.name,
                egui::TextStyle::Button.resolve(ui.style()),
                c.text_primary,
            );
        }
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn preview(self, ui: &mut Ui, format: Format, preview: &mut Preview, p: &AppPalette) -> bool {
        let start = self.action(ui, p);
        ui.add_space(4.);
        let frame = preview.native_frame(ui, format, self.body);
        if preview.failed() {
            ui.weak("Example preview unavailable");
            preview.status_ui(ui);
            return start;
        }
        let available = ui.available_size().max(vec2(1., 1.));
        let (paper, _) = ui.allocate_exact_size(available, Sense::hover());
        let painter = ui.painter_at(paper);
        painter.rect(
            paper,
            5.,
            Color32::WHITE,
            ui.visuals().widgets.noninteractive.bg_stroke,
            StrokeKind::Inside,
        );
        if let Some(frame) = frame.filter(|f| f.fresh) {
            let [w, h] = frame.layout.size;
            let size = vec2(w as f32, h as f32);
            let margin = (paper.width().min(paper.height()) * 0.05).min(20.);
            let fits = paper.shrink(margin).size() / size;
            let rect = Rect::from_center_size(paper.center(), size * fits.x.min(fits.y));
            frame.paint(ui, paper, rect, Default::default(), Color32::WHITE);
        } else {
            egui::Spinner::new()
                .color(ui.visuals().selection.bg_fill)
                .paint_at(ui, Rect::from_center_size(paper.center(), Vec2::splat(22.)));
        }
        start
    }
}

fn examples(format: Format) -> Vec<Example> {
    STARTERS
        .iter()
        .filter(|(f, _, _)| *f == format)
        .map(|&(_, name, body)| Example { name, body })
        .collect()
}

impl Gallery {
    fn filter(&mut self, ui: &mut Ui, f: Format, entries: &mut Vec<Example>) -> bool {
        let mut focus = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F));
        let previous = self.filter.clone();
        let enter = text_field(
            ui,
            &mut self.filter,
            "Find an example  ·  Ctrl+F",
            &mut focus,
            ui.available_width().clamp(70., 220.),
            64,
        );
        if !self.filter.is_empty() {
            if ui
                .add(ButtonRole::Secondary.for_ui(ui, "Clear").compact())
                .clicked()
            {
                self.filter.clear();
                self.current = None;
            }
            let q = self.filter.to_lowercase();
            entries.retain(|e| {
                let mut terms = e.name.to_lowercase();
                if f == Mermaid {
                    terms.push(' ');
                    terms.push_str(&mermaid_family(e.body).to_lowercase());
                }
                q.split_whitespace().all(|word| terms.contains(word))
            });
        }
        self.reset_scroll |= previous != self.filter;
        enter
    }

    fn grid(&mut self, ui: &mut Ui, entries: &[Example], p: &AppPalette) -> Option<Example> {
        let gap = 8.;
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        let mut scroll = ScrollArea::vertical()
            .id_salt("examples")
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.reset_scroll) {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll
            .show(ui, |ui| {
                let w = (ui.available_width() - 8.).max(1.);
                let count = ((w + gap) / 149.).floor().clamp(1., 6.) as usize;
                let size = vec2((w + gap) / count as f32 - gap, 87.);
                for row in entries.chunks(count) {
                    let picked = ui
                        .horizontal(|ui| {
                            for &e in row {
                                let r = e.card(ui, p, size, self.current == Some(e.name));
                                if r.gained_focus() {
                                    r.scroll_to_me(None);
                                }
                                if r.has_focus()
                                    || r.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO)
                                {
                                    self.current = Some(e.name);
                                }
                                if r.clicked() {
                                    return Some(e);
                                }
                            }
                            None
                        })
                        .inner;
                    if picked.is_some() {
                        return picked;
                    }
                }
                None
            })
            .inner
    }

    pub(in crate::text_editor) fn choose(
        &mut self,
        ui: &mut Ui,
        f: Format,
        p: &AppPalette,
        preview: &mut Preview,
    ) -> Option<&'static str> {
        let mut entries = examples(f);
        let mut enter = false;
        ui.horizontal_wrapped(|ui| {
            if entries.len() > 1 {
                enter = self.filter(ui, f, &mut entries);
                ui.add_space(5.);
            }
            ui.weak("Choose an example to edit, or use Edit text to start with source.");
        });
        ui.separator();
        if entries.is_empty() {
            preview.suspend();
            ui.weak("No matching examples");
            return None;
        }
        let first = entries[0];
        if !entries.iter().any(|e| Some(e.name) == self.current) {
            self.current = Some(first.name);
        }
        if enter {
            return Some(first.body);
        }
        if entries.len() == 1 {
            return first.preview(ui, f, preview, p).then_some(first.body);
        }
        // With a few choices put them in a narrow rail so the preview can
        // use the rest of the canvas. Large collections need a wider grid.
        let wide = ui.available_width() >= 604.;
        let rail = entries.len() <= 10;
        let layout = StudioPanelLayout {
            left: wide && rail,
            right: wide && !rail,
            left_width: if entries.len() <= 4 { 202. } else { 336. },
            right_width: ui.available_width() * 0.4,
            ..Default::default()
        }
        .allocate_resizable(ui, p, "diagram_templates");
        let cards = layout.left.unwrap_or(layout.center);
        let paper = layout.left.map(|_| layout.center).or(layout.right);
        let mut picked = None;
        StudioPanelLayout::show_region(ui, cards, |ui| {
            picked = self.grid(ui, &entries, p);
        });
        if let Some(right) = paper {
            StudioPanelLayout::show_region(ui, right, |ui| {
                let active = entries
                    .iter()
                    .find(|e| Some(e.name) == self.current)
                    .copied()
                    .unwrap_or(first);
                if active.preview(ui, f, preview, p) {
                    picked = Some(active);
                }
            });
        } else {
            preview.suspend();
        }
        picked.map(|e| e.body)
    }
}
