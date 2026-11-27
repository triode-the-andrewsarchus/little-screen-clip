use super::*;
use crate::file_manager::{
    filesystem::{Directory, Entry},
    gallery::{
        GalleryHover,
        locations::{LocatedPhoto, Locations},
    },
    geography::map_camera,
    previews::EntryPreviews,
};
use egui::{Pos2, Stroke, Vec2};
use little_clip_core::geography::basemap::GlobeCamera;
use std::collections::{BTreeSet, HashMap};

const PIN_SIZE: Vec2 = vec2(64.0, 74.0);
const STACK_OFFSET: Vec2 = vec2(7.0, -5.0);
const PIN_TAIL: f32 = 9.0;
const PIN_SPACING: Vec2 = vec2(
    PIN_SIZE.x + STACK_OFFSET.x + 4.0,
    PIN_SIZE.y - STACK_OFFSET.y + PIN_TAIL + 4.0,
);
const ROW_SIZE: Vec2 = vec2(97.0, 107.0);
const ROW_STRIDE: f32 = ROW_SIZE.x + 10.0;
const ROW_HEIGHT: f32 = 178.0;
const PAPER: Color32 = Color32::from_rgb(248, 243, 227);

#[derive(Default)]
pub(in crate::file_manager) struct View {
    pub locations: Locations,
    camera: GlobeCamera,
    positioned: bool,
    expanded: Option<Stack>,
}

impl View {
    pub fn reset_view(&mut self) {
        self.camera = GlobeCamera::default();
        self.positioned = false;
        self.expanded = None;
        self.center_on_first_photo();
    }

    pub fn close_stack(&mut self) -> bool {
        self.expanded.take().is_some()
    }

    fn center_on_first_photo(&mut self) {
        if !self.positioned
            && let Some(photo) = self.locations.photos.first()
        {
            let [lat, lon] = photo.coordinates;
            self.camera.center_lat = lat.clamp(-89.9, 89.9);
            self.camera.center_lon = lon;
            self.positioned = true;
        }
    }

    fn navigate(&mut self, ui: &Ui, response: &egui::Response) {
        if self.expanded.is_some() && ui.rect_contains_pointer(row_rect(response.rect)) {
            return;
        }
        let zoom = self.camera.zoom;
        map_camera::navigate(&mut self.camera, response, None, None);
        let moved = response.dragged() || self.camera.zoom != zoom;
        self.positioned |= moved;
        if moved || response.clicked() {
            self.close_stack();
        }
    }

    fn show(&mut self, ui: &mut Ui, rect: Rect, directory: &Directory, cards: &mut Cards<'_>) {
        let clip = ui.clip_rect();
        let mut pin_clip = clip.intersect(rect);
        if self.expanded.is_some() {
            pin_clip.max.y = pin_clip.max.y.min(row_rect(rect).top());
        }
        ui.set_clip_rect(pin_clip);
        for stack in project_stacks(&self.camera, rect, &self.locations.photos) {
            if !pin_clip.intersects(
                stack
                    .card_rect()
                    .union(stack.card_rect().translate(STACK_OFFSET)),
            ) {
                continue;
            }
            let entry = &directory.entries[stack.cover.index];
            let open = self
                .expanded
                .as_ref()
                .is_some_and(|open| open.cover.index == stack.cover.index);
            let response = cards.pin(ui, &stack, entry, open);
            if !stack.others.is_empty() && response.clicked() {
                self.expanded = if open { None } else { Some(stack) };
                ui.ctx().request_repaint();
            }
        }

        ui.set_clip_rect(clip.intersect(rect));
        if let Some(stack) = &self.expanded
            && stack_row(ui, rect, directory, stack, cards)
        {
            self.expanded = None;
            ui.ctx().request_repaint();
        }
        ui.set_clip_rect(clip);
    }
}

