//! Shared editors, clipboard actions and result surfaces used by the workbench tools.
use egui::{
    Align, Button, Color32, Frame, Label, Layout, RichText, ScrollArea, Sense, TextEdit, Ui, vec2,
};

/// Reserve room for the widest formatted value, including its sign and units.
/// Use the current theme's numeric font and padding in both drag and edit mode.
pub(super) fn number_size(ui: &Ui, widest: &str) -> egui::Vec2 {
    let font = ui.style().drag_value_text_style.resolve(ui.style());
    let width = ui
        .painter()
        .layout_no_wrap(widest.into(), font, Color32::WHITE)
        .size()
        .x;
    ui.spacing().interact_size.max(vec2(
        width.ceil() + 2. * ui.spacing().button_padding.x + 3.,
        0.,
    ))
}

/// egui slider tracks sense drags, so a double click does not always reach Response.
pub(crate) fn slider_double_clicked(ui: &Ui, r: &egui::Response) -> bool {
    r.enabled()
        && (r.double_clicked()
            || r.middle_clicked()
            || (r.contains_pointer()
                && ui.input(|i| {
                    i.pointer
                        .button_double_clicked(egui::PointerButton::Primary)
                        || i.pointer.button_clicked(egui::PointerButton::Middle)
                })))
}

/// A slider's built-in number editor takes its minimum width from the UI.
pub(super) fn value_slider<T: Copy + PartialEq + std::fmt::Display>(
    ui: &mut Ui,
    widest: &str,
    value: &mut T,
    default: T,
    slider: impl FnOnce(&mut T) -> egui::Slider<'_>,
) -> egui::Response {
    let size = if widest.is_empty() {
        ui.spacing().interact_size
    } else {
        number_size(ui, widest)
    };
    let mut response = ui
        .scope(|ui| {
            ui.spacing_mut().interact_size = size;
            ui.add(slider(value))
        })
        .inner;
    if slider_double_clicked(ui, &response) && *value != default {
        *value = default;
        response.mark_changed();
    }
    response.on_hover_text(format!("Double-click or middle-click to reset ({default})"))
}

pub(super) fn hand_text(slots: Option<&crate::SlotManager>) -> Option<&str> {
    slots?.left_hand().and_then(|item| match &item.payload {
        crate::ClipPayload::Text(s) | crate::ClipPayload::Markdown(s) => Some(s.as_str()),
        _ => None,
    })
}
/// Taking text from the left hand is explicit. Never truncate an
/// oversized clip or pass image/file representations into a language worker.
pub(super) fn left_hand(ui: &mut Ui, hand: Option<&str>, text: &mut String, limit: usize) -> bool {
    let allowed =
        hand.filter(|s| !s.is_empty() && (s.len() <= limit || s.chars().nth(limit).is_none()));
    let reason = if hand.is_some_and(|s| !s.is_empty()) {
        format!("Left hand exceeds {limit} characters")
    } else {
        "No text in the left hand".into()
    };
    if ui
        .add_enabled(allowed.is_some(), egui::Button::new("Left hand"))
        .on_hover_text("Use text from the left hand")
        .on_disabled_hover_text(reason)
        .clicked()
        && let Some(source) = allowed
    {
        *text = source.into();
        return true;
    }
    false
}

pub(super) fn clear_text(ui: &mut Ui, text: &mut String) -> bool {
    let clear = ui
        .add_enabled(!text.is_empty(), egui::Button::new("Clear"))
        .clicked();
    if clear {
        text.clear();
    }
    clear
}

pub(crate) fn primary(ui: &mut Ui, title: &str, enabled: bool) -> bool {
    let selection = ui.visuals().selection;
    ui.add_enabled(
        enabled,
        Button::new(RichText::new(title).color(selection.stroke.color)).fill(selection.bg_fill),
    )
    .clicked()
}

