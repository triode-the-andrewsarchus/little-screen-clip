use crate::hex_to_c32;
use crate::icons::Icon;
use crate::ui_appearance::WorkbenchColors;
use egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Response, RichText, Stroke,
    TextStyle, Ui, Vec2,
};
use little_clip_core::palette::{AppPalette, contrast_ratio};

/// Focus a just-shown text editor and select the requested character prefix.
/// Pass the character count of a label to start a full replacement.
pub fn focus_text(ctx: &egui::Context, output: &mut egui::text_edit::TextEditOutput, chars: usize) {
    output.response.request_focus();
    output
        .state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(chars),
        )));
    output.state.clone().store(ctx, output.response.id);
}

/// The release that ends an in-progress drag, in global coordinates. A move
/// or even a whole new click may follow the drop in the same input batch.
pub fn primary_release(input: &egui::InputState) -> Option<Pos2> {
    if !input.pointer.primary_released() {
        return None;
    }
    input.events.iter().find_map(|event| match event {
        egui::Event::PointerButton {
            button: egui::PointerButton::Primary,
            pressed: false,
            pos,
            ..
        } => Some(*pos),
        _ => None,
    })
}

/// An active drag ends on release even if another press is already queued.
pub fn drag_held(input: &egui::InputState) -> bool {
    input.pointer.primary_down() && !input.pointer.primary_released()
}

/// During a drag follow the pointer. Commit at the release, including when
/// a palette outside the drop target owns the original drag response.
pub fn drag_position(ui: &Ui, response: &Response) -> Option<Pos2> {
    if let Some(point) = ui.input(primary_release) {
        let transform = ui.ctx().layer_transform_from_global(response.layer_id);
        return Some(transform.map_or(point, |t| t * point));
    }
    response.interact_pointer_pos()
}

/// Returns whether any popup or context menu is currently open or opening.
pub fn popup_open(ctx: &egui::Context) -> bool {
    ctx.input(|input| input.pointer.secondary_clicked() || input.pointer.secondary_down())
        || egui::Popup::is_any_open(ctx)
        || ctx.any_popup_open()
}

/// Restricts passive preview hover to the enabled, visible portion of its row.
pub fn preview_hovered(ui: &egui::Ui, rect: egui::Rect) -> bool {
    ui.is_enabled()
        && !popup_open(ui.ctx())
        && ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|point| rect.intersect(ui.clip_rect()).contains(point))
}

/// Linear mapping between data values and screen coordinates.
///
/// Screen endpoints may be reversed for upward-positive axes. Callers choose
/// where to clip, and apply any nonlinear data transform before mapping.
#[derive(Clone, Copy)]
pub struct PlotAxis {
    data: [f64; 2],
    screen: [f32; 2],
}

impl PlotAxis {
    pub fn new(data: [f64; 2], screen: [f32; 2]) -> Self {
        Self { data, screen }
    }

    pub fn screen_at(self, value: f64) -> f32 {
        let [first, last] = self.screen;
        let fraction = egui::emath::inverse_lerp(self.data[0]..=self.data[1], value).unwrap_or(0.0);
        first + (last - first) * fraction as f32
    }

    pub fn value_at(self, pixel: f32) -> f64 {
        let fraction =
            egui::emath::inverse_lerp(self.screen[0]..=self.screen[1], pixel).unwrap_or(0.0);
        self.data[0] + (self.data[1] - self.data[0]) * f64::from(fraction)
    }
}

/// Scales a coordinate or offset around a fixed anchor.
pub fn scale_about<T, S>(point: T, anchor: T, factor: S) -> T
where
    T: Copy + std::ops::Sub<Output = T> + std::ops::Mul<S, Output = T> + std::ops::Add<Output = T>,
{
    anchor + (point - anchor) * factor
}

/// Fits north/up-positive Cartesian coordinates into a padded canvas, preserving aspect ratio.
pub fn fit_cartesian_point(
    rect: Rect,
    bounds: [f64; 4],
    point: [f64; 2],
    zoom: f32,
    pan: Vec2,
) -> Pos2 {
    let width = (bounds[2] - bounds[0]).max(0.00001);
    let height = (bounds[3] - bounds[1]).max(0.00001);
    let scale = ((rect.width() - 24.0).max(1.0) as f64 / width)
        .min((rect.height() - 24.0).max(1.0) as f64 / height)
        * zoom as f64;
    rect.center()
        + pan
        + egui::vec2(
            ((point[0] - (bounds[0] + bounds[2]) * 0.5) * scale) as f32,
            (-(point[1] - (bounds[1] + bounds[3]) * 0.5) * scale) as f32,
        )
}

/// Shared bounded pan and wheel zoom for Cartesian inspection canvases.
pub fn pan_zoom_canvas(
    ui: &Ui,
    rect: Rect,
    response: &Response,
    zoom: &mut f32,
    pan: &mut Vec2,
    max_zoom: f32,
) {
    if response.dragged() {
        *pan += ui.input(|i| i.pointer.delta());
        *pan = pan.clamp(-rect.size() * 8.0, rect.size() * 8.0);
    }
    if response.hovered() {
        *zoom =
            (*zoom * (ui.input(|i| i.smooth_scroll_delta.y) * 0.003).exp()).clamp(1.0, max_zoom);
    }
}

/// Returns the bounded segment parameter and squared screen distance for canvas hit testing.
pub fn segment_hit(pointer: Pos2, from: Pos2, to: Pos2) -> (f32, f32) {
    let delta = to - from;
    let t = ((pointer - from).dot(delta) / delta.length_sq().max(0.0001)).clamp(0.0, 1.0);
    (t, (from + delta * t).distance_sq(pointer))
}

pub const CONTROL_HEIGHT: f32 = 30.0;
/// Minimum hit height for compact toolbar actions at the standard text size.
pub const COMPACT_CONTROL_HEIGHT: f32 = 24.0;
pub const CONTROL_ICON_SIZE: f32 = 16.0;
/// Default delay before transient busy/loading indicators appear.
///
/// Sub-threshold operations complete without flashing spinners for a few frames.
pub const LOADING_SHOW_DELAY_SECS: f64 = 0.18;

/// Returns `true` only after `active` has remained set for at least `delay_secs`.
///
/// Tracks per-indicator start time in `ctx` memory and schedules a repaint at the
/// expiry boundary so fast operations never flash a brief spinner.
pub fn debounced_busy(ctx: &egui::Context, id: egui::Id, active: bool, delay_secs: f64) -> bool {
    if !active {
        ctx.data_mut(|data| {
            data.remove_temp::<f64>(id);
        });
        return false;
    }
    let now = ctx.input(|input| input.time);
    let started_at = ctx.data_mut(|data| match data.get_temp::<f64>(id) {
        Some(existing) if existing <= now => existing,
        _ => {
            data.insert_temp(id, now);
            now
        }
    });
    let elapsed = (now - started_at).max(0.0);
    if elapsed >= delay_secs {
        true
    } else {
        let remaining = (delay_secs - elapsed).max(0.01);
        if let Ok(wait) = std::time::Duration::try_from_secs_f64(remaining) {
            ctx.request_repaint_after(wait);
        }
        false
    }
}

/// Allocates a constant-footprint `size` slot and paints a debounced spinner + optional label
/// inside it once `active` persists past [`LOADING_SHOW_DELAY_SECS`].
pub fn loading_slot_sized(
    ui: &mut Ui,
    id: egui::Id,
    active: bool,
    label: Option<&str>,
    size: Vec2,
    palette: &AppPalette,
) -> bool {
    let visible = debounced_busy(ui.ctx(), id, active, LOADING_SHOW_DELAY_SECS);
    let colors = WorkbenchColors::from_palette(palette);
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(size);
            ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
            if visible {
                ui.add(egui::Spinner::new().size(CONTROL_ICON_SIZE));
                if let Some(text) = label {
                    ui.add(
                        egui::Label::new(
                            RichText::new(text)
                                .size(BODY_FONT_SIZE)
                                .color(colors.text_muted),
                        )
                        .truncate(),
                    );
                }
            }
        },
    );
    visible
}

/// Allocates a fixed `width × CONTROL_HEIGHT` loading slot without shifting sibling controls.
pub fn loading_slot(
    ui: &mut Ui,
    id: egui::Id,
    active: bool,
    label: Option<&str>,
    width: f32,
    palette: &AppPalette,
) -> bool {
    loading_slot_sized(
        ui,
        id,
        active,
        label,
        Vec2::new(width, CONTROL_HEIGHT),
        palette,
    )
}

/// Allocates a constant icon-sized spinner slot so inline busy state never shifts neighbors.
pub fn loading_icon_slot(ui: &mut Ui, id: egui::Id, active: bool, tooltip: &str) -> bool {
    let visible = debounced_busy(ui.ctx(), id, active, LOADING_SHOW_DELAY_SECS);
    let slot_size = Vec2::splat(CONTROL_ICON_SIZE + 4.0);
    ui.allocate_ui_with_layout(
        slot_size,
        egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
        |ui| {
            ui.set_min_size(slot_size);
            ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
            if visible {
                let spinner = ui.add(egui::Spinner::new().size(CONTROL_ICON_SIZE));
                if !tooltip.is_empty() {
                    spinner.on_hover_text(tooltip);
                }
            }
        },
    );
    visible
}
/// Returns the unfiltered wheel movement for a canvas gesture.
pub fn wheel_delta(ctx: &egui::Context) -> Vec2 {
    wheel_movement(ctx, |phase, zoom| !zoom && phase == egui::TouchPhase::Move)
}

/// Returns wheel movement including any delta sent with the start of a gesture.
pub fn wheel_delta_including_start(ctx: &egui::Context) -> Vec2 {
    wheel_movement(ctx, |phase, zoom| {
        !zoom && matches!(phase, egui::TouchPhase::Start | egui::TouchPhase::Move)
    })
}

/// Returns only the first wheel event's movement, including modified zoom
/// gestures. Use with widgets that already process egui's subsequent deltas.
pub fn wheel_start_delta(ctx: &egui::Context) -> Vec2 {
    wheel_movement(ctx, |phase, _| phase == egui::TouchPhase::Start)
}

fn wheel_movement(ctx: &egui::Context, include: impl Fn(egui::TouchPhase, bool) -> bool) -> Vec2 {
    let options = ctx.options(|options| options.input_options);
    ctx.input(|input| {
        input.events.iter().fold(Vec2::ZERO, |total, event| {
            let egui::Event::MouseWheel {
                unit,
                delta,
                modifiers,
                phase,
                ..
            } = event
            else {
                return total;
            };
            if !include(*phase, modifiers.matches_any(options.zoom_modifier)) {
                return total;
            }
            let points = match unit {
                egui::MouseWheelUnit::Point => 1.0,
                egui::MouseWheelUnit::Line => options.line_scroll_speed,
                egui::MouseWheelUnit::Page => input.viewport_rect().height(),
            };
            let delta = if modifiers.matches_any(options.horizontal_scroll_modifier) {
                egui::vec2(delta.x + delta.y, 0.0)
            } else if modifiers.matches_any(options.vertical_scroll_modifier) {
                egui::vec2(0.0, delta.x + delta.y)
            } else {
                *delta
            };
            total + delta * points
        })
    })
}

