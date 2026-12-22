use super::*;
use crate::BackgroundJobs;
use little_clip_core::jobs::task::Task;
use mw::Template;

#[derive(Default)]
pub(super) struct Gallery {
    icons: Vec<egui::TextureHandle>,
    loading: Option<Task<Vec<egui::ColorImage>>>,
}

impl Gallery {
    // Illustrate the saved recipes themselves, including the true count
    // and shape of every opening. No second set of template drawings.
    fn load(&mut self, ctx: &egui::Context) {
        if !self.icons.is_empty() {
            return;
        }
        if let Some(job) = &mut self.loading {
            if let Some(result) = job.poll() {
                self.loading = None;
                if let Ok(images) = result {
                    self.icons = images
                        .into_iter()
                        .map(|img| ctx.load_texture("Metalwork", img, egui::TextureOptions::LINEAR))
                        .collect();
                }
            }
        } else {
            self.loading = Some(Task::start_unbounded(
                BackgroundJobs::global(),
                move |stop| {
                    let done = || stop.load(std::sync::atomic::Ordering::Relaxed);
                    Template::GROUPS
                        .into_iter()
                        .flat_map(|(_, entries)| entries)
                        .map_while(|&(t, _)| {
                            let f = t.face();
                            render(
                                f.profile(Plate::default()),
                                0,
                                &f.resolve(210.),
                                136,
                                true,
                                &done,
                            )
                        })
                        .collect()
                },
            ));
        }
        ctx.request_repaint_after(Duration::from_millis(40));
    }

    pub fn choose(&mut self, ui: &mut Ui, face: &Face) -> Option<Template> {
        let entries = Template::GROUPS
            .into_iter()
            .flat_map(|(_, entries)| entries);
        let current = entries.clone().find(|(t, _)| t.face() == *face);
        let head = current.map_or("Choose a surface…", |(_, title)| *title);
        let button = ui.add_sized(
            [ui.available_width(), 31.],
            egui::Button::new(format!("{}     ▾", head)),
        );
        let mut pick = None;
        egui::Popup::from_toggle_button_response(&button)
            .width(661.)
            .show(|ui| {
                self.load(ui.ctx());
                ui.set_width(661.);
                ui.strong("Surface presets");
                ui.weak("Keeps the size, stock, mount and mic. Undo restores your edits.");
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(478.)
                    .min_scrolled_height(476.)
                    .show(ui, |ui| {
                        let mut index = 0usize;
                        for (group_idx, &(group_title, group_entries)) in
                            Template::GROUPS.iter().enumerate()
                        {
                            if group_idx > 0 {
                                ui.add_space(6.);
                            }
                            ui.strong(group_title);
                            egui::Grid::new(("metal-gallery", group_idx))
                                .spacing(vec2(5., 5.))
                                .num_columns(5)
                                .show(ui, |ui| {
                                    for (col, &(t, label)) in group_entries.iter().enumerate() {
                                        let i = index;
                                        index += 1;
                                        let (rect, r) = ui
                                            .allocate_exact_size(vec2(127., 113.), Sense::click());
                                        let active = current.is_some_and(|entry| entry.0 == t);
                                        if r.hovered() || active {
                                            ui.painter().rect_filled(
                                                rect,
                                                6.,
                                                ui.visuals().faint_bg_color,
                                            );
                                            let color = if r.hovered() { GOLD } else { AQUA };
                                            ui.painter().rect_stroke(
                                                rect,
                                                6.,
                                                (1.5, trace_color(ui, color)),
                                                egui::StrokeKind::Inside,
                                            );
                                        }
                                        if let Some(tex) = self.icons.get(i) {
                                            let center = pos2(rect.center().x, rect.top() + 40.);
                                            let disk =
                                                Rect::from_center_size(center, Vec2::splat(74.));
                                            ui.painter().image(
                                                tex.id(),
                                                disk,
                                                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                                                Color32::WHITE,
                                            );
                                        }
                                        let label = match t {
                                            Template::Wave => "Wavy hat edge",
                                            Template::Vent => "Four vents · flat",
                                            Template::Vintage => "4 slots + 4 holes",
                                            Template::Uneven => "Offset · 3 sizes",
                                            _ => label,
                                        };
                                        ui.painter().text(
                                            pos2(rect.center().x, rect.bottom() - 19.),
                                            Align2::CENTER_CENTER,
                                            label,
                                            FontId::proportional(13.),
                                            ui.visuals().text_color(),
                                        );
                                        if r.on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            pick = Some(t);
                                            ui.close();
                                        }
                                        if (col + 1) % 5 == 0 {
                                            ui.end_row();
                                        }
                                    }
                                });
                        }
                    });
            });
        pick
    }
}