pub(crate) fn copy(ui: &mut Ui, title: &str, text: &str) {
    copy_action(ui, title, !text.is_empty(), || text.into());
}
pub(crate) fn copy_action(ui: &mut Ui, title: &str, enabled: bool, get: impl FnOnce() -> String) {
    let id = ui.next_auto_id().with(("copied", title));
    let now = ui.input(|i| i.time);
    let copied = ui
        .data(|d| d.get_temp::<f64>(id))
        .is_some_and(|until| until > now);
    let width = ui
        .painter()
        .layout_no_wrap(
            title.to_owned(),
            egui::TextStyle::Button.resolve(ui.style()),
            Color32::WHITE,
        )
        .size()
        .x
        + 2. * ui.spacing().button_padding.x;
    let button = Button::new(if copied { "Copied" } else { title })
        .min_size(vec2(width.max(79.), ui.spacing().interact_size.y));
    if ui.add_enabled(enabled, button).clicked() {
        ui.ctx().copy_text(get());
        ui.data_mut(|d| d.insert_temp(id, now + 1.2));
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(1250));
    }
}
pub(crate) fn panel(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(7)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}
pub(crate) fn heading(ui: &mut Ui, title: &str, actions: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.strong(title);
        ui.with_layout(Layout::right_to_left(Align::Center), actions);
    });
}

/// Reveal a result in its source editor. egui uses character offsets, even for
/// a code editor that displays UTF-8 byte ranges in a result list.
pub(super) fn select_text(
    ui: &mut Ui,
    mut out: egui::text_edit::TextEditOutput,
    chars: std::ops::Range<usize>,
) {
    use egui::text::{CCursor, CCursorRange};
    let a = CCursor::new(chars.start);
    let b = CCursor::new(chars.end);
    out.state
        .cursor
        .set_char_range(Some(CCursorRange::two(a, b)));
    out.state.store(ui.ctx(), out.response.id);
    out.response.request_focus();
    ui.scroll_to_rect(
        out.galley
            .pos_from_cursor(a)
            .translate(out.galley_pos.to_vec2()),
        Some(Align::Center),
    );
}

pub(crate) fn editor(ui: &mut Ui, text: &mut String, h: f32, hint: &str) -> bool {
    let mut changed = false;
    let h = h.max(62.);
    ScrollArea::vertical()
        .id_salt(("editor", hint))
        .max_height(h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            changed = ui
                .add_sized(
                    [ui.available_width(), h],
                    TextEdit::multiline(text)
                        .code_editor()
                        .hint_text(hint)
                        .char_limit(1_000_000)
                        .margin(9),
                )
                .changed();
        });
    changed
}
pub(crate) fn code(ui: &mut Ui, text: &str, height: f32) {
    let h = height.max(55.);
    Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .corner_radius(5)
        .inner_margin(9)
        .show(ui, |ui| {
            let h = (h - 18.).max(36.);
            ui.set_width(ui.available_width());
            ui.set_min_height(h);
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .max_height(h)
                .show(ui, |ui| {
                    if text.len() > 120_000 {
                        ui.weak("Showing the first 120 KB · Copy includes the complete output");
                    }
                    let shown = &text[..text.floor_char_boundary(120_000.min(text.len()))];
                    ui.add(
                        Label::new(RichText::new(shown).monospace())
                            .wrap()
                            .selectable(true),
                    );
                });
        });
}
pub(crate) fn aligned(ui: &mut Ui, w: f32, h: f32, label: Label) -> egui::Response {
    ui.allocate_ui_with_layout(vec2(w, h), Layout::left_to_right(Align::Center), |ui| {
        ui.set_width(w);
        ui.add(label)
    })
    .inner
}
pub(crate) fn field(ui: &mut Ui, label: &str, value: impl ToString) {
    let value = value.to_string();
    ui.horizontal(|ui| {
        aligned(ui, 105., 29., Label::new(RichText::new(label).weak()));
        let available = (ui.available_width() - 90.).max(60.);
        aligned(
            ui,
            available,
            29.,
            Label::new(RichText::new(&value).monospace())
                .wrap()
                .selectable(true),
        );
        copy(ui, "Copy", &value);
    });
}

// Give identifiers and other short fields less space than longer text. Only
// sample a few rows so measuring a wide table stays independent of its length.
fn column_widths(ui: &Ui, names: &[String], rows: &[&csv::StringRecord]) -> Vec<f32> {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let digit = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
    let mut widths = names
        .iter()
        .map(|label| (label.chars().take(42).count() as f32 * digit + 10.).max(46.))
        .collect::<Vec<_>>();
    for row in rows.iter().take(32) {
        for (w, cell) in widths.iter_mut().zip(row.iter()) {
            *w = w.max(cell.chars().take(42).count() as f32 * digit + 9.);
        }
    }
    let available = ui.available_width() - 60. - ui.spacing().item_spacing.x * names.len() as f32;
    let spare = (available - widths.iter().sum::<f32>()).max(0.) / names.len().max(1) as f32;
    for w in &mut widths {
        *w = (*w + spare).min(500.);
    }
    widths
}