pub const SMALL_FONT_SIZE: f32 = 12.0;
pub const BODY_FONT_SIZE: f32 = 14.0;
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const BUTTON_PADDING_X: f32 = 10.0;
pub const BUTTON_PADDING_Y: f32 = 5.0;
pub const ITEM_SPACING_X: f32 = 8.0;
pub const ITEM_SPACING_Y: f32 = 6.0;
pub const BADGE_PADDING_X: f32 = 6.0;
pub const BADGE_PADDING_Y: f32 = 2.0;
pub const PANEL_INSET: f32 = 12.0;
pub const CONTROL_GROUP_INSET_Y: f32 = 6.0;
pub const CONTROL_ROW_INSET_Y: f32 = 5.0;
pub const FOOTER_INSET_Y: f32 = 6.0;
pub const BADGE_CORNER_RADIUS: f32 = 3.0;
pub const PANEL_CORNER_RADIUS: f32 = 6.0;
pub const CARD_CORNER_RADIUS: f32 = 8.0;

/// Fades an infinite canvas into its background along all four visible edges.
///
/// Paints eight gradient quads with a transparent center, clipped to `rect` and
/// the painter's existing bounds. Call after canvas content and before floating
/// controls or hover cards. Painting does not affect camera coordinates or hit testing.
/// `fade_size` is in logical pixels, capped at one quarter of each dimension;
/// empty/non-finite bounds and non-positive/non-finite sizes draw nothing.
pub fn paint_canvas_edge_fade(
    painter: &egui::Painter,
    rect: Rect,
    canvas_color: Color32,
    fade_size: f32,
) {
    if !rect.is_finite() || !rect.is_positive() || !fade_size.is_finite() || fade_size <= 0.0 {
        return;
    }
    let fade_w = fade_size.min(rect.width() * 0.25);
    let fade_h = fade_size.min(rect.height() * 0.25);
    let xs = [
        rect.left(),
        rect.left() + fade_w,
        rect.right() - fade_w,
        rect.right(),
    ];
    let ys = [
        rect.top(),
        rect.top() + fade_h,
        rect.bottom() - fade_h,
        rect.bottom(),
    ];
    let mut mesh = egui::Mesh::default();
    for (y, &py) in ys.iter().enumerate() {
        for (x, &px) in xs.iter().enumerate() {
            let color = if x == 0 || x == 3 || y == 0 || y == 3 {
                canvas_color
            } else {
                Color32::TRANSPARENT
            };
            mesh.colored_vertex(Pos2::new(px, py), color);
        }
    }
    for y in 0..3_u32 {
        for x in 0..3_u32 {
            if x == 1 && y == 1 {
                continue;
            }
            let index = y * 4 + x;
            mesh.add_triangle(index, index + 1, index + 5);
            mesh.add_triangle(index, index + 5, index + 4);
        }
    }
    painter
        .with_clip_rect(rect.intersect(painter.clip_rect()))
        .add(egui::Shape::mesh(mesh));
}

/// Keeps the regular help text available while explaining why a disabled control cannot run.
pub fn on_hover_text_with_disabled_reason(
    response: egui::Response,
    hover_text: impl Into<egui::WidgetText>,
    disabled_reason: impl Into<egui::WidgetText>,
) -> egui::Response {
    response
        .on_hover_text(hover_text)
        .on_disabled_hover_text(disabled_reason)
}
pub const HEADING_FONT_SIZE: f32 = 20.0;
pub const SUBHEADING_FONT_SIZE: f32 = 16.0;
pub const MONO_FONT_SIZE: f32 = 13.0;
pub const CONTROL_CORNER_RADIUS: f32 = 6.0;

/// A readable, content-sized annotation on an image or other preview canvas.
pub struct CanvasBadge<'a> {
    pub heading: &'a str,
    pub value: Option<&'a str>,
    pub accent: Option<Color32>,
}

impl CanvasBadge<'_> {
    pub fn paint(
        &self,
        painter: &egui::Painter,
        position: Pos2,
        anchor: egui::Align2,
        bounds: Rect,
        max_width: f32,
        palette: &AppPalette,
    ) -> Rect {
        let bounds = bounds.intersect(painter.clip_rect());
        if !bounds.is_positive() {
            return Rect::NOTHING;
        }
        let painter = painter.with_clip_rect(bounds);
        let background = hex_to_c32(&palette.colors.surface_recessed);
        let heading_color = contrast_text_c32(
            background,
            Some(hex_to_c32(&palette.colors.text_secondary)),
            palette,
        );
        let value_color = contrast_text_c32(
            background,
            self.accent
                .or(Some(hex_to_c32(&palette.colors.text_primary))),
            palette,
        );
        let padding = Vec2::new(8.0, 5.0);
        let heading_font = FontId::proportional(BODY_FONT_SIZE);
        let value_font = FontId::monospace(MONO_FONT_SIZE);
        let natural_width = painter
            .layout_no_wrap(self.heading.to_owned(), heading_font.clone(), heading_color)
            .size()
            .x
            .max(
                self.value
                    .map(|value| {
                        painter
                            .layout_no_wrap(value.to_owned(), value_font.clone(), value_color)
                            .size()
                            .x
                    })
                    .unwrap_or(0.0),
            );
        let width = (natural_width + padding.x * 2.0)
            .min(max_width)
            .min(bounds.width())
            .max(1.0);
        let text_width = (width - padding.x * 2.0).max(1.0);
        let heading = painter.layout(
            self.heading.to_owned(),
            heading_font,
            heading_color,
            text_width,
        );
        let value = self
            .value
            .map(|value| painter.layout(value.to_owned(), value_font, value_color, text_width));
        let heading_height = heading.size().y;
        let value_height = value
            .as_ref()
            .map(|galley| galley.size().y + 2.0)
            .unwrap_or(0.0);
        let size = Vec2::new(width, heading_height + value_height + padding.y * 2.0);
        let rect = clamp_overlay_rect(anchor.anchor_size(position, size).min, size, bounds);
        painter.rect_filled(rect, CornerRadius::from(CONTROL_CORNER_RADIUS), background);
        painter.rect_stroke(
            rect,
            CornerRadius::from(CONTROL_CORNER_RADIUS),
            Stroke::new(
                1.0_f32,
                self.accent
                    .unwrap_or_else(|| hex_to_c32(&palette.colors.surface_panel)),
            ),
            egui::StrokeKind::Middle,
        );
        let text_min = rect.min + padding;
        painter.galley(text_min, heading, heading_color);
        if let Some(value) = value {
            painter.galley(
                text_min + Vec2::new(0.0, heading_height + 2.0),
                value,
                value_color,
            );
        }
        rect
    }
}

/// Draws the shared comparison handle and returns its matching hit radius.
pub fn paint_split_handle(painter: &egui::Painter, center: Pos2, palette: &AppPalette) -> f32 {
    paint_split_handle_state(painter, center, false, palette)
}

/// Draws the comparison handle with optional hover/active emphasis and returns its hit radius.
pub fn paint_split_handle_state(
    painter: &egui::Painter,
    center: Pos2,
    active: bool,
    palette: &AppPalette,
) -> f32 {
    let colors = WorkbenchColors::from_palette(palette);
    let background = if active { colors.panel } else { colors.raised };
    let foreground = contrast_text_c32(background, Some(colors.text_primary), palette);
    let radius = CONTROL_HEIGHT * 0.5;
    let ring = if active { colors.focus } else { colors.accent };
    painter.circle(
        center,
        radius,
        background,
        Stroke::new(if active { 2.5_f32 } else { 1.5_f32 }, ring),
    );
    Icon::Swap.paint(
        painter,
        Rect::from_center_size(center, Vec2::splat(CONTROL_ICON_SIZE)),
        foreground,
    );
    radius
}

/// Hit-tests both the divider strip and its measured circular handle.
pub fn split_handle_hit_test(
    pointer: Option<Pos2>,
    image: Rect,
    center: Pos2,
    radius: f32,
    strip_half_width: f32,
) -> bool {
    pointer.is_some_and(|point| {
        ((point.x - center.x).abs() <= strip_half_width
            && point.y >= image.top()
            && point.y <= image.bottom())
            || point.distance(center) <= radius
    })
}

/// Places a floating overlay inside its visible canvas whenever it fits.
pub fn clamp_overlay_rect(ideal_min: Pos2, size: Vec2, bounds: Rect) -> Rect {
    let max_x = (bounds.max.x - size.x).max(bounds.min.x);
    let max_y = (bounds.max.y - size.y).max(bounds.min.y);
    Rect::from_min_size(
        Pos2::new(
            ideal_min.x.clamp(bounds.min.x, max_x),
            ideal_min.y.clamp(bounds.min.y, max_y),
        ),
        size,
    )
}

/// Set readable workbench defaults. Secondary text uses color and weight for
/// hierarchy; `.small()` must remain as legible as ordinary control labels.
pub fn configure_workbench_style(ctx: &egui::Context) {
    crate::icons::install_image_loaders(ctx);
    use little_clip_core::font_assets::{CJK_FONT_BYTES, EMOJI_FONT_BYTES, LANGUAGE_FONTS};
    let mut fonts = egui::FontDefinitions::default();
    const FIRA: &[u8] =
        include_bytes!("../../little-clip-render/assets/fonts/FiraSans-Regular.ttf");
    fonts
        .font_data
        .insert("Fira Sans".into(), egui::FontData::from_static(FIRA).into());
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "Fira Sans".into());
    let fallback = LANGUAGE_FONTS.iter().copied().chain([
        ("Noto Sans CJK JP", CJK_FONT_BYTES),
        ("Noto Emoji Full", EMOJI_FONT_BYTES),
    ]);
    for (name, bytes) in fallback {
        fonts
            .font_data
            .insert(name.into(), egui::FontData::from_static(bytes).into());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push(name.into());
        }
    }
    // Arabic needs spaces and punctuation in the same shaped run as the
    // letters. Fallback per word splits the line into left-to-right pieces.
    let mut arabic = fonts.families[&FontFamily::Proportional].clone();
    let arabic_name = "Noto Sans Arabic";
    arabic.retain(|name| name != arabic_name);
    arabic.insert(0, arabic_name.to_owned());
    fonts
        .families
        .insert(FontFamily::Name(arabic_name.into()), arabic);
    // Opt-in display face. Default UI and editor fonts keep their metrics.
    const KODE: &[u8] =
        include_bytes!("../../little-clip-render/assets/fonts/KodeMono[ROND,wdth,wght].ttf");
    fonts
        .font_data
        .insert("Kode Mono".into(), egui::FontData::from_static(KODE).into());
    fonts.families.insert(
        FontFamily::Name("Kode Mono".into()),
        vec!["Kode Mono".into()],
    );
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(SMALL_FONT_SIZE, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Body,
            FontId::new(BODY_FONT_SIZE, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(BODY_FONT_SIZE, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(HEADING_FONT_SIZE, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(MONO_FONT_SIZE, FontFamily::Monospace),
        );
        style.spacing.interact_size.y = CONTROL_HEIGHT;
        style.spacing.button_padding = Vec2::new(BUTTON_PADDING_X, BUTTON_PADDING_Y);
        style.spacing.item_spacing = Vec2::new(ITEM_SPACING_X, ITEM_SPACING_Y);
    });
}

