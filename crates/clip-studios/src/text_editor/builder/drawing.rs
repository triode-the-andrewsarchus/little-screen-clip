//! Coordinated work area and inspector for the source-backed drawing tools.
//! Selection and drags belong to a single immutable revision. Only the camera
//! and a requested focus survive successful validation of an edit.
use super::*;
use canvas::{Pick, View};
pub(super) use clip_ui::ui_ext::drag_position;
pub(super) mod measure;
pub(super) mod plane;
mod title;
pub(super) use title::Title;

/// Shared labeled glyph button for diagram shape and route pickers.
pub(super) fn tile(
    ui: &mut Ui,
    p: &AppPalette,
    name: &str,
    active: bool,
    draw: impl FnOnce(&egui::Painter, Rect, egui::Color32),
) -> egui::Response {
    let response = ui.add_sized(
        [80., 65.],
        clip_ui::buttons::selection_button(None, "", active, p),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, name)
    });
    let r = response.rect;
    let ink = ui
        .style()
        .interact_selectable(&response, active)
        .fg_stroke
        .color;
    let glyph = Rect::from_center_size(r.center() - vec2(0., 9.), vec2(36., 24.));
    draw(ui.painter(), glyph, ink);
    ui.painter().text(
        r.center_bottom() - vec2(0., 7.),
        Align2::CENTER_BOTTOM,
        name,
        FontId::proportional(13.),
        ink,
    );
    response
}

/// egui sizes arrowheads relative to the line. Keep the drag destination
/// readable even if a connection spans the full width of the sheet.
pub(in crate::text_editor) fn drag_arrow(
    paint: &egui::Painter,
    from: egui::Pos2,
    to: egui::Pos2,
    stroke: Stroke,
) {
    let delta = to - from;
    let head = to - delta.normalized() * delta.length().min(42.);
    if from.distance(head) > 0.5 {
        paint.line_segment([from, head], stroke);
    }
    paint.arrow(head, to - head, stroke);
}

pub(super) trait Surface: Send {
    /// Called on a checked proposal and when displaying a fresh native
    /// frame. Cache any diagnostics with this revision's parsed surface.
    fn rendered(&mut self, _geometry: Option<&clip_ui::vectors::svg::Geometry>) {}
    /// A modal edit, armed connection or similar unfinished action can take
    /// Escape before the host closes the document. Held drags are automatic.
    fn owns_escape(&self) -> bool {
        false
    }
    fn cancel(&mut self);
    fn selected(&self) -> Option<Pick>;
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String>;
    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String>;
}

type Parser = fn(Format, &str) -> Result<Box<dyn Surface>, String>;

pub(super) struct Kind {
    pub title: &'static str,
    pub parse: Parser,
}

