use super::*;
use crate::file_manager::{
    filesystem::{Directory, Entry},
    gallery::{
        GalleryHover,
        locations::{LocatedPhoto, Locations},
    },
    geography::Viewer,
    previews::EntryPreviews,
};
use egui::{Pos2, Stroke, Vec2};
use little_clip_core::{config::AppConfig, geography::geographic_bounds};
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
    config: AppConfig,
    viewer: Option<Box<Viewer>>,
    centered: bool,
    bounds_ready: bool,
    visible: bool,
    expanded: Option<Stack>,
}

impl View {
    pub fn configure(&mut self, config: &AppConfig) {
        self.config = config.clone();
    }

    pub fn close_stack(&mut self) -> bool {
        self.expanded.take().is_some()
    }

    pub fn suspend(&mut self) {
        self.locations.suspend();
        if let Some(viewer) = &mut self.viewer {
            viewer.suspend();
        }
    }

    pub fn writes_pending(&self) -> bool {
        self.viewer.as_deref().is_some_and(Viewer::writes_pending)
    }

    pub fn poll_background(&mut self, ctx: &egui::Context, visible: bool) {
        if std::mem::replace(&mut self.visible, visible) && !visible {
            self.suspend();
        }
        if let Some(viewer) = &mut self.viewer
            && (visible || viewer.writes_pending())
        {
            viewer.poll_background(ctx);
        }
    }

    fn sync(
        &mut self,
        ctx: &egui::Context,
        directory: &Directory,
        visible: &[usize],
        context: &crate::file_manager::search::PreviewContext,
    ) {
        let viewer = self
            .viewer
            .get_or_insert_with(|| Box::new(Viewer::explorer(self.config.clone())));
        let same_folder = self.locations.is_folder(&directory.path);
        if self.locations.sync(directory, visible, context) {
            self.expanded = None;
            self.bounds_ready = false;
            viewer.set_photo_bounds(None);
            if !same_folder {
                viewer.reset_photo_folder();
                self.centered = false;
            }
        }
        self.locations.poll(ctx, directory);
        if !self.centered
            && let Some(photo) = self.locations.photos.values().next()
        {
            viewer.center_on_photo(photo.coordinates);
            self.centered = true;
        }
        if !self.bounds_ready && !self.locations.scanning() {
            viewer.set_photo_bounds(geographic_bounds(
                self.locations
                    .photos
                    .values()
                    .map(|photo| photo.coordinates),
            ));
            self.bounds_ready = true;
        }
    }
}

pub(in crate::file_manager) struct PhotoLayer<'a> {
    directory: &'a Directory,
    locations: &'a Locations,
    expanded: &'a mut Option<Stack>,
    cards: Cards<'a>,
    background: Option<egui::Response>,
}

impl clip_studios::geography::PhotoLayer for PhotoLayer<'_> {
    fn status(&self, ui: &mut Ui) {
        let count = self.locations.photos.len();
        let scanning = self.locations.scanning();
        let scanning_visible = clip_ui::ui_ext::debounced_busy(
            ui.ctx(),
            egui::Id::unique("fm_globe_gps_scan_busy"),
            scanning,
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        ui.horizontal(|ui| {
            clip_ui::ui_ext::loading_icon_slot(
                ui,
                egui::Id::unique("fm_globe_gps_scan_slot"),
                scanning,
                "Finding photo locations…",
            );
            if scanning_visible {
                ui.label(format!("Finding photo locations · {count} found"));
            } else if !scanning {
                if count == 0 {
                    ui.label("No photos with GPS data");
                } else {
                    let noun = if count == 1 { "photo" } else { "photos" };
                    ui.label(format!("{count} located {noun}"));
                }
            }
        });
    }

    fn pointer_in_row(&self, ui: &Ui, rect: Rect) -> bool {
        self.expanded.is_some() && ui.rect_contains_pointer(row_rect(rect))
    }

    fn close_stack(&mut self) {
        *self.expanded = None;
    }

    fn paint(
        &mut self,
        ui: &mut Ui,
        background: &egui::Response,
        project: &dyn Fn(f64, f64) -> Option<[f32; 2]>,
    ) -> bool {
        let rect = background.rect;
        self.background = Some(background.clone());
        ui.interact(rect, list_id(), Sense::focusable_noninteractive());
        let stacks = project_stacks(rect, self.locations.photos.values().copied(), project);
        if let Some(open) = self.expanded
            && !stacks.iter().any(|stack| stack.same_photos(open))
        {
            self.close_stack();
        }
        let clip = ui.clip_rect();
        let mut pin_clip = clip.intersect(rect);
        if self.expanded.is_some() {
            pin_clip.max.y = pin_clip.max.y.min(row_rect(rect).top());
        }
        ui.set_clip_rect(pin_clip);
        let mut hovered = false;
        for stack in stacks {
            if !pin_clip.intersects(
                stack
                    .card_rect()
                    .union(stack.card_rect().translate(STACK_OFFSET)),
            ) {
                continue;
            }
            let entry = &self.directory.entries[stack.cover.index];
            let open = self
                .expanded
                .as_ref()
                .is_some_and(|open| open.cover.index == stack.cover.index);
            let response = self.cards.pin(ui, &stack, entry, open);
            hovered |= response.contains_pointer();
            if !stack.others.is_empty() && response.clicked() {
                *self.expanded = if open { None } else { Some(stack) };
                ui.ctx().request_repaint();
            }
        }

        ui.set_clip_rect(clip.intersect(rect));
        hovered |= self.pointer_in_row(ui, rect);
        if let Some(stack) = self.expanded
            && stack_row(ui, rect, self.directory, stack, &mut self.cards)
        {
            self.close_stack();
            ui.ctx().request_repaint();
        }
        ui.set_clip_rect(clip);
        hovered
    }
}

