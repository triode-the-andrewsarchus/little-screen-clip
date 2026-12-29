//! Page operations target only the mxfile envelope. A duplicate copies the
//! literal diagram body, including any deflate payload, without unpacking it.
use super::*;
use clip_ui::{buttons::selection_button, icons::Icon};

pub(super) struct Metadata {
    range: Span,
    name: String,
    label: Attribute,
    id: Attribute,
}

impl Metadata {
    pub fn read(s: &str, n: Node) -> Self {
        Self {
            range: n.range(),
            name: n.attribute("name").unwrap_or("Page").into(),
            label: Attribute::read(s, n, "name"),
            id: Attribute::read(s, n, "id"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Add,
    Copy,
    Rename,
}

pub(super) struct Prompt {
    action: Action,
    name: String,
    focus: bool,
}

impl Book {
    pub(super) fn tabs(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) {
        if self.pages.len() < 2 {
            return;
        }
        let mut at = self.at;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.label(if self.pages[0].meta.is_some() {
                "Page"
            } else {
                "Plane"
            });
            if self.pages.len() <= 3 && ui.available_width() > 460. {
                for (i, page) in self.pages.iter().enumerate() {
                    if ui
                        .add(selection_button(None, short(&page.title, 19), i == at, p))
                        .on_hover_text(&page.title)
                        .clicked()
                    {
                        at = i;
                    }
                }
            } else {
                if ui
                    .add_enabled(
                        at > 0,
                        ButtonRole::Secondary
                            .button_with_icon(Some(Icon::ArrowLeft), "", p)
                            .compact(),
                    )
                    .on_hover_text("Previous page")
                    .clicked()
                {
                    at -= 1;
                }
                egui::ComboBox::from_id_salt("xml_page")
                    .width(174.)
                    .selected_text(&self.pages[at].title)
                    .show_ui(ui, |ui| {
                        for (i, page) in self.pages.iter().enumerate() {
                            ui.selectable_value(&mut at, i, &page.title);
                        }
                    });
                if ui
                    .add_enabled(
                        at + 1 < self.pages.len(),
                        ButtonRole::Secondary
                            .button_with_icon(Some(Icon::ArrowRight), "", p)
                            .compact(),
                    )
                    .on_hover_text("Next page")
                    .clicked()
                {
                    at += 1;
                }
            }
            ui.small("Rendered shows all pages");
        });
        if at != self.at {
            self.cancel();
            self.at = at;
            view.reset();
        }
    }

    fn change_page(&mut self, s: &str, at: usize, text: String) -> String {
        self.whole = Some(Region {
            at,
            range: 0..s.len(),
            packed: false,
        });
        text
    }

    pub(super) fn modify_page(&mut self, s: &str, intent: Action, name: &str) -> Option<String> {
        let name = name.trim();
        if name.is_empty() || name.contains(['\r', '\n']) {
            return None;
        }
        let meta = self.pages[self.at].meta.as_ref()?;
        let title = meta.label.put(name);
        if intent == Action::Rename {
            return Some(self.change_page(s, self.at, patches(s, vec![title])));
        }
        if self.pages.len() >= 16 {
            return None;
        }
        let id = self.next_page.as_deref()?;
        let body = if intent == Action::Copy {
            let offset = meta.range.start;
            let changes = [title, meta.id.put(id)]
                .into_iter()
                .map(|(r, v)| (r.start - offset..r.end - offset, v))
                .collect();
            patches(&s[meta.range.clone()], changes)
        } else {
            let name = escape(name);
            format!(
                r#"<diagram id="{id}" name="{name}"><mxGraphModel pageWidth="800" pageHeight="600"><root><mxCell id="0"/><mxCell id="1" parent="0"/></root></mxGraphModel></diagram>"#
            )
        };
        let indent = s[..meta.range.start]
            .rsplit('\n')
            .next()
            .filter(|t| t.trim().is_empty())
            .unwrap_or("");
        let at = meta.range.end;
        let next = replace(s, at..at, &format!("{}{indent}{body}", newline(s)));
        Some(self.change_page(s, self.at + 1, next))
    }

    pub(super) fn reorder(&mut self, s: &str, at: usize) -> Option<String> {
        if at == self.at {
            return None;
        }
        let range = |i: usize| Some(self.pages.get(i)?.meta.as_ref()?.range.clone());
        let swapped = swap(s, [range(self.at)?, range(at)?]);
        Some(self.change_page(s, at, swapped))
    }

    pub(super) fn page_tools(&mut self, ui: &mut Ui, p: &AppPalette, s: &str) -> Option<String> {
        let page = &self.pages[self.at];
        let meta = page.meta.as_ref()?;
        let mut reorder = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.strong(short(&meta.name, 19));
            ui.small(if page.plain.is_some() {
                "Packed"
            } else {
                "XML"
            });
            for (to, icon, hint) in [
                (self.at.checked_sub(1), Icon::ArrowLeft, "Move page earlier"),
                (
                    (self.at + 1 < self.pages.len()).then_some(self.at + 1),
                    Icon::ArrowRight,
                    "Move page later",
                ),
            ] {
                if to.is_some()
                    && ui
                        .add(
                            ButtonRole::Secondary
                                .button_with_icon(Some(icon), "", p)
                                .compact(),
                        )
                        .on_hover_text(hint)
                        .clicked()
                {
                    reorder = to;
                }
            }
        });
        if let Some(at) = reorder {
            return self.reorder(s, at);
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for (op, label, icon) in [
                (Action::Add, "Page", Icon::Plus),
                (Action::Rename, "Rename", Icon::Pencil),
                (Action::Copy, "Duplicate", Icon::Copy),
            ] {
                let enabled = op == Action::Rename || self.pages.len() < 16;
                if ui
                    .add_enabled(
                        enabled,
                        ButtonRole::Secondary
                            .button_with_icon(Some(icon), label, p)
                            .compact(),
                    )
                    .clicked()
                {
                    let name = match op {
                        Action::Add => format!("Page {}", self.pages.len() + 1),
                        Action::Rename => meta.name.clone(),
                        Action::Copy => format!("{} copy", meta.name),
                    };
                    self.prompt = Some(Prompt {
                        action: op,
                        name,
                        focus: true,
                    });
                }
            }
        });
        ui.separator();
        self.page_prompt(ui, p, s)
    }

    fn page_prompt(&mut self, ui: &mut Ui, p: &AppPalette, s: &str) -> Option<String> {
        let mut prompt = self.prompt.take()?;
        let enter = text_field(
            ui,
            &mut prompt.name,
            "Page name",
            &mut prompt.focus,
            ui.available_width(),
            110,
        );
        let valid = !prompt.name.trim().is_empty();
        let label = match prompt.action {
            Action::Add => "Create page",
            Action::Rename => "Rename page",
            Action::Copy => "Duplicate page",
        };
        let mut cancel = false;
        let apply = ui
            .horizontal(|ui| {
                let save = action(ui, p, label, valid);
                cancel = ui
                    .add(ButtonRole::Secondary.button("Cancel", p).compact())
                    .clicked();
                save
            })
            .inner;
        if (enter || apply) && valid {
            return self.modify_page(s, prompt.action, &prompt.name);
        }
        if !cancel {
            self.prompt = Some(prompt);
        }
        None
    }
}
