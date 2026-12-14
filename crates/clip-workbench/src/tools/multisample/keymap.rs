use super::*;
use crate::tools::keyboard::Piano;
use egui::{Align2, FontId, Key, Modifiers, Rect, Sense, StrokeKind, vec2};

struct Map {
    piano: Piano,
    columns: Vec<[u8; 2]>,
    roots: Vec<u8>,
}
impl Map {
    fn new(plan: &Plan) -> Self {
        let roots: Vec<_> = (plan.low..=plan.high).step_by(plan.step as usize).collect();
        let columns = export::partitions(&roots, plan.low, plan.high).collect();
        let piano = if plan.high - plan.low < 6 {
            Piano::new(plan.low / 12 * 12, (plan.high / 12 * 12 + 11).min(127))
        } else {
            Piano::new(plan.low, plan.high)
        };
        Self {
            piano,
            columns,
            roots,
        }
    }

    fn root_at(&self, key: u8) -> Option<u8> {
        self.columns
            .iter()
            .zip(&self.roots)
            .find(|([a, b], _)| (*a..=*b).contains(&key))
            .map(|(_, k)| *k)
    }

    fn cell(&self, area: Rect, i: usize) -> Rect {
        let [a, b] = self.columns[i];
        let x = |k| egui::lerp(area.x_range(), self.piano.boundary(k));
        Rect::from_x_y_ranges(x(a)..=x(b + 1), area.y_range())
    }

    fn move_selection(&self, ui: &Ui, zones: &[Zone], zone: Zone) -> Option<Zone> {
        if !ui.is_enabled()
            || ui.ctx().egui_wants_keyboard_input()
            || egui::Popup::is_any_open(ui.ctx())
        {
            return None;
        }
        let idx = zones.iter().position(|z| *z == zone)?;
        let n = self.roots.len();
        let next = ui.input_mut(|i| {
            let mut key = |k| i.consume_key(Modifiers::NONE, k);
            if key(Key::ArrowRight) {
                (idx % n + 1 < n).then_some(idx + 1)
            } else if key(Key::ArrowLeft) {
                (!idx.is_multiple_of(n)).then(|| idx - 1)
            } else if key(Key::ArrowDown) {
                Some(idx + n)
            } else if key(Key::ArrowUp) {
                idx.checked_sub(n)
            } else {
                None
            }
        })?;
        zones.get(next).copied()
    }
}

impl State {
    pub(super) fn keymap(&mut self, ui: &mut Ui, zones: &[Zone]) {
        let Some(selected) = self.chosen else { return };
        let map = Map::new(&self.plan);
        let mut next = map.move_selection(ui, zones, selected);
        let n = map.roots.len();
        let key_h = if zones.len() == n { 86. } else { 68. };
        let row_h = if zones.len() == n { 48. } else { 36. };
        let width = (ui.available_width() - 56.).max(n as f32 * 22.);
        egui::ScrollArea::horizontal()
            .id_salt("velocity_layers")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0., 2.);
                ui.set_width(width + 54.);
                egui::ScrollArea::vertical()
                    .id_salt("velocity_rows")
                    .max_height(4. * row_h + 6.)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for row in zones.chunks(n) {
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [54., row_h],
                                    egui::Label::new(format!("v{}", row[0].1)),
                                )
                                .on_hover_text("MIDI velocity");
                                let (area, _) =
                                    ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                                for (i, &zone) in row.iter().enumerate() {
                                    let cell = map.cell(area, i);
                                    if !ui.is_rect_visible(cell) && next != Some(zone) {
                                        continue;
                                    }
                                    let response =
                                        ui.interact(cell, ui.scope_id().with(zone), Sense::click());
                                    if next == Some(zone) {
                                        response.scroll_to_me(None);
                                    }
                                    if response.clicked() {
                                        next = Some(zone);
                                    }
                                    self.tile(ui, response, zone, map.columns[i]);
                                }
                            });
                        }
                    });
                ui.horizontal(|ui| {
                    ui.add_space(54.);
                    ui.allocate_ui_with_layout(
                        vec2(width, key_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            let picked = map.piano.draw(ui, key_h, |key| {
                                if key == selected.0 {
                                    Some(SELECTED_KEY)
                                } else if map.roots.contains(&key)
                                    && self.samples.contains_key(&(key, selected.1))
                                {
                                    Some(TEAL)
                                } else {
                                    None
                                }
                            });
                            if let Some(root) = picked.and_then(|key| map.root_at(key)) {
                                next = Some((root, selected.1));
                            }
                        },
                    );
                });
            });
        if let Some(zone) = next.filter(|z| *z != selected) {
            self.player = None;
            self.chosen = Some(zone);
            self.export_open = false;
        }
    }

    fn tile(&self, ui: &Ui, response: egui::Response, zone: Zone, [lo, hi]: [u8; 2]) {
        let selected = self.chosen == Some(zone);
        let v = ui.visuals();
        let (mark, status) = match self.samples.get(&zone) {
            Some(s) if s.peak >= 0.9999 => (Some(AMBER), "Clipped"),
            Some(_) => (Some(TEAL), "Recorded"),
            None => (None, "Not recorded"),
        };
        let cell = response.rect.shrink(1.);
        let fill = if response.hovered() {
            v.widgets.hovered.bg_fill
        } else {
            v.widgets.inactive.bg_fill
        };
        let painter = ui.painter();
        painter.rect_filled(cell, 4., fill);
        if let Some(c) = mark {
            painter.rect_filled(cell.shrink(3.).with_min_y(cell.bottom() - 7.), 1., c);
        }
        if selected {
            painter.rect_stroke(cell, 4., (2., SELECTED_KEY), StrokeKind::Inside);
        }
        if cell.width() > 30. {
            painter.text(
                cell.center(),
                Align2::CENTER_CENTER,
                note(zone.0),
                FontId::monospace(14.),
                v.text_color(),
            );
        }
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!(
                "{}  ·  velocity {}  ·  {status}\nCovers {} to {}",
                note(zone.0),
                zone.1,
                note(lo),
                note(hi)
            ));
    }
}
const SELECTED_KEY: Color32 = Color32::from_rgb(96, 197, 250);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plan_uses_export_midpoints_and_does_not_select_unmapped_octave_keys() {
        let plan = Plan {
            low: 61,
            high: 66,
            step: 4,
            ..Plan::default()
        };
        let map = Map::new(&plan);
        assert_eq!(map.root_at(60), None);
        assert_eq!(map.root_at(63), Some(61));
        assert_eq!(map.root_at(64), Some(65));
        assert_eq!(map.root_at(66), Some(65));
        assert_eq!(map.root_at(67), None);
    }
}