/// Minimum width shared by related buttons, measured from their longest label.
pub fn equal_button_width(ui: &Ui, labels: &[&str], with_icon: bool) -> f32 {
    let font = TextStyle::Button.resolve(ui.style());
    let text_width = ui.fonts_mut(|fonts| {
        labels
            .iter()
            .map(|label| {
                fonts
                    .layout_no_wrap((*label).to_owned(), font.clone(), Color32::WHITE)
                    .size()
                    .x
            })
            .fold(0.0_f32, f32::max)
    });
    text_width.ceil()
        + 2.0 // Round up and allow for egui's strong-text expansion.
        + 2.0 * ui.spacing().button_padding.x
        + if with_icon {
            CONTROL_ICON_SIZE + ui.spacing().icon_spacing
        } else {
            0.0
        }
}

/// Equal button width that fills available space while allowing a wrapped row.
pub fn wrapped_equal_button_width(
    ui: &Ui,
    labels: &[&str],
    with_icon: bool,
    max_columns: usize,
) -> f32 {
    let minimum = equal_button_width(ui, labels, with_icon);
    let spacing = ui.spacing().item_spacing.x;
    let available = ui.available_width().max(1.0);
    let columns = (((available + spacing) / (minimum + spacing)).floor() as usize)
        .clamp(1, max_columns.min(labels.len()).max(1));
    (available - spacing * (columns - 1) as f32) / columns as f32
}

/// Calculates an effective foreground Color32 that meets WCAG 2.1 4.5:1 contrast
/// against `bg`. If `bg` is semi-transparent, it is alpha-composited against
/// the theme's panel background. Call `contrast_text_c32_on` for another surface.
pub fn contrast_text_c32(
    bg: Color32,
    preferred_fg: Option<Color32>,
    palette: &AppPalette,
) -> Color32 {
    contrast_text_c32_on(
        bg,
        WorkbenchColors::from_palette(palette).recessed,
        preferred_fg,
        palette,
    )
}

/// Choose readable text for a fill painted over a known opaque surface.
pub fn contrast_text_c32_on(
    bg: Color32,
    surface: Color32,
    preferred_fg: Option<Color32>,
    palette: &AppPalette,
) -> Color32 {
    let effective_bg = composited_rgb(bg, surface);

    if let Some(pref) = preferred_fg {
        let pref_rgb = (pref.r(), pref.g(), pref.b());
        if contrast_ratio(effective_bg, pref_rgb) >= 4.5 {
            return pref;
        }
    }

    let hex_bg = format!(
        "#{:02x}{:02x}{:02x}",
        effective_bg.0, effective_bg.1, effective_bg.2
    );
    let pref_hex = preferred_fg.map(|c| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()));
    let fg_hex = palette.contrast_pair_fg(&hex_bg, pref_hex.as_deref());
    hex_to_c32(&fg_hex)
}

/// Preserve the trace hue while increasing contrast on the actual plot or legend surface.
pub fn trace_ink(surface: Color32, preferred: Color32) -> Color32 {
    let rgb = |c: Color32| (c.r(), c.g(), c.b());
    let background = rgb(surface);
    let contrast = |c| contrast_ratio(background, rgb(c));
    if contrast(preferred) >= 4.5 {
        return preferred;
    }
    let target = if contrast(Color32::BLACK) > contrast(Color32::WHITE) {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    for step in 1..16 {
        let candidate = preferred.lerp_to_gamma(target, step as f32 / 16.);
        if contrast(candidate) >= 4.5 {
            return candidate;
        }
    }
    target
}

fn composited_rgb(fill: Color32, surface: Color32) -> (u8, u8, u8) {
    let foreground = egui::Rgba::from(fill);
    let background = egui::Rgba::from(surface);
    let remaining = 1.0 - foreground.a();
    let result = Color32::from(egui::Rgba::from_rgb(
        foreground.r() + background.r() * remaining,
        foreground.g() + background.g() * remaining,
        foreground.b() + background.b() * remaining,
    ));
    (result.r(), result.g(), result.b())
}

// Resolve label and icon colors at layout time. add_enabled can replace
// the accent surface with a neutral one after construction.
struct ButtonContent<'a> {
    image: Option<egui::Image<'a>>,
    text: Option<RichText>,
}
impl<'a> ButtonContent<'a> {
    fn label(icon: Option<Icon>, text: RichText) -> Self {
        Self {
            image: icon.map(|i| i.image(CONTROL_ICON_SIZE)),
            text: Some(text),
        }
    }
    fn button(self, fg: Color32) -> egui::Button<'a> {
        let text = self.text.map(|t| t.color(fg));
        match (self.image, text) {
            (Some(image), Some(text)) => egui::Button::image_and_text(image.tint(fg), text),
            (Some(image), None) => egui::Button::image(image.tint(fg)),
            (None, text) => egui::Button::new(text.unwrap_or_default()),
        }
    }
}

/// A native egui button with a shared clean flat surface. Native layout, input,
/// accessibility, and disabled-state fading stay with egui.
pub struct StyledButton<'a> {
    content: ButtonContent<'a>,
    foreground: Color32,
    size: Vec2,
    small: bool,
    fill: Color32,
    hover_fill: Color32,
    shade: Color32,
    stroke: Stroke,
    hover_border: Color32,
    focus_color: Color32,
    rounding: CornerRadius,
}

fn tint_preserving_contrast(
    fill: Color32,
    target: Color32,
    preferred_t: f32,
    fallback_t: f32,
    foreground: Color32,
) -> Color32 {
    let candidate = Color32::from(egui::lerp(
        egui::Rgba::from(fill)..=egui::Rgba::from(target),
        preferred_t,
    ));
    if fill.a() == 255
        && contrast_ratio(
            (candidate.r(), candidate.g(), candidate.b()),
            (foreground.r(), foreground.g(), foreground.b()),
        ) >= 4.5
    {
        return candidate;
    }
    let endpoint =
        if little_clip_core::palette::relative_luminance(
            foreground.r(),
            foreground.g(),
            foreground.b(),
        ) > little_clip_core::palette::relative_luminance(fill.r(), fill.g(), fill.b())
        {
            Color32::from_black_alpha(fill.a())
        } else {
            Color32::from_white_alpha(fill.a())
        };
    egui::lerp(
        egui::Rgba::from(fill)..=egui::Rgba::from(endpoint),
        fallback_t,
    )
    .into()
}

impl<'a> StyledButton<'a> {
    fn new(
        content: ButtonContent<'a>,
        fill: Color32,
        foreground: Color32,
        border: Color32,
        hover_border: Color32,
        focus_color: Color32,
    ) -> Self {
        let fill_lum = little_clip_core::palette::relative_luminance(fill.r(), fill.g(), fill.b());
        let hover_target = if fill_lum < 0.35 {
            Color32::from_white_alpha(fill.a())
        } else {
            Color32::from_black_alpha(fill.a())
        };
        let hover_fill = tint_preserving_contrast(fill, hover_target, 0.08, 0.05, foreground);
        let shade = tint_preserving_contrast(
            fill,
            Color32::from_black_alpha(fill.a()),
            0.14,
            0.09,
            foreground,
        );
        Self {
            content,
            foreground,
            size: Vec2::ZERO,
            small: false,
            fill,
            hover_fill,
            shade,
            stroke: Stroke::new(1.0_f32, border),
            hover_border,
            focus_color,
            rounding: CornerRadius::from(CONTROL_CORNER_RADIUS),
        }
    }

    pub fn min_size(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }

    /// Uses egui's inline button size without imposing the standard control height.
    ///
    /// Retains native horizontal padding and the shared surface. Use this for
    /// compact toolbars and footers whose existing height must stay unchanged.
    pub fn small(mut self) -> Self {
        self.small = true;
        self.size = Vec2::ZERO;
        self
    }

    /// Uses the shared compact toolbar height while retaining native button input.
    pub fn compact(self) -> Self {
        self.small()
            .min_size(Vec2::new(0.0, COMPACT_CONTROL_HEIGHT))
    }

    pub fn stroke(mut self, stroke: impl Into<Stroke>) -> Self {
        self.stroke = stroke.into();
        self
    }

    pub fn corner_radius(mut self, rounding: impl Into<CornerRadius>) -> Self {
        self.rounding = rounding.into();
        self
    }
}

impl egui::Widget for StyledButton<'_> {
    fn ui(self, ui: &mut egui::Ui) -> Response {
        let background = ui.painter().add(egui::Shape::Noop);
        let fg = if ui.is_enabled() {
            self.foreground
        } else {
            ui.visuals().text_color()
        };
        let mut button = self.content.button(fg);
        if self.small {
            button = button.small();
        }
        let response = ui.add(
            button
                .min_size(self.size)
                .frame(true)
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::NONE),
        );
        if ui.is_rect_visible(response.rect) {
            let rect = response.rect;
            let mut shapes = Vec::with_capacity(2);
            if !ui.is_enabled() {
                let disabled_fill = ui.visuals().widgets.noninteractive.weak_bg_fill;
                let disabled_stroke = Stroke::new(
                    self.stroke.width,
                    ui.visuals().widgets.noninteractive.bg_stroke.color,
                );
                shapes.push(egui::Shape::rect_filled(rect, self.rounding, disabled_fill));
                if disabled_stroke.width > 0.0 {
                    shapes.push(egui::Shape::rect_stroke(
                        rect,
                        self.rounding,
                        disabled_stroke,
                        egui::StrokeKind::Inside,
                    ));
                }
            } else {
                let pressed = response.is_pointer_button_down_on();
                let hovered = response.hovered();
                let fill = if pressed {
                    self.shade
                } else if hovered {
                    self.hover_fill
                } else {
                    self.fill
                };
                let stroke = if hovered || pressed {
                    Stroke::new(self.stroke.width.max(1.0), self.hover_border)
                } else {
                    self.stroke
                };
                shapes.push(egui::Shape::rect_filled(rect, self.rounding, fill));
                if stroke.width > 0.0 {
                    shapes.push(egui::Shape::rect_stroke(
                        rect,
                        self.rounding,
                        stroke,
                        egui::StrokeKind::Inside,
                    ));
                }
                if response.has_focus() {
                    shapes.push(egui::Shape::rect_stroke(
                        rect.expand(1.5),
                        CornerRadius::from(self.rounding.nw.saturating_add(1)),
                        Stroke::new(2.0_f32, self.focus_color),
                        egui::StrokeKind::Outside,
                    ));
                }
            }
            ui.painter().set(background, egui::Shape::Vec(shapes));
        }
        response
    }
}

/// Rounded linear gradient shared by raised buttons and recessed slider tracks.
pub fn gradient_surface(
    rect: Rect,
    radius: f32,
    start: Color32,
    end: Color32,
    horizontal: bool,
) -> egui::Shape {
    let radius = radius
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5)
        .max(0.0);
    let mut mesh = egui::epaint::Mesh::default();
    let color_at = |pos: Pos2| {
        let t = if horizontal {
            (pos.x - rect.left()) / rect.width()
        } else {
            (pos.y - rect.top()) / rect.height()
        };
        Color32::from(egui::lerp(
            egui::Rgba::from(start)..=egui::Rgba::from(end),
            t.clamp(0.0, 1.0),
        ))
    };
    mesh.colored_vertex(rect.center(), color_at(rect.center()));
    for (center, angle) in [
        (rect.right_top() + egui::vec2(-radius, radius), -90.0_f32),
        (rect.right_bottom() + egui::vec2(-radius, -radius), 0.0),
        (rect.left_bottom() + egui::vec2(radius, -radius), 90.0),
        (rect.left_top() + egui::vec2(radius, radius), 180.0),
    ] {
        for step in 0..=6 {
            let angle = (angle + step as f32 * 15.0).to_radians();
            let pos = center + radius * egui::vec2(angle.cos(), angle.sin());
            mesh.colored_vertex(pos, color_at(pos));
        }
    }
    let count = mesh.vertices.len() as u32;
    for index in 1..count {
        mesh.add_triangle(0, index, if index + 1 == count { 1 } else { index + 1 });
    }
    egui::Shape::mesh(mesh)
}