impl FileManager {
    pub(super) fn photo_globe_ui(&mut self, ui: &mut Ui, colors: WorkbenchColors) {
        let Some(directory) = &self.directory else {
            return;
        };
        let context = self.search_preview_context();
        let view = &mut self.photo_globe;
        let same_folder = view.locations.is_folder(&directory.path);
        if view.locations.sync(directory, &self.visible, &context) {
            view.expanded = None;
            if !same_folder {
                view.reset_view();
            }
        }
        view.locations.poll(ui.ctx(), directory);
        view.center_on_first_photo();

        ui.horizontal(|ui| {
            let count = view.locations.photos.len();
            if view.locations.scanning() {
                ui.spinner();
                ui.small(format!("Finding photo locations · {count} found"));
            } else if count == 0 {
                ui.small("No photos with GPS data");
            } else {
                ui.small(format!(
                    "{count} {}",
                    if count == 1 {
                        "located photo"
                    } else {
                        "located photos"
                    }
                ));
            }
            if self.previews.geography.unavailable() {
                ui.small("· Offline basemap unavailable");
            }
        });

        let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        if !rect.is_positive() {
            return;
        }
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        ui.interact(rect, list_id(), Sense::focusable_noninteractive());
        self.photo_globe.navigate(ui, &response);

        let map = &mut self.previews.geography;
        map.poll(ui.ctx());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6.0, colors.recessed);
        let camera = self.photo_globe.camera;
        if camera.globe_blend() > 0.0 {
            let radius = camera.scale_px(rect.width(), rect.height()) as f32;
            painter.circle(
                rect.center(),
                radius,
                colors.canvas,
                Stroke::new(1.0, colors.border),
            );
        }
        map.paint_surface(ui, rect, camera);

        self.gallery_previews.poll(ui.ctx());
        self.gallery_hover.poll(ui.ctx());
        let mut actions = ListActions {
            additive: self.gallery_selecting,
            ..ListActions::for_browser(self)
        };
        let selection_count = self.selection_count();
        let can_edit = self.can_edit();
        let mut cards = Cards {
            actions: &mut actions,
            previews: &mut self.gallery_previews,
            hover: &mut self.gallery_hover,
            selected: current_selection(&self.history, self.index),
            selection_count,
            can_edit,
            colors,
            retained: BTreeSet::new(),
            hovered: None,
        };
        self.photo_globe.show(ui, rect, directory, &mut cards);
        cards.previews.retain(&cards.retained);
        cards.hover.retain(cards.hovered.as_deref());
        self.finish_listing(ui, actions, 0.0, &response);
    }
}

struct Stack {
    anchor: Pos2,
    cover: LocatedPhoto,
    others: Vec<LocatedPhoto>,
}

impl Stack {
    fn card_rect(&self) -> Rect {
        Rect::from_center_size(
            self.anchor - vec2(0.0, PIN_SIZE.y / 2.0 + PIN_TAIL),
            PIN_SIZE,
        )
    }

    fn len(&self) -> usize {
        1 + self.others.len()
    }
}

// Compare the projected paper footprints, including the layers behind a
// stack. At maximum zoom a shared capture location still has one hit target.
fn project_stacks(camera: &GlobeCamera, rect: Rect, photos: &[LocatedPhoto]) -> Vec<Stack> {
    let mut stacks: Vec<Stack> = Vec::new();
    let mut cells = HashMap::new();
    for &photo in photos {
        let [lat, lon] = photo.coordinates;
        let Some([x, y]) = camera.project(lat, lon, rect.width(), rect.height()) else {
            continue;
        };
        let anchor = rect.min + vec2(x, y);
        if !rect.contains(anchor) {
            continue;
        }
        let cell = ((x / PIN_SPACING.x) as i32, (y / PIN_SPACING.y) as i32);
        let neighbors = (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| (cell.0 + dx, cell.1 + dy)))
            .filter_map(|neighbor| cells.get(&neighbor))
            .copied();
        if let Some(index) = neighbors
            .filter(|&index: &usize| {
                let delta = (stacks[index].anchor - anchor).abs();
                delta.x < PIN_SPACING.x && delta.y < PIN_SPACING.y
            })
            .min()
        {
            stacks[index].others.push(photo);
        } else {
            cells.insert(cell, stacks.len());
            stacks.push(Stack {
                anchor,
                cover: photo,
                others: Vec::new(),
            });
        }
    }
    stacks
}

struct Cards<'a> {
    actions: &'a mut ListActions,
    previews: &'a mut EntryPreviews,
    hover: &'a mut GalleryHover,
    selected: Option<&'a BTreeSet<PathBuf>>,
    selection_count: usize,
    can_edit: bool,
    colors: WorkbenchColors,
    retained: BTreeSet<PathBuf>,
    hovered: Option<PathBuf>,
}