impl FileManager {
    pub(super) fn photo_globe_ui(
        &mut self,
        ui: &mut Ui,
        colors: WorkbenchColors,
        palette: &AppPalette,
    ) {
        let Some(directory) = &self.directory else {
            return;
        };
        let context = self.search_preview_context();
        self.photo_globe
            .sync(ui.ctx(), directory, &self.visible, &context);
        self.gallery_previews.poll(ui.ctx());
        self.gallery_hover.poll(ui.ctx());
        let mut actions = ListActions {
            additive: self.gallery_selecting,
            ..ListActions::for_browser(self)
        };
        let selection_count = self.selection_count();
        let can_edit = self.can_edit();
        let view = &mut self.photo_globe;
        let Some(viewer) = &mut view.viewer else {
            return;
        };
        let mut layer = PhotoLayer {
            directory,
            locations: &view.locations,
            expanded: &mut view.expanded,
            background: None,
            cards: Cards {
                actions: &mut actions,
                previews: &mut self.gallery_previews,
                hover: &mut self.gallery_hover,
                selected: current_selection(&self.history, self.index),
                selection_count,
                can_edit,
                colors,
                retained: BTreeSet::new(),
                hovered: None,
            },
        };
        viewer.photo_ui(ui, palette, &mut layer);
        layer.cards.previews.retain(&layer.cards.retained);
        layer.cards.hover.retain(layer.cards.hovered.as_deref());
        if let Some(background) = layer.background {
            self.finish_listing(ui, actions, 0.0, &background);
        }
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

    fn same_photos(&self, other: &Self) -> bool {
        self.cover.index == other.cover.index
            && self
                .others
                .iter()
                .map(|photo| photo.index)
                .eq(other.others.iter().map(|photo| photo.index))
    }
}

// Compare the projected paper footprints, including the layers behind a
// stack. At maximum zoom a shared capture location still has one hit target.
fn project_stacks(
    rect: Rect,
    photos: impl IntoIterator<Item = LocatedPhoto>,
    project: impl Fn(f64, f64) -> Option<[f32; 2]>,
) -> Vec<Stack> {
    let mut stacks: Vec<Stack> = Vec::new();
    let mut cells = HashMap::new();
    for photo in photos {
        let [lat, lon] = photo.coordinates;
        let Some([x, y]) = project(lat, lon) else {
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
            .map(|texture| (texture.id(), texture.resolution_vec2()));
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
                            ui.add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Close"))
                                .clicked()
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
    use little_clip_core::geography::basemap::{GlobeCamera, MAX_MAP_ZOOM};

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
        let close = project_stacks(VIEWPORT, photos, |lat, lon| {
            camera.project(lat, lon, VIEWPORT.width(), VIEWPORT.height())
        });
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
        let wide = project_stacks(VIEWPORT, photos, |lat, lon| {
            camera.project(lat, lon, VIEWPORT.width(), VIEWPORT.height())
        });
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
        let stacks = project_stacks(VIEWPORT, photos, |lat, lon| {
            camera.project(lat, lon, VIEWPORT.width(), VIEWPORT.height())
        });
        assert_eq!(stacks.len(), 1);
        assert_eq!(stacks[0].len(), 2);
        assert_eq!(stacks[0].others[0].index, 1);
    }

    #[test]
    fn stack_identity_follows_membership_when_terrain_repositions_pins() {
        let photos = [photo(0, 0.0), photo(1, 0.0)];
        let original = project_stacks(VIEWPORT, photos, |_, _| Some([100.0, 100.0]));
        let moved = project_stacks(VIEWPORT, photos, |_, _| Some([120.0, 100.0]));
        let different = project_stacks(VIEWPORT, [photos[0], photo(2, 0.0)], |_, _| {
            Some([100.0, 100.0])
        });
        assert!(moved[0].same_photos(&original[0]));
        assert!(!different[0].same_photos(&original[0]));
    }
}