pub(crate) fn grid(
    ui: &mut Ui,
    names: &[String],
    rows: &[&csv::StringRecord],
    reveal: Option<usize>,
) {
    let gap = ui.spacing().item_spacing.x;
    let widths = column_widths(ui, names, rows);
    let h = ui.available_height().max(90.);
    let row_height = 24.;
    let width = 42. + widths.iter().sum::<f32>() + gap * names.len() as f32;
    let (header, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), row_height), Sense::hover());
    ui.separator();
    let mut area = ScrollArea::both().id_salt("records").max_height(h - 52.);
    if let Some(col) = reveal.filter(|&col| col < widths.len()) {
        let left = 42. + gap + widths[..col].iter().sum::<f32>() + gap * col as f32;
        area = area.horizontal_scroll_offset(
            (left - (header.width() - widths[col]) * 0.5)
                .clamp(0., (width - header.width()).max(0.)),
        );
    }
    let body = area.show_rows(ui, row_height, rows.len(), |ui, range| {
        ui.spacing_mut().interact_size.y = row_height;
        ui.set_width(width);
        let left = ui.cursor().left();
        for i in range {
            ui.horizontal(|ui| {
                if i.is_multiple_of(2) {
                    let rect = egui::Rect::from_min_size(
                        ui.cursor().min,
                        vec2(ui.available_width(), row_height),
                    );
                    ui.painter()
                        .rect_filled(rect, 3., ui.visuals().faint_bg_color);
                }
                cell(ui, &(i + 1).to_string(), 42., true);
                for (col, &width) in widths.iter().enumerate() {
                    cell(ui, rows[i].get(col).unwrap_or_default(), width, false);
                }
            });
        }
        left
    });
    // Follow the body's painted origin, including kinetic scrolling.
    let rect = egui::Rect::from_min_size(
        egui::pos2(body.inner, header.top()),
        vec2(width, row_height),
    );
    let mut labels = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    labels.shrink_clip_rect(header);
    cell(&mut labels, "#", 42., true);
    for (name, &width) in names.iter().zip(&widths) {
        cell(&mut labels, name, width, true);
    }
}
fn cell(ui: &mut Ui, value: &str, width: f32, header: bool) {
    let display =
        value[..value.floor_char_boundary(350.min(value.len()))].replace(['\n', '\r'], " ");
    let text = if header {
        RichText::new(display).strong()
    } else {
        RichText::new(display).monospace()
    };
    let r = aligned(
        ui,
        width,
        24.,
        Label::new(text).truncate().sense(Sense::click()),
    )
    .on_hover_cursor(egui::CursorIcon::Copy);
    if r.clicked() {
        ui.ctx().copy_text(value.to_owned());
    }
    if !value.is_empty() {
        let now = ui.input(|i| i.time);
        if r.clicked() {
            ui.data_mut(|d| d.insert_temp(r.id, now));
        }
        let recent = ui
            .data(|d| d.get_temp::<f64>(r.id))
            .is_some_and(|time| now - time < 1.);
        r.on_hover_text(if recent {
            "Copied"
        } else {
            "Click to copy cell"
        });
    }
}
pub(super) struct Table {
    names: Vec<String>,
    pub(super) rows: Vec<csv::StringRecord>,
}
impl Table {
    pub(super) fn read(text: &str, delimiter: u8) -> Result<Self, String> {
        let mut source = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .from_reader(text.as_bytes());
        let names = source
            .headers()
            .map_err(|e| e.to_string())?
            .iter()
            .map(str::to_owned)
            .collect();
        let rows = source
            .records()
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(Self { names, rows })
    }
    pub(super) fn show(&self, ui: &mut Ui) {
        grid(ui, &self.names, &self.rows.iter().collect::<Vec<_>>(), None);
    }
}

/// Keep a short empty-state hint close to the center of the work surface.
/// Page-specific actions and inputs stay in place above it when data arrives.
pub(super) fn notice(ui: &mut Ui, icon: crate::Icon, title: &str, hint: &str) {
    let space = (ui.clip_rect().bottom() - ui.cursor().top() - 118.).max(0.);
    ui.add_space((0.38 * space).min(260.));
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(40., 40.), Sense::hover());
        icon.paint(ui.painter(), r, ui.visuals().hyperlink_color);
        ui.add_space(10.);
        ui.heading(title);
        ui.add_space(2.);
        ui.weak(hint);
    });
}