impl Cards<'_> {
    fn pin(&mut self, ui: &mut Ui, stack: &Stack, entry: &Entry, open: bool) -> egui::Response {
        let rect = stack.card_rect();
        let hit = if stack.others.is_empty() {
            rect
        } else {
            rect.union(rect.translate(STACK_OFFSET))
        };
        let response = ui
            .interact(
                hit,
                ui.make_persistent_id(("globe_pin", &entry.path)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        ui.painter().line_segment(
            [rect.center_bottom(), stack.anchor],
            Stroke::new(2.0, PAPER),
        );
        ui.painter().circle_filled(stack.anchor, 2.5, PAPER);
        if stack.others.is_empty() {
            self.file_actions(ui, &response, entry);
        } else {
            ui.painter().rect_filled(
                rect.translate(STACK_OFFSET),
                2.0,
                Color32::from_rgb(210, 202, 179),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    ui.is_enabled(),
                    format!(
                        "{} {} photos",
                        if open { "Close" } else { "Show" },
                        stack.len()
                    ),
                )
            });
        }
        self.paint(ui, rect, &response, entry, stack.cover.orientation, open);
        if !stack.others.is_empty() {
            ui.painter().text(
                rect.center_bottom() - vec2(0.0, 7.5),
                egui::Align2::CENTER_CENTER,
                stack.len().to_string(),
                egui::FontId::proportional(11.0),
                Color32::from_rgb(61, 50, 35),
            );
        }
        response
    }

    fn file_actions(&mut self, ui: &mut Ui, response: &egui::Response, entry: &Entry) {
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &entry.name)
        });
        self.actions.row(
            ui,
            response,
            entry,
            self.selected,
            self.can_edit,
            self.selection_count,
        );
    }

    fn paint(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        response: &egui::Response,
        entry: &Entry,
        orientation: u8,
        open: bool,
    ) {
        self.retained.insert(entry.path.clone());
        let edge = ((rect.width() - 8.0) * ui.ctx().pixels_per_point()).ceil() as u32;
        self.previews
            .request_gallery(entry, edge, Some(orientation));
        ui.painter().rect_filled(
            rect.translate(vec2(0.0, 2.0)).expand(1.0),
            3.0,
            Color32::from_black_alpha(100),
        );
        ui.painter().rect_filled(rect, 2.0, PAPER);
        let image = Rect::from_min_size(rect.min + vec2(4.0, 4.0), Vec2::splat(rect.width() - 8.0));
        ui.painter()
            .rect_filled(image, 1.0, Color32::from_rgb(49, 56, 61));
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.intersect(image));
        self.previews.show_gallery(ui, image, entry);
        ui.set_clip_rect(clip);

        let selected = self
            .selected
            .is_some_and(|paths| paths.contains(&entry.path));
        if open || selected || response.hovered() || response.has_focus() {
            let color = if open || selected {
                self.colors.accent
            } else {
                self.colors.focus
            };
            ui.painter()
                .rect_stroke(rect, 2.0, Stroke::new(2.0, color), egui::StrokeKind::Inside);
        }
        if response.hovered() && !super::super::popup_open(ui.ctx()) {
            self.preview(response, entry, ui.ctx());
        }
    }

    fn preview(&mut self, response: &egui::Response, entry: &Entry, ctx: &egui::Context) {
        self.hovered = Some(entry.path.clone());
        let fallback = self
            .previews
            .cached(entry)
            .and_then(|ready| ready.texture.as_ref())
            .map(|texture| (texture.id(), texture.size_vec2()));
        let size = ctx.content_rect().size() - vec2(32.0, 75.0);
        let limit = vec2(size.x.clamp(1.0, 460.0), size.y.clamp(1.0, 360.0));
        let edge = (limit.x.max(limit.y) * ctx.pixels_per_point()).ceil() as u32;
        let texture = self
            .hover
            .texture_for(&entry.path, entry.revision, edge, fallback);
        response.clone().on_hover_ui(|ui| {
            ui.set_max_width(limit.x);
            if let Some((id, size)) = texture {
                let scale = (limit.x / size.x).min(limit.y / size.y);
                ui.image((id, size * scale));
            }
            ui.label(&entry.name);
        });
    }
}

fn row_rect(canvas: Rect) -> Rect {
    Rect::from_min_max(
        pos2(
            canvas.left() + 8.0,
            (canvas.bottom() - ROW_HEIGHT - 8.0).max(canvas.top()),
        ),
        canvas.right_bottom() - vec2(8.0, 8.0),
    )
}