pub(super) fn kind(f: Format, s: &str) -> Option<Kind> {
    let states = Kind {
        title: "State diagram",
        parse: machine::parse,
    };
    match f {
        Format::Mermaid => match mermaid_family(s) {
            "architecture-beta" => Some(Kind {
                title: "Service topology",
                parse: topology::parse,
            }),
            "block-beta" | "block" => Some(Kind {
                title: "Block diagram",
                parse: block_grid::parse,
            }),
            "sankey" | "sankey-beta" => Some(Kind {
                title: "Sankey flows",
                parse: sankey::parse,
            }),
            "radar-beta" | "radar-beta:" => Some(Kind {
                title: "Radar chart",
                parse: radar::parse,
            }),
            header if header.eq_ignore_ascii_case("requirementDiagram") => Some(Kind {
                title: "Requirements",
                parse: requirements::parse,
            }),
            "treemap" | "treemap-beta" => Some(Kind {
                title: "Treemap",
                parse: treemap::parse,
            }),
            "packet" | "packet-beta" => Some(Kind {
                title: "Packet",
                parse: packet::parse,
            }),
            "gitGraph" | "gitGraph:" => Some(Kind {
                title: "Git history",
                parse: history::parse,
            }),
            "kanban" | "timeline" | "journey" => Some(Kind {
                title: storyboard::title(s),
                parse: storyboard::parse,
            }),
            "mindmap" => Some(Kind {
                title: "Mind map",
                parse: mindmap::parse,
            }),
            "quadrantChart" => Some(Kind {
                title: "Quadrants",
                parse: quadrant::parse,
            }),
            "xychart" | "xychart-beta" => Some(Kind {
                title: "XY chart",
                parse: xy::parse,
            }),
            "pie" => Some(Kind {
                title: "Pie chart",
                parse: pie::parse,
            }),
            "gantt" => Some(Kind {
                title: "Schedule",
                parse: schedule::parse,
            }),
            "stateDiagram" | "stateDiagram-v2" => Some(states),
            _ => architecture::kind(f, s),
        },
        Format::Wavedrom => Some(Kind {
            title: "Wave editor",
            parse: wave::parse,
        }),
        Format::Rackdiag | Format::Packetdiag | Format::Bytefield => Some(Kind {
            title: match f {
                Format::Rackdiag => "Rack layout",
                Format::Packetdiag => "Bit layout",
                _ => "Byte layout",
            },
            parse: slots::parse,
        }),
        Format::Plantuml if activity::matches(s) => Some(Kind {
            title: "Activity diagram",
            parse: activity::parse,
        }),
        Format::Plantuml if machine::is_state(s) => Some(states),
        Format::Plantuml | Format::Structurizr => architecture::kind(f, s),
        _ => None,
    }
}

/// Preserve the original hit when the pointer crosses a small target before
/// egui recognizes a drag. Claim keyboard focus for subsequent Undo or Escape.
pub(super) fn press(ui: &Ui, response: &egui::Response) -> Option<egui::Pos2> {
    // A second click can share the release frame with the previous drag.
    if response.drag_stopped() || (!response.clicked() && !response.drag_started()) {
        return None;
    }
    response.request_focus();
    ui.input(|i| i.pointer.press_origin())
        .or_else(|| drag_position(ui, response))
}

/// Take one navigation command only while this chart owns keyboard focus.
pub(super) fn focus_key(
    ui: &Ui,
    response: &egui::Response,
    extra: &[egui::Key],
) -> Option<egui::Key> {
    use egui::Key;
    if !ui.is_enabled() || !response.has_focus() {
        return None;
    }
    lock_arrows(ui, response.id);
    ui.input_mut(|input| {
        [
            Key::ArrowRight,
            Key::ArrowLeft,
            Key::ArrowUp,
            Key::ArrowDown,
        ]
        .into_iter()
        .chain(extra.iter().copied())
        .find(|&key| input.consume_key(egui::Modifiers::NONE, key))
    })
}

/// Keep successive arrow presses on a focused drawing. Without this the
/// neighboring splitter can receive keyboard navigation on the next frame.
pub(super) fn lock_arrows(ui: &Ui, id: egui::Id) {
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        )
    });
}

pub(super) fn scroll_edges(ui: &Ui, response: &egui::Response) {
    let Some(pt) = response.interact_pointer_pos() else {
        return;
    };
    let edge = Rect::from_center_size(pt, Vec2::splat(54.));
    let clip = ui.clip_rect();
    if clip.contains(pt) && !clip.contains_rect(edge) {
        ui.scroll_to_rect_animation(edge, None, egui::style::ScrollAnimation::none());
        ui.ctx().request_repaint();
    }
}

pub(super) fn height(ui: &Ui, view: &View) -> f32 {
    (ui.available_height() - if view.docked { 32. } else { 156. }).max(116.)
}

