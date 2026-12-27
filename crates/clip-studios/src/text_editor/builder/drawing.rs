//! Coordinated work area and inspector for the source-backed drawing tools.
//! Selection and drags belong to a single immutable revision. Only the camera
//! and a requested focus survive successful validation of an edit.
use super::*;
use canvas::{Pick, View};

pub(super) trait Surface: Send {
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
            "gantt" => Some(Kind {
                title: "Schedule",
                parse: schedule::parse,
            }),
            "stateDiagram" | "stateDiagram-v2" => Some(states),
            _ => None,
        },
        Format::Plantuml if machine::is_state(s) => Some(states),
        _ => None,
    }
}

pub(super) fn height(ui: &Ui, view: &View) -> f32 {
    (ui.available_height() - if view.docked { 32. } else { 156. }).max(116.)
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