fn stack_row(
    ui: &mut Ui,
    canvas: Rect,
    directory: &Directory,
    stack: &Stack,
    cards: &mut Cards<'_>,
) -> bool {
    let rect = row_rect(canvas);
    if !rect.is_positive() {
        return false;
    }
    let background = ui.interact(
        rect,
        ui.make_persistent_id("globe_stack_background"),
        Sense::click(),
    );
    let close = ui
        .scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(rect));
            egui::Frame::new()
                .fill(cards.colors.recessed)
                .stroke(Stroke::new(
                    1.0,
                    cards.colors.text_secondary.gamma_multiply(0.35),
                ))
                .corner_radius(7.0)
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.set_width((rect.width() - 18.0).max(1.0));
                    let close = ui
                        .horizontal(|ui| {
                            ui.strong(format!("{} photos", stack.len()));
                            ui.button("Close").clicked()
                        })
                        .inner;
                    // A long stack can be reached with a wheel, a trackpad, or its scrollbar.
                    ui.style_mut().always_scroll_the_only_direction = true;
                    ui.spacing_mut().scroll.floating = false;
                    let height = ui.available_height();
                    egui::ScrollArea::horizontal()
                        .id_salt(("globe_stack", &directory.entries[stack.cover.index].path))
                        .auto_shrink([false, true])
                        .min_scrolled_height(0.0)
                        .max_height(height)
                        .show_viewport(ui, |ui, viewport| {
                            let origin = ui.cursor().min;
                            ui.set_min_size(vec2(
                                ROW_STRIDE * stack.len() as f32 - 10.0,
                                ROW_SIZE.y + 3.0,
                            ));
                            let first = (viewport.min.x / ROW_STRIDE).floor() as usize;
                            let end = (viewport.max.x / ROW_STRIDE).ceil() as usize;
                            for index in first..end.min(stack.len()) {
                                let photo = if index == 0 {
                                    stack.cover
                                } else {
                                    stack.others[index - 1]
                                };
                                let entry = &directory.entries[photo.index];
                                let card = Rect::from_min_size(
                                    origin + vec2(index as f32 * ROW_STRIDE, 0.0),
                                    ROW_SIZE,
                                );
                                let response = ui
                                    .interact(
                                        card,
                                        ui.make_persistent_id(("globe_row", &entry.path)),
                                        Sense::click(),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                cards.file_actions(ui, &response, entry);
                                cards.paint(ui, card, &response, entry, photo.orientation, false);
                            }
                        });
                    close
                })
                .inner
        })
        .inner;
    close || (background.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::geography::basemap::MAX_MAP_ZOOM;

    const VIEWPORT: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(900.0, 640.0));

    fn photo(index: usize, lon: f64) -> LocatedPhoto {
        LocatedPhoto {
            index,
            coordinates: [0.0, lon],
            orientation: 1,
        }
    }

    #[test]
    fn closest_zoom_separates_distant_photos_and_stacks_overlapping_captures() {
        let mut camera = GlobeCamera {
            center_lat: 0.0,
            zoom: MAX_MAP_ZOOM,
            ..Default::default()
        };
        let photos = [
            photo(0, 0.0),
            photo(1, 0.0),
            photo(2, 0.00003),
            photo(3, 0.001),
        ];
        let close = project_stacks(&camera, VIEWPORT, &photos);
        assert_eq!(close.iter().map(Stack::len).collect::<Vec<_>>(), [3, 1]);
        assert_eq!(
            close[0]
                .others
                .iter()
                .map(|photo| photo.index)
                .collect::<Vec<_>>(),
            [1, 2]
        );

        camera.zoom = 1.0;
        let wide = project_stacks(&camera, VIEWPORT, &photos);
        assert_eq!(wide.len(), 1);
        assert_eq!(wide[0].len(), 4);
    }

    #[test]
    fn stacks_across_the_date_line_and_culls_the_back_of_earth() {
        let camera = GlobeCamera {
            center_lat: 0.0,
            center_lon: 180.0,
            ..Default::default()
        };
        let photos = [photo(0, 179.9), photo(1, -179.9), photo(2, 0.0)];
        let stacks = project_stacks(&camera, VIEWPORT, &photos);
        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].len(), 2);
        assert_eq!(stacks[0].others[0].index, 1);
    }
}