/// Builds an `egui::Button` where the text color is GUARANTEED to meet WCAG 2.1 4.5:1
/// contrast against the button's background `fill`.
pub fn themed_button<'a>(
    text: impl Into<String>,
    fill: Color32,
    preferred_fg: Option<Color32>,
    palette: &AppPalette,
) -> StyledButton<'a> {
    let colors = WorkbenchColors::from_palette(palette);
    let fg = contrast_text_c32(fill, preferred_fg, palette);
    StyledButton::new(
        ButtonContent::label(None, RichText::new(text.into())),
        fill,
        fg,
        colors.border_subtle,
        colors.accent,
        colors.focus,
    )
}

/// Standard mode/tab toggle button with guaranteed WCAG contrast in both active and inactive states.
pub fn mode_tab_button<'a>(
    label: impl Into<String>,
    is_active: bool,
    palette: &AppPalette,
) -> StyledButton<'a> {
    mode_tab_button_icon(None, label, is_active, palette)
}

/// Mode/tab toggle button with optional SVG icon and guaranteed WCAG contrast in both active and inactive states.
pub fn mode_tab_button_icon<'a>(
    icon: Option<Icon>,
    label: impl Into<String>,
    is_active: bool,
    palette: &AppPalette,
) -> StyledButton<'a> {
    let colors = WorkbenchColors::from_palette(palette);
    let (bg, pref_fg) = if is_active {
        (colors.accent, colors.text_primary)
    } else {
        (colors.raised, colors.text_secondary)
    };
    let fg = contrast_text_c32(bg, Some(pref_fg), palette);
    let border_fg = if is_active {
        colors.accent
    } else {
        colors.border_subtle
    };
    let hover_border = if is_active { fg } else { colors.accent };
    let btn = ButtonContent::label(icon, RichText::new(label.into()).strong());

    StyledButton::new(btn, bg, fg, border_fg, hover_border, colors.focus)
        .min_size(Vec2::new(0.0, CONTROL_HEIGHT))
}

/// Standard primary action button (e.g. Copy, Save, Apply) with guaranteed WCAG contrast.
pub fn action_button<'a>(
    label: impl Into<String>,
    fill: Color32,
    palette: &AppPalette,
) -> StyledButton<'a> {
    action_button_icon(None, label, fill, palette)
}

/// Primary action button with an optional SVG icon.
pub fn action_button_icon<'a>(
    icon: Option<Icon>,
    label: impl Into<String>,
    fill: Color32,
    palette: &AppPalette,
) -> StyledButton<'a> {
    let colors = WorkbenchColors::from_palette(palette);
    let fg = contrast_text_c32(fill, Some(colors.text_primary), palette);
    let btn = ButtonContent::label(icon, RichText::new(label.into()).strong());
    StyledButton::new(btn, fill, fg, fill, colors.accent, colors.focus)
        .min_size(Vec2::new(0.0, CONTROL_HEIGHT))
}

/// Standard secondary / subtle button (e.g. Reset, Cancel, Clear, Fit) with guaranteed WCAG contrast.
pub fn secondary_button<'a>(
    label: impl Into<String>,
    fill: Color32,
    palette: &AppPalette,
) -> StyledButton<'a> {
    secondary_button_icon(None, label, fill, palette)
}

/// Secondary button with an optional SVG icon.
pub fn secondary_button_icon<'a>(
    icon: Option<Icon>,
    label: impl Into<String>,
    fill: Color32,
    palette: &AppPalette,
) -> StyledButton<'a> {
    let colors = WorkbenchColors::from_palette(palette);
    let fg = contrast_text_c32(fill, Some(colors.text_secondary), palette);
    let btn = ButtonContent::label(icon, RichText::new(label.into()));
    StyledButton::new(
        btn,
        fill,
        fg,
        colors.border_subtle,
        colors.accent,
        colors.focus,
    )
    .min_size(Vec2::new(0.0, CONTROL_HEIGHT))
}

/// Standard danger / escape / dismiss button (e.g. Close, Delete, Burn) with guaranteed WCAG contrast.
pub fn danger_button<'a>(
    label: impl Into<String>,
    fill: Color32,
    palette: &AppPalette,
) -> StyledButton<'a> {
    danger_button_icon(None, label, fill, palette)
}

/// Danger button with an optional SVG icon.
pub fn danger_button_icon<'a>(
    icon: Option<Icon>,
    label: impl Into<String>,
    fill: Color32,
    palette: &AppPalette,
) -> StyledButton<'a> {
    let colors = WorkbenchColors::from_palette(palette);
    let fg = contrast_text_c32(fill, Some(colors.text_primary), palette);
    let btn = ButtonContent::label(icon, RichText::new(label.into()).strong());
    StyledButton::new(btn, fill, fg, colors.danger, colors.danger, colors.focus)
        .min_size(Vec2::new(0.0, CONTROL_HEIGHT))
}

/// Standalone icon button without text (useful for compact toolbars, zoom controls, playback).
pub fn icon_button<'a>(
    icon: Icon,
    size: f32,
    fill: Color32,
    preferred_fg: Option<Color32>,
    palette: &AppPalette,
) -> StyledButton<'a> {
    let colors = WorkbenchColors::from_palette(palette);
    let fg = contrast_text_c32(fill, preferred_fg.or(Some(colors.text_primary)), palette);
    StyledButton::new(
        ButtonContent {
            image: Some(icon.image(size)),
            text: None,
        },
        fill,
        fg,
        colors.border_subtle,
        colors.accent,
        colors.focus,
    )
    .min_size(Vec2::splat(CONTROL_HEIGHT))
}

/// Returns a process-local monotonic clock for feedback without an egui context.
///
/// Use the same clock when setting and rendering a toast. File timestamps and
/// generated filenames retain wall time; playback/worker deadlines keep their
/// existing clocks. This value is never persisted or sent over IPC.
pub fn feedback_time() -> f64 {
    static START: std::sync::LazyLock<std::time::Instant> =
        std::sync::LazyLock::new(std::time::Instant::now);
    START.elapsed().as_secs_f64()
}

/// Notification text and its SVG icon are kept separate from clipboard content.
#[derive(Debug, Clone)]
pub struct StatusMessage {
    pub icon: Icon,
    pub text: String,
    is_error: bool,
}

impl StatusMessage {
    pub fn as_str(&self) -> &str {
        &self.text
    }
    pub fn new(icon: Icon, text: impl Into<String>) -> Self {
        Self {
            icon,
            text: text.into(),
            is_error: false,
        }
    }

    /// Creates failure feedback retained until it is cleared or replaced.
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            icon: Icon::Alert,
            text: text.into(),
            is_error: true,
        }
    }

    fn visible(&self, started: f64, duration: f64, now: f64) -> bool {
        self.is_error || now - started < duration
    }

    fn schedule_expiry(&self, ui: &egui::Ui, started: f64, duration: f64, now: f64) {
        let remaining = duration - (now - started);
        if !self.is_error
            && remaining > 0.0
            && let Ok(delay) = std::time::Duration::try_from_secs_f64(remaining)
        {
            ui.ctx().request_repaint_after(delay);
        }
    }
}

impl From<String> for StatusMessage {
    fn from(text: String) -> Self {
        Self::new(Icon::Info, text)
    }
}

impl From<&str> for StatusMessage {
    fn from(text: &str) -> Self {
        Self::new(Icon::Info, text)
    }
}

impl std::ops::Deref for StatusMessage {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl PartialEq<str> for StatusMessage {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

impl PartialEq<&str> for StatusMessage {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

impl PartialEq<String> for StatusMessage {
    fn eq(&self, other: &String) -> bool {
        self.text == *other
    }
}

/// Feedback with timed information and persistent, explicitly marked failures.
///
/// Renderers schedule the expiry frame even when the host is otherwise idle.
/// Callers supply one consistent monotonic clock; setting or clearing feedback
/// replaces the previous state. Progress and unsaved state remain session-owned.
#[derive(Debug, Clone)]
pub struct StatusToast {
    toast: Option<(StatusMessage, f64)>,
    duration: f64,
}

impl Default for StatusToast {
    fn default() -> Self {
        Self {
            toast: None,
            duration: 4.0,
        }
    }
}

impl StatusToast {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_duration(duration: f64) -> Self {
        Self {
            toast: None,
            duration,
        }
    }

    pub fn set(&mut self, msg: impl Into<StatusMessage>, now: f64) {
        self.toast = Some((msg.into(), now));
    }

    pub fn clear(&mut self) {
        self.toast = None;
    }

    pub fn is_active(&self, now: f64) -> bool {
        self.active(now).is_some()
    }

    pub fn active(&self, now: f64) -> Option<&(StatusMessage, f64)> {
        self.toast
            .as_ref()
            .filter(|(msg, timestamp)| msg.visible(*timestamp, self.duration, now))
    }

    pub fn message(&self, now: f64) -> Option<&str> {
        self.active(now).map(|(msg, _)| msg.text.as_str())
    }