/// Keep plots on the workbench's neutral recessed surface in both appearances.
pub(super) fn plot_bg(ui: &Ui) -> Color32 {
    ui.visuals().extreme_bg_color
}

/// A quiet, opaque divider for both tiny meters and full-size charts.
pub(super) fn plot_grid(ui: &Ui) -> Color32 {
    plot_bg(ui).lerp_to_gamma(ui.visuals().text_color(), 0.16)
}

/// Keep a series and its legend the same hue on theme-dependent panels.
pub(super) fn trace_color(ui: &Ui, ink: Color32) -> Color32 {
    let surface = ui.visuals().panel_fill.blend(ui.visuals().faint_bg_color);
    let end = if ui.visuals().dark_mode {
        Color32::WHITE
    } else {
        Color32::BLACK
    };
    let rgb = |c: Color32| (c.r(), c.g(), c.b());
    for step in 0..16 {
        let c = ink.lerp_to_gamma(end, step as f32 / 16.);
        if [surface, plot_bg(ui), ui.visuals().panel_fill]
            .into_iter()
            .all(|bg| little_clip_core::palette::contrast_ratio(rgb(bg), rgb(c)) >= 4.5)
        {
            return c;
        }
    }
    end
}

#[test]
fn trace_colors_keep_the_series_distinct_and_readable_in_each_theme() {
    use little_clip_core::{
        config::WorkbenchAppearance,
        palette::{AppPalette, contrast_ratio},
    };
    let rgb = |c: Color32| (c.r(), c.g(), c.b());
    let ctx = egui::Context::default();
    for mode in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
        let palette = AppPalette::for_appearance(mode);
        crate::ui_appearance::apply_visuals(&ctx, &palette);
        clip_ui::test_support::run_ui(&ctx, egui::RawInput::default(), |ui| {
            for shade in [plot_bg(ui), plot_grid(ui)] {
                assert_eq!(shade.r(), shade.g());
                assert_eq!(shade.r(), shade.b());
            }
            let grid_ratio = contrast_ratio(rgb(plot_bg(ui)), rgb(plot_grid(ui)));
            assert!((1.2..2.2).contains(&grid_ratio));
            let blue = trace_color(ui, Color32::from_rgb(64, 164, 241));
            let green = trace_color(ui, Color32::from_rgb(35, 187, 135));
            let sun = trace_color(ui, Color32::from_rgb(247, 169, 46));
            assert!(blue.b() > blue.g() && green.g() > green.b() && sun.r() > sun.b());
            for ink in [blue, green, sun] {
                for panel in [
                    ui.visuals().faint_bg_color,
                    ui.visuals().extreme_bg_color,
                    ui.visuals().panel_fill,
                ] {
                    assert!(
                        contrast_ratio(rgb(panel), rgb(ink)) >= 4.5,
                        "{panel:?} vs {ink:?}"
                    );
                }
            }
        });
    }
}

#[test]
fn translucent_fill_in_light_mode_needs_dark_lines() {
    let ctx = egui::Context::default();
    ctx.set_visuals(egui::Visuals::light());
    clip_ui::test_support::run_ui(&ctx, egui::RawInput::default(), |ui| {
        let pastel = Color32::from_rgb(125, 228, 221);
        assert!(trace_color(ui, pastel).g() < 145);
    });
}

/// Selectable reference text never overwrites a draft or runs a command.
pub(super) fn syntax_guide(ui: &mut Ui, title: &str, rows: &[(&str, &str)]) {
    ui.add_space(6.);
    ui.strong(title);
    ui.add_space(4.);
    let width = ui.available_width();
    let ink = ui.visuals().hyperlink_color;
    egui::Grid::new(("guide", title))
        .spacing(vec2(14., 6.))
        .max_col_width((width * 0.54).max(120.))
        .show(ui, |ui| {
            for &(sample, description) in rows {
                ui.add(
                    Label::new(RichText::new(sample).color(ink).monospace())
                        .selectable(true)
                        .wrap(),
                );
                ui.add_sized(
                    vec2((width * 0.46 - 14.).max(96.), 0.),
                    Label::new(description).wrap().halign(Align::Min),
                );
                ui.end_row();
            }
        });
}