/// Editing a selected canvas item stays anchored to its screen bounds.
/// Clicking controls inside the form should leave the editor open.
pub(super) fn edit_popup<'a>(ui: &Ui, anchor: Rect, open: &'a mut bool) -> egui::Popup<'a> {
    egui::Popup::new(
        ui.scope_id().with("diagram_edit"),
        ui.ctx().clone(),
        anchor,
        ui.layer_id(),
    )
    .open_bool(open)
    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
}

/// Reserve space for the controls below a canvas or a scrollable chart.
/// A narrow dock can wrap the interaction hint onto a second line.
pub(super) fn canvas_height(ui: &Ui, view: &View) -> f32 {
    let extra = if view.docked && ui.available_width() < 660. {
        16.
    } else {
        0.
    };
    (height(ui, view) - extra).max(100.)
}

pub(super) fn canvas(ui: &mut Ui, view: &View) -> (Rect, egui::Response) {
    let size = vec2(ui.available_width().max(1.), canvas_height(ui, view));
    ui.allocate_exact_size(size, Sense::click_and_drag())
}

pub(super) struct Inspector<'a> {
    pub source: &'a str,
    pub palette: &'a AppPalette,
    pub view: &'a mut View,
    pub reveal: &'a mut Option<Range<usize>>,
}
impl Inspector<'_> {
    pub fn line(&mut self, ui: &mut Ui, span: Range<usize>) {
        show_source(ui, self.palette, self.source, span, self.reveal);
    }
    pub fn rename(&self, ui: &mut Ui, text: &mut String, current: &str) -> bool {
        ui.horizontal_wrapped(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text("Display name")
                    .desired_width(168.)
                    .char_limit(80),
            );
            let changed = plain(text) && text.trim() != current;
            action(ui, self.palette, "Rename", changed)
                || changed && field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
        })
        .inner
    }
}

/// Give corresponding branches, plot elements and inspector keys the same
/// hue from the active workbench palette.
pub(super) fn series(p: &AppPalette, index: usize) -> egui::Color32 {
    let h = &p.harmonies;
    let colors = [
        &h.base,
        &h.complementary,
        &h.triadic_2,
        &h.triadic_1,
        &h.tetradic_1,
        &h.tetradic_2,
        &h.warm_attention,
    ];
    clip_ui::hex_to_c32(colors[index % colors.len()])
}

/// Return the physical source line when it contains a standalone statement.
pub(super) fn entry_line(s: &str, span: Range<usize>) -> Option<Range<usize>> {
    let start = s.get(..span.start)?.rfind('\n').map_or(0, |i| i + 1);
    let end = s
        .get(span.end..)?
        .find('\n')
        .map_or(s.len(), |i| span.end + i + 1);
    s[start..span.start].trim().is_empty().then_some(start..end)
}

/// Move complete physical lines as one edit. Preserve the relative
/// indentation of continuations, nested topics, and local metadata.
pub(super) fn move_lines(
    s: &str,
    span: Range<usize>,
    mut at: usize,
    from: &str,
    indent: &str,
) -> Result<String, &'static str> {
    if at > span.start && at < span.end {
        return Err("Choose a destination outside the selected block.");
    }
    let mut body = String::new();
    for line in s[span.clone()].split_inclusive('\n') {
        if line.trim().is_empty() {
            body.push_str(line);
            continue;
        }
        let tail = line
            .strip_prefix(from)
            .ok_or("Use Source for mixed indentation in the selected block.")?;
        body.push_str(indent);
        body.push_str(tail);
    }
    if at >= span.end {
        at -= span.len()
    }
    let rest = replace(s, span, "");
    Ok(insert(&rest, at, body.trim_end_matches(['\r', '\n'])))
}

pub(super) fn paint_picker(
    ui: &mut Ui,
    label: &str,
    current: &str,
    colors: &[&str],
) -> Option<String> {
    ui.horizontal(|ui| {
        ui.add_sized([48., 27.], egui::Label::new(label));
        clip_ui::ui_ext::swatches(ui, current, colors)
    })
    .inner
}