    pub fn render_opt(
        toast: &Option<(StatusMessage, f64)>,
        duration: f64,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        now: f64,
    ) {
        if let Some((msg, ts)) = toast
            && msg.visible(*ts, duration, now)
        {
            msg.schedule_expiry(ui, *ts, duration, now);
            let colors = WorkbenchColors::from_palette(palette);
            let color = if msg.is_error {
                colors.danger
            } else {
                colors.success
            };
            msg.icon.ui(ui, CONTROL_ICON_SIZE, color);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&msg.text)
                        .size(14.0)
                        .strong()
                        .color(color),
                )
                .truncate(),
            )
            .on_hover_text(&msg.text);
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui, now: f64, palette: &AppPalette) {
        if let Some((message, started)) = self.active(now) {
            message.schedule_expiry(ui, *started, self.duration, now);
            let colors = WorkbenchColors::from_palette(palette);
            let bg = if message.is_error {
                colors.danger
            } else {
                colors.accent
            };
            let fg = contrast_text_c32(bg, Some(colors.text_primary), palette);
            egui::Frame::NONE
                .fill(bg)
                .corner_radius(CornerRadius::from(CONTROL_CORNER_RADIUS))
                .inner_margin(egui::Margin::from(egui::vec2(BUTTON_PADDING_X, SPACE_XS)))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        message.icon.ui(ui, CONTROL_ICON_SIZE, fg);
                        ui.label(egui::RichText::new(&message.text).strong().color(fg));
                    });
                });
        }
    }

    /// Paints an optional toast as a non-layout-shifting floating foreground pill anchored to `anchor`.
    #[expect(
        clippy::too_many_arguments,
        reason = "Overlay renderer keeps toast state, expiry duration, context, id, anchor geometry, clock, and palette explicit"
    )]
    pub fn render_opt_overlay(
        toast: &Option<(StatusMessage, f64)>,
        duration: f64,
        ctx: &egui::Context,
        id: egui::Id,
        anchor: egui::Align2,
        offset: Vec2,
        now: f64,
        palette: &AppPalette,
    ) {
        let Some((message, ts)) = toast else {
            return;
        };
        if !message.visible(*ts, duration, now) {
            return;
        }
        let colors = WorkbenchColors::from_palette(palette);
        let (bg, border, icon_color, text_color) = if message.is_error {
            let fg = contrast_text_c32(colors.danger, Some(colors.text_primary), palette);
            (colors.danger, colors.danger, fg, fg)
        } else {
            (
                colors.panel,
                colors.border_subtle,
                colors.accent,
                colors.text_primary,
            )
        };
        let shadow = ctx
            .style_of(if palette.is_dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            })
            .visuals
            .popup_shadow;
        egui::Area::new(id)
            .order(egui::Order::Foreground)
            .interactable(false)
            .fade_in(false)
            .anchor(anchor, offset)
            .show(ctx, |ui| {
                message.schedule_expiry(ui, *ts, duration, now);
                egui::Frame::NONE
                    .fill(bg)
                    .stroke(Stroke::new(1.0_f32, border))
                    .corner_radius(CornerRadius::from(CONTROL_CORNER_RADIUS))
                    .shadow(shadow)
                    .inner_margin(egui::Margin::from(egui::vec2(BUTTON_PADDING_X, SPACE_XS)))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            message.icon.ui(ui, CONTROL_ICON_SIZE, icon_color);
                            ui.label(
                                egui::RichText::new(&message.text)
                                    .size(BODY_FONT_SIZE)
                                    .color(text_color),
                            );
                        });
                    });
            });
    }

    /// Paints this toast as a non-layout-shifting floating foreground overlay anchored to `anchor`.
    pub fn render_overlay(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        anchor: egui::Align2,
        offset: Vec2,
        now: f64,
        palette: &AppPalette,
    ) {
        Self::render_opt_overlay(
            &self.toast,
            self.duration,
            ctx,
            id,
            anchor,
            offset,
            now,
            palette,
        );
    }
}

/// Standard label + value indicator (e.g. "Matches: 120 B" or "Deletions: 4").
pub fn stat_pill(
    ui: &mut egui::Ui,
    label: &str,
    value: impl std::fmt::Display,
    val_color: Option<Color32>,
    palette: &AppPalette,
) {
    let colors = WorkbenchColors::from_palette(palette);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(SPACE_XS, 0.0);
        ui.label(egui::RichText::new(format!("{}:", label)).color(colors.text_muted));
        let color = val_color.unwrap_or(colors.accent);
        ui.label(
            egui::RichText::new(format!("{}", value))
                .monospace()
                .strong()
                .color(color),
        );
    });
}

/// Width of a status pill, including both sides of its border.
pub fn badge_pill_width(ui: &mut egui::Ui, label: &str) -> f32 {
    let font = egui::TextStyle::Small.resolve(ui.style());
    let text_width = ui.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(label.to_owned(), font, Color32::WHITE)
            .size()
            .x
    });
    text_width.ceil() + 2.0 * (BADGE_PADDING_X + 1.0)
}

/// Renders a standardized status pill for badges and counts.
pub fn badge_pill(ui: &mut egui::Ui, label: &str, accent: Option<Color32>, palette: &AppPalette) {
    let colors = WorkbenchColors::from_palette(palette);
    let bg = colors.raised;
    let fg = contrast_text_c32(bg, accent.or(Some(colors.text_secondary)), palette);
    egui::Frame::NONE
        .fill(bg)
        .corner_radius(CornerRadius::from(BADGE_CORNER_RADIUS))
        .stroke(Stroke::new(1.0_f32, accent.unwrap_or(colors.border_subtle)))
        .inner_margin(egui::Margin::from(egui::vec2(
            BADGE_PADDING_X,
            BADGE_PADDING_Y,
        )))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(label).small().color(fg));
        });
}

/// Pair a chart color with a readable label that uses the current theme.
pub fn legend_item(ui: &mut Ui, color: Color32, label: &str) {
    let side = ui.text_style_height(&TextStyle::Small) * 0.8;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
    ui.painter().rect_filled(rect, 2., color);
    ui.small(label);
}

/// Quiet uppercase section header with a subtle bottom hairline for sidebars and panels.
pub fn section_header(ui: &mut egui::Ui, title: &str, palette: &AppPalette) {
    section_header_content(ui, title, palette, |ui, label| {
        ui.label(label);
    });
}

/// Sidebar header with an adjacent action and the same divider as a plain header.
pub fn section_header_with_action(
    ui: &mut egui::Ui,
    title: &str,
    palette: &AppPalette,
    action: impl FnOnce(&mut egui::Ui),
) {
    section_header_content(ui, title, palette, |ui, label| {
        ui.horizontal(|ui| {
            ui.label(label);
            action(ui);
        });
    });
}

fn section_header_content(
    ui: &mut egui::Ui,
    title: &str,
    palette: &AppPalette,
    content: impl FnOnce(&mut egui::Ui, egui::RichText),
) {
    let colors = WorkbenchColors::from_palette(palette);
    ui.add_space(SPACE_XS);
    content(
        ui,
        egui::RichText::new(title.to_uppercase())
            .small()
            .color(colors.text_muted),
    );
    let rect = ui
        .allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover())
        .0;
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0_f32, colors.border_subtle),
    );
    ui.add_space(SPACE_XS);
}

/// Centered empty/unavailable view placeholder with muted icon, title, and optional subtitle.
pub fn empty_state(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    subtitle: Option<&str>,
    palette: &AppPalette,
) {
    let colors = WorkbenchColors::from_palette(palette);
    let area = ui.available_rect_before_wrap();
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.vertical_centered(|ui| {
            let content_h = if subtitle.is_some() { 76.0 } else { 52.0 };
            let top_pad = ((area.height() - content_h) * 0.42).max(SPACE_MD);
            ui.add_space(top_pad);
            icon.ui(ui, 28.0, colors.text_muted);
            ui.add_space(SPACE_SM);
            ui.label(
                egui::RichText::new(title)
                    .size(SUBHEADING_FONT_SIZE)
                    .color(colors.text_primary),
            );
            if let Some(subtitle) = subtitle {
                ui.add_space(SPACE_XS);
                ui.label(
                    egui::RichText::new(subtitle)
                        .small()
                        .color(colors.text_muted),
                );
            }
        });
    });
}

/// Shared floating modal window frame with panel fill, subtle border, radius, and shadow.
pub fn modal_window_frame(ctx: &egui::Context, palette: &AppPalette) -> egui::Frame {
    let colors = WorkbenchColors::from_palette(palette);
    egui::Frame::NONE
        .fill(colors.panel)
        .stroke(Stroke::new(1.0_f32, colors.border_subtle))
        .corner_radius(CornerRadius::from(8.0))
        .shadow(
            ctx.style_of(if palette.is_dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            })
            .visuals
            .window_shadow,
        )
        .inner_margin(egui::Margin::same(14))
}

/// Shared modal header row with optional accent icon, title, right-aligned close button,
/// and subtle bottom hairline. Returns `true` when the close button is clicked.
pub fn modal_header(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    title: &str,
    palette: &AppPalette,
) -> bool {
    let colors = WorkbenchColors::from_palette(palette);
    let close_clicked = ui
        .allocate_ui_with_layout(
            Vec2::new(ui.available_width(), ui.spacing().interact_size.y),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let clicked = ui
                    .add(
                        icon_button(
                            Icon::Close,
                            CONTROL_ICON_SIZE,
                            colors.raised,
                            Some(colors.text_secondary),
                            palette,
                        )
                        .compact(),
                    )
                    .on_hover_text("Close (Esc)")
                    .clicked();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if let Some(icon) = icon {
                        icon.ui(ui, 18.0, colors.accent);
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(title)
                                .size(SUBHEADING_FONT_SIZE)
                                .strong()
                                .color(colors.text_primary),
                        )
                        .truncate(),
                    );
                });
                clicked
            },
        )
        .inner;
    ui.add_space(SPACE_XS);
    let line_rect = ui
        .allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover())
        .0;
    ui.painter().line_segment(
        [line_rect.left_center(), line_rect.right_center()],
        Stroke::new(1.0_f32, colors.border_subtle),
    );
    ui.add_space(SPACE_SM);
    close_clicked
}

/// Renders a standard labeled readout pair in sidebars (e.g. "Dimensions", "Duration").
pub fn sidebar_readout(
    ui: &mut egui::Ui,
    label: &str,
    value: impl std::fmt::Display,
    val_color: Option<Color32>,
    palette: &AppPalette,
) {
    let colors = WorkbenchColors::from_palette(palette);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).color(colors.text_muted));
        let color = val_color.unwrap_or(colors.accent);
        ui.label(
            egui::RichText::new(format!("{}", value))
                .monospace()
                .strong()
                .color(color),
        );
    });
}

/// Actions emitted by the zoom control toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomAction {
    ZoomIn,
    ZoomOut,
    Fit,
}

/// Renders a standardized zoom toolbar with ZoomIn, ZoomOut, ZoomFit SVG icons and percentage label.
pub fn zoom_control_bar(
    ui: &mut egui::Ui,
    zoom_pct: u32,
    palette: &AppPalette,
) -> Option<ZoomAction> {
    let mut action = None;
    let colors = WorkbenchColors::from_palette(palette);
    let btn_bg = colors.raised;
    let zoom_in_btn = icon_button(Icon::ZoomIn, CONTROL_ICON_SIZE, btn_bg, None, palette);
    if ui
        .add(zoom_in_btn)
        .on_hover_text("Zoom In (+ / Ctrl+Wheel)")
        .clicked()
    {
        action = Some(ZoomAction::ZoomIn);
    }
    let zoom_out_btn = icon_button(Icon::ZoomOut, CONTROL_ICON_SIZE, btn_bg, None, palette);
    if ui
        .add(zoom_out_btn)
        .on_hover_text("Zoom Out (- / Ctrl+Wheel)")
        .clicked()
    {
        action = Some(ZoomAction::ZoomOut);
    }
    let fit_btn = secondary_button_icon(Some(Icon::ZoomFit), "Fit", btn_bg, palette);
    if ui
        .add(fit_btn)
        .on_hover_text("Fit Track / Window (Ctrl+0)")
        .clicked()
    {
        action = Some(ZoomAction::Fit);
    }
    let zoom_font = TextStyle::Monospace.resolve(ui.style());
    let readout_width = ui
        .fonts_mut(|fonts| {
            fonts
                .layout_no_wrap("1000%".to_owned(), zoom_font, colors.text_secondary)
                .size()
                .x
        })
        .ceil()
        .max(40.0);
    ui.allocate_ui_with_layout(
        Vec2::new(readout_width, CONTROL_HEIGHT),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.set_min_width(readout_width);
            ui.label(
                egui::RichText::new(format!("{zoom_pct}%"))
                    .monospace()
                    .color(colors.text_secondary),
            );
        },
    );
    action
}

/// Actual height of a single-line selection row at the current text scale.
pub fn selectable_text_row_height(ui: &Ui, minimum: f32) -> f32 {
    let font = TextStyle::Button.resolve(ui.style());
    (ui.fonts_mut(|fonts| fonts.row_height(&font)) + ui.spacing().button_padding.y * 2.0)
        .max(ui.spacing().interact_size.y)
        .max(minimum)
}

/// Draws one clipped, single-line selection row without expanding its host panel.
pub fn selectable_text_row(
    ui: &mut Ui,
    text: impl Into<String>,
    selected: bool,
    height: f32,
) -> Response {
    let pad_x = ui.spacing().button_padding.x * 2.0;
    let mut layout = egui::text::LayoutJob::simple(
        text.into(),
        TextStyle::Button.resolve(ui.style()),
        Color32::PLACEHOLDER,
        (ui.available_width() - pad_x).max(1.0),
    );
    layout.wrap.max_rows = 1;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(layout));
    ui.add_sized(
        Vec2::new(ui.available_width(), height),
        egui::Button::selectable(selected, galley),
    )
}

/// Paint a single line of diagram or table text with an ellipsis at the
/// available width. Long labels remain available to the owning hover target.
pub fn fitted_line(
    align: egui::Align2,
    p: &egui::Painter,
    rect: Rect,
    value: &str,
    size: f32,
    color: Color32,
) {
    paint_fitted_line(
        align,
        p,
        rect,
        value,
        FontId::proportional(size.clamp(7., 60.)),
        color,
    );
}

/// Paint one ellipsized line and return the space it actually uses. Adjacent
/// columns can take the leftover width without assuming a fixed glyph size.
pub fn paint_fitted_line(
    align: egui::Align2,
    p: &egui::Painter,
    rect: Rect,
    value: &str,
    font: FontId,
    color: Color32,
) -> f32 {
    if rect.width() < 5. || value.is_empty() {
        return 0.;
    }
    let mut job =
        egui::text::LayoutJob::simple_singleline(value.chars().take(192).collect(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let g = p.layout_job(job);
    let width = g.size().x;
    p.galley(align.align_size_within_rect(g.size(), rect).min, g, color);
    width
}

/// Choose an authored color from the supplied swatches or a transparent patch.
pub fn swatches(ui: &mut egui::Ui, selected: &str, colors: &[&str]) -> Option<String> {
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for &color in colors {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(27.0), egui::Sense::click());
            if color == "transparent" {
                ui.painter().rect_filled(rect, 4.0, Color32::WHITE);
                for (x, y) in [(0.0, 0.0), (1.0, 1.0)] {
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            rect.min + egui::vec2(x * 13.5, y * 13.5),
                            Vec2::splat(13.5),
                        ),
                        0.0,
                        Color32::LIGHT_GRAY,
                    );
                }
            } else if let Ok(value) = Color32::from_hex(color) {
                ui.painter().rect_filled(rect, 4.0, value);
            }
            ui.painter().rect_stroke(
                rect,
                4.,
                ui.visuals().widgets.noninteractive.bg_stroke,
                egui::StrokeKind::Inside,
            );
            let active = selected.eq_ignore_ascii_case(color);
            if active || response.has_focus() || response.hovered() {
                ui.painter().rect_stroke(
                    rect.expand(2.0),
                    5.0,
                    egui::Stroke::new(
                        if active { 2.0 } else { 1. },
                        ui.visuals().selection.stroke.color,
                    ),
                    egui::StrokeKind::Middle,
                );
            }
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, response.enabled(), active, color)
            });
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(color)
                .clicked()
            {
                chosen = Some(color.into());
            }
        }
    });
    chosen
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_drag_ends_at_the_first_primary_release_even_if_the_pointer_moves_and_clicks_again() {
        let ctx = egui::Context::default();
        let button = |pos, button, pressed| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Default::default(),
        };
        let start = egui::pos2(50., 55.);
        let stop = egui::pos2(140., 90.);
        let next = egui::pos2(310., 265.);
        use egui::PointerButton::{Primary, Secondary};
        let _ = crate::test_support::run_frame(
            &ctx,
            egui::RawInput {
                events: vec![
                    button(start, Primary, true),
                    egui::Event::PointerMoved(stop),
                    button(start, Secondary, false),
                    button(stop, Primary, false),
                    egui::Event::PointerMoved(next),
                    button(next, Primary, true),
                    button(next, Primary, false),
                    egui::Event::PointerGone,
                    button(next, Primary, true),
                ],
                ..Default::default()
            },
            |ctx| {
                assert!(ctx.input(|i| i.pointer.primary_down()));
                assert!(!ctx.input(drag_held));
                assert_eq!(ctx.input(primary_release), Some(stop));
                ctx.root_ui(|ui| {
                    let response =
                        ui.allocate_response(egui::vec2(300., 200.), egui::Sense::drag());
                    let offset = egui::vec2(20., 12.);
                    ctx.set_transform_layer(
                        response.layer_id,
                        egui::emath::TSTransform::from_translation(offset),
                    );
                    assert_eq!(drag_position(ui, &response), Some(stop - offset));
                });
            },
        );
    }

    #[test]
    fn plot_axes_round_trip_signed_values_and_reversed_screen_coordinates() {
        let x = super::PlotAxis::new([-5.0, 3.0], [91.0, 91.5]);
        let y = super::PlotAxis::new([-10.0, 10.0], [170.0, 50.0]);
        assert_eq!(x.screen_at(-1.0), 91.25);
        assert_eq!(x.value_at(91.25), -1.0);
        assert_eq!(y.screen_at(5.0), 80.0);
        assert_eq!(y.value_at(80.0), 5.0);
        assert_eq!(y.value_at(20.0), 15.0);
    }

    #[test]
    fn scale_about_keeps_the_pointer_fixed_in_one_and_two_dimensions() {
        let original = [-3.0, 9.0];
        let anchor = 6.0;
        let zoomed = original.map(|edge| super::scale_about(edge, anchor, 0.5));
        assert_eq!(zoomed, [1.5, 7.5]);
        assert_eq!(
            super::PlotAxis::new(zoomed, [0.0, 100.0]).screen_at(anchor),
            75.0
        );

        let anchor = egui::vec2(80.0, -25.0);
        let old_offset = egui::vec2(8.0, 20.0);
        let old_to_pointer = anchor - old_offset;
        let new_offset = super::scale_about(old_offset, anchor, 2.0);
        assert_eq!(new_offset + old_to_pointer * 2.0, anchor);
    }
    use super::*;
    use little_clip_core::config::WorkbenchAppearance;

    #[test]
    fn fitted_columns_use_actual_glyph_widths_and_respect_their_limits() {
        let context = egui::Context::default();
        let _ = crate::test_support::run_frame(&context, Default::default(), |ctx| {
            ctx.root_ui(|ui| {
                let put = |value: &str, width| {
                    paint_fitted_line(
                        egui::Align2::RIGHT_CENTER,
                        ui.painter(),
                        Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 24.)),
                        value,
                        FontId::monospace(12.),
                        Color32::WHITE,
                    )
                };
                assert_eq!(put("", 60.), 0.);
                let used = put("int", 96.);
                assert!(used > 0. && used < 36.);
                let name = "FK/UK  customer_id";
                let space = 214. - used - 10.;
                assert_eq!(put(name, space), put(name, 400.));
                assert!(put("long type name for a column", 80.) <= 80.);
            });
        });
    }

    #[test]
    fn canvas_edge_fade_keeps_the_center_clear_and_bounds_tiny_canvases() {
        for size in [Vec2::new(800.0, 600.0), Vec2::new(10.0, 8.0)] {
            let ctx = egui::Context::default();
            let rect = Rect::from_min_size(Pos2::new(100.0, 100.0), size);
            let color = Color32::from_gray(28);
            let output = crate::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 900.0))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            paint_canvas_edge_fade(ui.painter(), rect, color, 28.0)
                        })
                    });
                },
            );
            let shape = output
                .shapes
                .iter()
                .find(|shape| matches!(shape.shape, egui::Shape::Mesh(_)))
                .unwrap();
            assert_eq!(shape.clip_rect, rect);
            let egui::Shape::Mesh(mesh) = &shape.shape else {
                unreachable!()
            };
            assert_eq!(mesh.vertices.len(), 16);
            assert_eq!(mesh.indices.len(), 48);
            for vertex in &mesh.vertices {
                assert!(rect.contains(vertex.pos));
                let outer = vertex.pos.x == rect.left()
                    || vertex.pos.x == rect.right()
                    || vertex.pos.y == rect.top()
                    || vertex.pos.y == rect.bottom();
                assert_eq!(
                    vertex.color,
                    if outer { color } else { Color32::TRANSPARENT }
                );
            }
            for triangle in mesh.indices.as_chunks::<3>().0 {
                let points: Vec<_> = triangle
                    .iter()
                    .map(|index| mesh.vertices[*index as usize].pos)
                    .collect();
                assert!(
                    !Rect::from_points(&points).contains(rect.center()),
                    "vignette must leave the center clear"
                );
            }
        }
        let ctx = egui::Context::default();
        let output = crate::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    for fade in [0.0, -1.0, f32::NAN, f32::INFINITY] {
                        paint_canvas_edge_fade(ui.painter(), ui.max_rect(), Color32::BLACK, fade);
                    }
                    paint_canvas_edge_fade(ui.painter(), Rect::NOTHING, Color32::BLACK, 28.0);
                })
            });
        });
        assert!(
            !output
                .shapes
                .iter()
                .any(|shape| matches!(shape.shape, egui::Shape::Mesh(_)))
        );
    }

    #[test]
    fn clipboard_unicode_renders_without_missing_glyphs_or_latin_layout_changes() {
        for scale in [1.0, 1.5, 2.0] {
            let defaults = egui::Context::default();
            let configured = egui::Context::default();
            // Compare the chosen Latin face with and without the Unicode fallbacks.
            let mut latin_fonts = egui::FontDefinitions::default();
            latin_fonts.font_data.insert(
                "Fira Sans".to_owned(),
                egui::FontData::from_static(include_bytes!(
                    "../../little-clip-render/assets/fonts/FiraSans-Regular.ttf"
                ))
                .into(),
            );
            latin_fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "Fira Sans".to_owned());
            defaults.set_fonts(latin_fonts);
            configure_workbench_style(&configured);
            for ctx in [&defaults, &configured] {
                ctx.set_pixels_per_point(scale);
                let _ = crate::test_support::run_frame(ctx, egui::RawInput::default(), |_| {});
            }
            for font in [
                FontId::proportional(BODY_FONT_SIZE),
                FontId::monospace(MONO_FONT_SIZE),
            ] {
                let latin = "clipboard test ";
                let original = defaults.fonts_mut(|fonts| {
                    fonts.layout_no_wrap(latin.to_owned(), font.clone(), Color32::WHITE)
                });
                configured.fonts_mut(|fonts| {
                    let unchanged =
                        fonts.layout_no_wrap(latin.to_owned(), font.clone(), Color32::WHITE);
                    assert_eq!(unchanged.size(), original.size());
                    for (actual, expected) in unchanged.rows[0]
                        .glyphs
                        .iter()
                        .zip(&original.rows[0].glyphs)
                    {
                        assert_eq!(actual.pos, expected.pos);
                        assert_eq!(actual.size(), expected.size());
                    }

                    let text =
                        "clipboard test 日本語 简体中文 繁體中文 한국어 ✓ ☀ 🙂 🥹 🫠 🫶 🩷 🫨";
                    assert!(fonts.has_glyphs(&font, text));
                    assert!(fonts.has_glyphs(&font, "ひらがな カタカナ"));
                    assert!(fonts.has_glyphs(&font, "أهلا اردو বাংলা हिन्दी"));
                    let missing =
                        fonts.layout_no_wrap("\u{10ffff}".to_owned(), font.clone(), Color32::WHITE);
                    let missing_uv = missing.rows[0].glyphs[0].uv_rect;
                    let galley =
                        fonts.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE);
                    assert_eq!(galley.rows.len(), 1);
                    assert_eq!(galley.rows[0].text(), text);
                    for glyph in &galley.rows[0].glyphs {
                        if "日本語简体中文繁體한국어✓☀🙂🥹🫠🫶🩷🫨".contains(glyph.chr)
                        {
                            assert!(
                                !glyph.uv_rect.is_nothing(),
                                "{} has no rendered pixels",
                                glyph.chr
                            );
                            assert_ne!(glyph.uv_rect, missing_uv, "{} rendered as tofu", glyph.chr);
                        }
                    }
                });
            }
        }
    }

    fn rendered_text(output: &egui::FullOutput) -> Vec<String> {
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn enabled_help_and_disabled_reason_are_both_hoverable() {
        fn draw(
            ctx: &egui::Context,
            time: f64,
            pointer: Option<Pos2>,
            enabled: bool,
        ) -> (egui::FullOutput, Rect) {
            let mut button_rect = Rect::NOTHING;
            let output = crate::test_support::run_frame(
                ctx,
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
                    events: pointer
                        .map(|pos| vec![egui::Event::PointerMoved(pos)])
                        .unwrap_or_default(),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            let response = ui.add_enabled(enabled, egui::Button::new("Open"));
                            button_rect = response.rect;
                            on_hover_text_with_disabled_reason(
                                response,
                                "Open the viewer",
                                "Wait for loading to finish",
                            );
                        })
                    });
                },
            );
            (output, button_rect)
        }

        for (enabled, expected) in [
            (true, "Open the viewer"),
            (false, "Wait for loading to finish"),
        ] {
            let ctx = egui::Context::default();
            ctx.global_style_mut(|style| style.interaction.tooltip_delay = 0.0);
            let (_, button_rect) = draw(&ctx, 0.0, None, enabled);
            let _ = draw(&ctx, 1.0, Some(button_rect.center()), enabled);
            let (output, _) = draw(&ctx, 1.1, Some(button_rect.center()), enabled);
            let texts = rendered_text(&output);
            assert!(
                texts.iter().any(|text| text == expected),
                "expected hover text {expected:?}, got {texts:?}"
            );
        }
    }

    #[test]
    fn canvas_badges_fit_compact_views_without_expanding_on_wide_canvases() {
        for appearance in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = AppPalette::for_appearance(appearance);
            let ctx = egui::Context::default();
            let output = crate::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let bounds =
                            Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(320.0, 140.0));
                        let value = "WEBP · 554.4 KB";
                        let before = CanvasBadge {
                            heading: "BEFORE",
                            value: Some(value),
                            accent: None,
                        };
                        let after = CanvasBadge {
                            heading: "AFTER",
                            value: Some(value),
                            accent: Some(hex_to_c32(&palette.harmonies.base)),
                        };
                        let left = before.paint(
                            ui.painter(),
                            bounds.min + Vec2::splat(8.0),
                            egui::Align2::LEFT_TOP,
                            bounds,
                            148.0,
                            &palette,
                        );
                        let right = after.paint(
                            ui.painter(),
                            bounds.max - Vec2::new(8.0, bounds.height() - 8.0),
                            egui::Align2::RIGHT_TOP,
                            bounds,
                            148.0,
                            &palette,
                        );
                        assert!(bounds.contains_rect(left) && bounds.contains_rect(right));
                        assert!(left.right() < right.left());
                        let wide =
                            Rect::from_min_size(Pos2::new(20.0, 200.0), Vec2::new(1000.0, 200.0));
                        let badge = before.paint(
                            ui.painter(),
                            wide.min,
                            egui::Align2::LEFT_TOP,
                            wide,
                            480.0,
                            &palette,
                        );
                        assert!(
                            badge.width() < 200.0,
                            "a short badge must retain its natural width"
                        );
                    })
                });
            });
            let background = hex_to_c32(&palette.colors.surface_recessed);
            for shape in &output.shapes {
                if let egui::Shape::Text(text) = &shape.shape {
                    for section in &text.galley.job.sections {
                        assert!(
                            contrast_ratio(
                                (
                                    section.format.color.r(),
                                    section.format.color.g(),
                                    section.format.color.b()
                                ),
                                (background.r(), background.g(), background.b())
                            ) >= 4.5
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn split_handle_hit_radius_contains_the_readable_icon() {
        let ctx = egui::Context::default();
        crate::icons::install_image_loaders(&ctx);
        let mut radius = 0.0;
        let center = Pos2::new(100.0, 100.0);
        let output = crate::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    radius = paint_split_handle(ui.painter(), center, &AppPalette::default());
                })
            });
        });
        let icon = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                    Some(mesh)
                }
                _ => None,
            })
            .expect("SVG handle icon was painted");
        for vertex in &icon.vertices {
            assert!(vertex.pos.distance(center) <= radius);
        }
        assert!(radius >= CONTROL_HEIGHT * 0.5);
        let image = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::splat(160.0));
        assert!(split_handle_hit_test(
            Some(center + Vec2::new(radius * 0.95, 0.0)),
            image,
            center,
            radius,
            10.0
        ));
        assert!(!split_handle_hit_test(
            Some(center + Vec2::splat(radius)),
            image,
            center,
            radius,
            10.0
        ));
        assert!(split_handle_hit_test(
            Some(Pos2::new(center.x, image.top())),
            image,
            center,
            radius,
            10.0
        ));
        assert!(!split_handle_hit_test(None, image, center, radius, 10.0));
    }

    #[test]
    fn shared_control_gallery_keeps_readable_type_and_equal_hit_heights() {
        for appearance in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = AppPalette::for_appearance(appearance);
            let colors = WorkbenchColors::from_palette(&palette);
            let ctx = egui::Context::default();
            configure_workbench_style(&ctx);
            crate::ui_appearance::apply_visuals(&ctx, &palette);
            let style = ctx.global_style();
            assert_eq!(TextStyle::Small.resolve(&style).size, SMALL_FONT_SIZE);
            assert!(TextStyle::Small.resolve(&style).size >= 12.0);
            assert!(TextStyle::Small.resolve(&style).size < TextStyle::Body.resolve(&style).size);
            assert!(TextStyle::Body.resolve(&style).size < TextStyle::Heading.resolve(&style).size);
            assert!(TextStyle::Button.resolve(&style).size >= BODY_FONT_SIZE);
            drop(style);

            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(900.0, 300.0),
                )),
                ..Default::default()
            };
            let mut heights = Vec::new();
            let mut input_text = String::new();
            let _ = crate::test_support::run_frame(&ctx, input, |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            heights.push(
                                ui.add(mode_tab_button("Inspect", true, &palette))
                                    .rect
                                    .height(),
                            );
                            heights.push(
                                ui.add(action_button("Copy", colors.success, &palette))
                                    .rect
                                    .height(),
                            );
                            heights.push(
                                ui.add(secondary_button("Reset", colors.recessed, &palette))
                                    .rect
                                    .height(),
                            );
                            heights.push(
                                ui.add(danger_button("Delete", colors.danger, &palette))
                                    .rect
                                    .height(),
                            );
                            heights.push(
                                ui.add(icon_button(
                                    Icon::Close,
                                    CONTROL_ICON_SIZE,
                                    colors.panel,
                                    None,
                                    &palette,
                                ))
                                .rect
                                .height(),
                            );
                            heights.push(
                                ui.add_sized(
                                    [150.0, CONTROL_HEIGHT],
                                    egui::TextEdit::singleline(&mut input_text),
                                )
                                .rect
                                .height(),
                            );
                        });
                    })
                });
            });
            assert_eq!(heights.len(), 6);
            assert!(
                heights.iter().all(|&height| height >= CONTROL_HEIGHT),
                "{appearance:?} control gallery has a short hit target: {heights:?}"
            );
        }
    }

    #[test]
    fn translucent_fill_is_composited_in_linear_light() {
        let red = Color32::from_rgba_unmultiplied(255, 0, 0, 128);
        let over_white = composited_rgb(red, Color32::WHITE);
        let over_black = composited_rgb(red, Color32::BLACK);
        assert_eq!(over_white.0, 255);
        assert!((186..=189).contains(&over_white.1));
        assert_eq!(over_white.1, over_white.2);
        assert!((186..=189).contains(&over_black.0));
        assert_eq!((over_black.1, over_black.2), (0, 0));
    }

    #[test]
    fn pastel_traces_are_readable_on_light_and_dark_plots() {
        for surface in [Color32::from_gray(245), Color32::from_gray(20)] {
            for preferred in [
                Color32::from_rgb(247, 150, 203),
                Color32::from_rgb(80, 190, 248),
                Color32::from_rgb(105, 53, 140),
            ] {
                let ink = trace_ink(surface, preferred);
                assert!(
                    contrast_ratio(
                        (surface.r(), surface.g(), surface.b()),
                        (ink.r(), ink.g(), ink.b())
                    ) >= 4.5
                );
            }
        }
    }

    #[test]
    fn test_contrast_text_guarantee() {
        for appearance in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = AppPalette::for_appearance(appearance);
            for surface in [&palette.harmonies.base, &palette.diff_add] {
                let bg = hex_to_c32(surface);
                let fg =
                    contrast_text_c32(bg, Some(hex_to_c32(&palette.colors.text_primary)), &palette);
                let ratio = contrast_ratio((bg.r(), bg.g(), bg.b()), (fg.r(), fg.g(), fg.b()));
                assert!(
                    ratio >= 4.5,
                    "{appearance:?}: contrast ratio {ratio} must be >= 4.5:1"
                );
            }
        }
    }

    #[test]
    fn test_mode_tab_contrast() {
        for appearance in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = AppPalette::for_appearance(appearance);
            let active_btn = mode_tab_button("View", true, &palette);
            let inactive_btn = mode_tab_button("Crop", false, &palette);
            drop(active_btn);
            drop(inactive_btn);
        }
    }

    #[test]
    fn fixed_appearance_button_surfaces_meet_wcag_contrast() {
        for appearance in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = AppPalette::for_appearance(appearance);
            let test_cases = [
                (
                    "active tab",
                    hex_to_c32(&palette.harmonies.base),
                    Some(hex_to_c32(&palette.colors.text_primary)),
                ),
                (
                    "inactive tab",
                    hex_to_c32(&palette.colors.surface_panel),
                    Some(hex_to_c32(&palette.colors.text_secondary)),
                ),
                (
                    "add",
                    hex_to_c32(&palette.diff_add),
                    Some(hex_to_c32(&palette.colors.text_primary)),
                ),
                (
                    "secondary",
                    hex_to_c32(&palette.colors.surface_recessed),
                    Some(hex_to_c32(&palette.colors.text_secondary)),
                ),
                (
                    "delete",
                    hex_to_c32(&palette.diff_del),
                    Some(hex_to_c32(&palette.colors.text_primary)),
                ),
                (
                    "translucent accent",
                    crate::hex_to_c32_alpha(&palette.harmonies.base, 40),
                    Some(hex_to_c32(&palette.harmonies.base)),
                ),
            ];

            for (name, bg, preferred) in test_cases {
                let fg = contrast_text_c32(bg, preferred, &palette);
                let button = themed_button(name, bg, preferred, &palette);
                for surface in [button.fill, button.shade] {
                    let effective_bg =
                        composited_rgb(surface, hex_to_c32(&palette.colors.surface_recessed));
                    let ratio = contrast_ratio(effective_bg, (fg.r(), fg.g(), fg.b()));
                    assert!(
                        ratio >= 4.5,
                        "{appearance:?} failed WCAG AA on {name} gradient: {ratio:.2} < 4.5"
                    );
                }
            }
        }
    }

    #[test]
    fn test_status_toast() {
        let mut toast = StatusToast::new();
        assert!(!toast.is_active(10.0));
        assert_eq!(toast.message(10.0), None);

        toast.set(StatusMessage::new(Icon::Copy, "Copied item!"), 10.0);
        assert!(toast.is_active(12.0));
        assert_eq!(toast.message(12.0), Some("Copied item!"));
        assert_eq!(toast.active(12.0).unwrap().0.icon, Icon::Copy);

        // After 4s duration, it expires
        assert!(!toast.is_active(14.5));
        assert_eq!(toast.message(14.5), None);
        assert!(toast.active(14.5).is_none());

        // Manual clear
        toast.set("New toast", 20.0);
        assert!(toast.is_active(20.5));
        toast.clear();
        assert!(!toast.is_active(20.5));
    }

    #[test]
    fn explicit_failure_feedback_survives_expiry_until_replaced_or_cleared() {
        let mut toast = StatusToast::with_duration(1.0);
        toast.set(StatusMessage::error("controlled failure"), 10.0);
        assert_eq!(toast.message(1_000_000.0), Some("controlled failure"));
        assert_eq!(toast.active(1_000_000.0).unwrap().0.icon, Icon::Alert);
        toast.set("retrying", 20.0);
        assert_eq!(toast.message(20.5), Some("retrying"));
        assert_eq!(toast.message(21.0), None);
        toast.set(StatusMessage::error("another failure"), 30.0);
        toast.clear();
        assert!(!toast.is_active(30.0));
    }

    #[test]
    fn feedback_renderers_schedule_idle_expiry_without_polling_persistent_failures() {
        for style in 0..2 {
            for failure in [false, true] {
                let ctx = egui::Context::default();
                let palette = AppPalette::default();
                let mut toast = StatusToast::new();
                toast.set(
                    if failure {
                        StatusMessage::error("controlled failure")
                    } else {
                        StatusMessage::from("temporary feedback")
                    },
                    10.0,
                );
                let mut delay = std::time::Duration::ZERO;
                // Let font/icon upload and first-frame layout settle, then inspect
                // an otherwise idle frame. An initial zero delay cannot prove expiry.
                for frame in 0..8 {
                    let output = crate::test_support::run_frame(
                        &ctx,
                        egui::RawInput {
                            time: Some(frame as f64 * 0.016),
                            ..Default::default()
                        },
                        |ctx| {
                            ctx.root_ui(|ui| {
                                egui::CentralPanel::default().show(ui, |ui| match style {
                                    0 => toast.render(ui, 10.25, &palette),
                                    _ => StatusToast::render_opt(
                                        &toast.toast,
                                        4.0,
                                        ui,
                                        &palette,
                                        10.25,
                                    ),
                                })
                            });
                        },
                    );
                    delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
                }
                if failure {
                    assert_eq!(delay, std::time::Duration::MAX, "style {style}");
                } else {
                    assert!(
                        delay.as_secs_f64() > 3.6 && delay.as_secs_f64() <= 3.75,
                        "style {style}: {delay:?}"
                    );
                }
            }
        }
        let mut toast = StatusToast::with_duration(f64::MAX);
        toast.set("unrepresentably distant expiry", 0.0);
        let ctx = egui::Context::default();
        let _ = crate::test_support::run_frame(&ctx, Default::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default()
                    .show(ui, |ui| toast.render(ui, 0.0, &AppPalette::default()))
            });
        });
    }

    #[test]
    fn test_zoom_action_equality() {
        assert_eq!(ZoomAction::ZoomIn, ZoomAction::ZoomIn);
        assert_ne!(ZoomAction::ZoomIn, ZoomAction::ZoomOut);
        assert_ne!(ZoomAction::ZoomOut, ZoomAction::Fit);
    }

    #[test]
    fn floating_overlay_origin_stays_inside_canvas_even_when_badge_is_wide() {
        let bounds = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(100.0, 80.0));
        let fitted = clamp_overlay_rect(Pos2::new(100.0, 90.0), Vec2::new(30.0, 20.0), bounds);
        assert_eq!(fitted.max, bounds.max);

        let oversized = clamp_overlay_rect(Pos2::new(100.0, 90.0), Vec2::new(140.0, 20.0), bounds);
        assert_eq!(oversized.min.x, bounds.min.x);
        assert_eq!(oversized.max.y, bounds.max.y);
    }

    #[test]
    fn long_modal_title_stays_in_one_row_with_room_for_close() {
        let ctx = egui::Context::default();
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Light);
        let title = "Long modal title ".repeat(20);
        let output = crate::test_support::run_frame(&ctx, Default::default(), |ctx| {
            ctx.root_ui(|ui| {
                ui.set_width(180.0);
                modal_header(ui, Some(Icon::Info), &title, &palette);
                assert!(ui.min_rect().width() <= 181.0);
            });
        });
        let title_shape = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == title => Some(text),
                _ => None,
            })
            .expect("modal title");
        assert!(title_shape.galley.elided);
        assert!(title_shape.galley.size().x < 180.0 - 18.0 - CONTROL_ICON_SIZE);
    }

    #[test]
    fn modal_frame_and_header_render_in_both_appearances() {
        for appearance in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
            let palette = crate::ui_appearance::palette(appearance);
            let ctx = egui::Context::default();
            configure_workbench_style(&ctx);
            let mut output = None;
            for _ in 0..2 {
                output = Some(crate::test_support::run_frame(
                    &ctx,
                    Default::default(),
                    |ctx| {
                        egui::Window::new("Modal check")
                            .title_bar(false)
                            .frame(modal_window_frame(ctx, &palette))
                            .show(ctx, |ui| {
                                let closed =
                                    modal_header(ui, Some(Icon::Info), "Modal check", &palette);
                                assert!(!closed);
                                ui.label("Modal body");
                            });
                    },
                ));
            }
            let mut texts = Vec::new();
            fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                    _ => {}
                }
            }
            for clipped in &output.unwrap().shapes {
                collect(&clipped.shape, &mut texts);
            }
            assert!(texts.iter().any(|t| t == "Modal check"), "{texts:?}");
            assert!(texts.iter().any(|t| t == "Modal body"), "{texts:?}");
        }
    }

    #[test]
    fn debounced_busy_waits_for_delay_and_resets_when_cleared() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("debounce_test");

        let frame = |time: f64, active: bool| -> bool {
            let mut visible = false;
            let _ = crate::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    visible = super::debounced_busy(ctx, id, active, 0.2);
                },
            );
            visible
        };

        assert!(!frame(1.0, false));
        assert!(!frame(1.1, true));
        assert!(!frame(1.25, true));
        assert!(frame(1.31, true));
        // Clearing resets the timer so a subsequent brief burst must wait the full delay again.
        assert!(!frame(1.4, false));
        assert!(!frame(1.45, true));
        assert!(!frame(1.6, true));
        assert!(frame(1.66, true));
    }

    #[test]
    fn loading_slot_keeps_constant_footprint_across_idle_delayed_and_visible_states() {
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        let ctx = egui::Context::default();
        super::configure_workbench_style(&ctx);
        let id = egui::Id::unique("slot_stability");

        let render_slot = |time: f64, active: bool| -> (egui::Rect, bool, Vec<String>) {
            let mut trailing_rect = Rect::NOTHING;
            let mut shown = false;
            let output = crate::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 120.0))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                shown = super::loading_slot(
                                    ui,
                                    id,
                                    active,
                                    Some("Working…"),
                                    110.0,
                                    &palette,
                                );
                                trailing_rect = ui.label("Anchor").rect;
                            });
                        });
                    });
                },
            );
            let mut texts = Vec::new();
            for clipped in &output.shapes {
                if let egui::Shape::Text(t) = &clipped.shape {
                    texts.push(t.galley.text().to_owned());
                }
            }
            (trailing_rect, shown, texts)
        };

        let (idle_rect, idle_shown, idle_texts) = render_slot(10.0, false);
        assert!(!idle_shown);
        assert!(!idle_texts.iter().any(|t| t == "Working…"));

        let (early_rect, early_shown, early_texts) = render_slot(10.05, true);
        assert!(!early_shown);
        assert!(!early_texts.iter().any(|t| t == "Working…"));
        assert_eq!(early_rect, idle_rect);

        let (late_rect, late_shown, late_texts) = render_slot(10.30, true);
        assert!(late_shown);
        assert!(late_texts.iter().any(|t| t == "Working…"));
        assert_eq!(late_rect, idle_rect);
    }

    #[test]
    fn status_toast_overlay_renders_without_shifting_host_layout() {
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        let ctx = egui::Context::default();
        super::configure_workbench_style(&ctx);
        let mut toast = super::StatusToast::new();

        let render = |toast: &mut super::StatusToast, now: f64| -> (egui::Rect, Vec<String>) {
            let mut btn_rect = Rect::NOTHING;
            let output = crate::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    time: Some(now),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 240.0))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            btn_rect = ui.label("Primary Content").rect;
                        });
                    });
                    toast.render_overlay(
                        ctx,
                        egui::Id::unique("overlay_toast_test"),
                        egui::Align2::RIGHT_BOTTOM,
                        Vec2::new(-12.0, -12.0),
                        now,
                        &palette,
                    );
                },
            );
            let mut texts = Vec::new();
            fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                    _ => {}
                }
            }
            for clipped in &output.shapes {
                collect(&clipped.shape, &mut texts);
            }
            (btn_rect, texts)
        };

        let (idle_rect, idle_texts) = render(&mut toast, 1.0);
        assert!(!idle_texts.iter().any(|t| t == "Saved"));

        toast.set("Saved", 1.5);
        let (first_rect, _) = render(&mut toast, 1.55);
        assert_eq!(first_rect, idle_rect);
        let (toast_rect, toast_texts) = render(&mut toast, 1.6);
        assert_eq!(toast_rect, idle_rect);
        assert!(toast_texts.iter().any(|t| t == "Saved"), "{toast_texts:?}");
    }

    #[test]
    fn zoom_control_bar_keeps_constant_width_across_digit_counts() {
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        let ctx = egui::Context::default();
        super::configure_workbench_style(&ctx);

        let trailing_pos = |zoom_pct: u32| -> Pos2 {
            let mut marker_pos = Pos2::ZERO;
            let _ = crate::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 120.0))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let _ = super::zoom_control_bar(ui, zoom_pct, &palette);
                                marker_pos = ui.label("After").rect.min;
                            });
                        });
                    });
                },
            );
            marker_pos
        };

        let pos_2 = trailing_pos(50);
        let pos_3 = trailing_pos(100);
        let pos_4 = trailing_pos(1200);
        assert_eq!(pos_2, pos_3);
        assert_eq!(pos_3, pos_4);
    }
}
