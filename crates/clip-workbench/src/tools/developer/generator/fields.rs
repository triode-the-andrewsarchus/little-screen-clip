//! Type selection takes place in the editor pane so the data preview stays
//! visible. A field gets its identity only once its type has been chosen.
use super::model::{Field, Kind, TimeFormat};
use crate::tools::view::number_size;
use crate::{Icon, tools::view};
use egui::{Button, DragValue, TextEdit, Ui, vec2};

#[derive(Default)]
pub(super) struct Builder {
    picker: Option<Picker>,
    reveal: Option<u64>,
    // The preview may finish in a later frame, after the editor has scrolled.
    pub pending_column: Option<u64>,
}

#[derive(Default)]
struct Picker {
    target: Option<u64>,
    search: String,
    loaded: bool,
}

enum Pick {
    Pending,
    Back,
    Choose(Kind),
}

enum Action {
    New,
    Change(u64),
    Move(usize, usize),
    Remove(usize),
}

impl Builder {
    pub fn show(&mut self, ui: &mut Ui, fields: &mut Vec<Field>) {
        if let Some(picker) = &mut self.picker {
            let target = picker.target;
            let selected = fields.iter().find(|f| Some(f.id) == target);
            match egui::ScrollArea::vertical()
                .id_salt("types")
                .show(ui, |ui| picker.choose(ui, selected))
                .inner
            {
                Pick::Choose(kind) => {
                    self.reveal = Some(set_kind(fields, target, kind));
                    self.pending_column = self.reveal;
                    self.picker = None;
                }
                Pick::Back => {
                    self.picker = None;
                    self.reveal = target;
                }
                Pick::Pending => {}
            }
            return;
        }
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            ui.heading(format!("Fields  ·  {}", fields.len()));
            if view::primary(ui, "Add field", fields.len() < 64) {
                action = Some(Action::New);
            }
            if !fields.is_empty()
                && ui
                    .button("Clear")
                    .on_hover_text("Remove all fields · Undo to restore")
                    .clicked()
            {
                fields.clear();
            }
        });
        ui.add_space(3.);
        let len = fields.len();
        egui::ScrollArea::vertical()
            .id_salt("fields")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, field) in fields.iter_mut().enumerate() {
                    let response = ui
                        .push_id(field.id, |ui| {
                            view::panel(ui, |ui| {
                                if let Some(next) = field_header(ui, field, i, len) {
                                    action = Some(next);
                                }
                                options(ui, field);
                            });
                        })
                        .response;
                    if self.reveal == Some(field.id) {
                        response.scroll_to_me(None);
                        self.reveal = None;
                    }
                }
            });
        match action {
            Some(Action::New) => self.picker = Some(Picker::default()),
            Some(Action::Change(id)) => {
                self.picker = Some(Picker {
                    target: Some(id),
                    ..Default::default()
                })
            }
            Some(Action::Move(i, j)) => {
                fields.swap(i, j);
                self.reveal = Some(fields[j].id);
                self.pending_column = self.reveal;
            }
            Some(Action::Remove(i)) => {
                fields.remove(i);
            }
            None => {}
        }
    }
}

fn set_kind(fields: &mut Vec<Field>, target: Option<u64>, kind: Kind) -> u64 {
    if let Some(id) = target
        && let Some(field) = fields.iter_mut().find(|f| f.id == id)
    {
        if !field.kind.same_type(&kind) {
            if matches!(kind, Kind::PrimaryKey { .. }) {
                field.null_pct = 0;
            }
            field.kind = kind;
        }
        return id;
    }
    let id = fields.iter().map(|f| f.id).max().unwrap_or(0) + 1;
    let base = kind.default_name();
    let mut name = base.to_owned();
    let mut suffix = 2;
    while fields.iter().any(|f| f.name.eq_ignore_ascii_case(&name)) {
        name = format!("{base}_{suffix}");
        suffix += 1;
    }
    fields.push(Field::new(id, name, kind));
    id
}

impl Picker {
    fn choose(&mut self, ui: &mut Ui, selected: Option<&Field>) -> Pick {
        let mut result = Pick::Pending;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Back").clicked() {
                result = Pick::Back;
            }
            ui.strong(selected.map_or_else(
                || "New field".to_owned(),
                |f| format!("Change type of {}", f.name),
            ));
        });
        let search = ui.add(
            TextEdit::singleline(&mut self.search)
                .hint_text("Find a field type")
                .desired_width(f32::INFINITY),
        );
        if !self.loaded {
            self.loaded = true;
            search.request_focus();
            search.scroll_to_me(Some(egui::Align::Center));
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            return Pick::Back;
        }
        let accept = search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let query = self.search.trim().to_lowercase();
        let kinds: Vec<_> = Kind::catalog()
            .into_iter()
            .filter(|k| {
                [k.group(), k.label(), k.default_name()]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&query))
            })
            .collect();
        if kinds.is_empty() {
            ui.weak("No matching field types.");
        }
        if accept && let Some(first) = kinds.first() {
            return Pick::Choose(first.clone());
        }
        for group in kinds.chunk_by(|a, b| a.group() == b.group()) {
            ui.add_space(6.);
            ui.weak(group[0].group());
            ui.horizontal_wrapped(|ui| {
                for kind in group {
                    let current = selected.is_some_and(|f| f.kind.same_type(kind));
                    if ui
                        .add(Button::new(kind.label()).selected(current))
                        .clicked()
                    {
                        result = Pick::Choose(kind.clone());
                    }
                }
            });
        }
        result
    }
}

fn icon(ui: &mut Ui, icon: Icon, tooltip: &str, enabled: bool) -> bool {
    let image = icon.image_tinted(16., ui.visuals().text_color());
    ui.add_enabled(
        enabled,
        Button::image(image).frame(false).min_size(vec2(26., 28.)),
    )
    .on_hover_text(tooltip)
    .clicked()
}
fn field_header(ui: &mut Ui, field: &mut Field, i: usize, n: usize) -> Option<Action> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        let width = (ui.available_width() - 233.).max(68.);
        ui.add(
            TextEdit::singleline(&mut field.name)
                .desired_width(width)
                .hint_text("Field name")
                .char_limit(128),
        )
        .on_hover_text("Column name");
        let label = field.kind.label();
        if ui
            .add_sized(
                [137., ui.spacing().interact_size.y],
                Button::new(label).truncate(),
            )
            .on_hover_text("Change field type")
            .clicked()
        {
            action = Some(Action::Change(field.id));
        }
        if icon(ui, Icon::ArrowUp, "Move up", i > 0) {
            action = Some(Action::Move(i, i.saturating_sub(1)));
        }
        if icon(ui, Icon::ArrowDown, "Move down", i + 1 < n) {
            action = Some(Action::Move(i, i + 1));
        }
        if icon(ui, Icon::Trash, "Remove field", true) {
            action = Some(Action::Remove(i));
        }
    });
    action
}

fn number<N: egui::emath::Numeric>(ui: &mut Ui, label: &str, number: &mut N) {
    let name = ui.label(label);
    ui.add(DragValue::new(number)).labelled_by(name.id);
}

fn options(ui: &mut Ui, field: &mut Field) {
    use Kind::*;
    match &mut field.kind {
        Timestamp { start, end, format } => dates(ui, start, end, format),
        Choice(s) => value(ui, "Choices", s, "Comma-separated values", true),
        Pattern(s) => value(
            ui,
            "Pattern",
            s,
            "# digit, A uppercase, a lowercase, * letter or digit, \\ escape",
            false,
        ),
        Constant(s) => value(ui, "Value", s, "Fixed text", false),
        Email { domain } => value(ui, "Domain", domain, "example.org", false),
        _ => {}
    }
    ui.horizontal_wrapped(|ui| {
        match &mut field.kind {
            PrimaryKey { first, step } => {
                number(ui, "Start", first);
                number(ui, "Step", step);
                return;
            }
            Integer { min, max } => {
                number(ui, "Min", min);
                number(ui, "Max", max);
            }
            Decimal {
                min,
                max,
                precision,
            } => {
                number(ui, "Min", min);
                number(ui, "Max", max);
                let label = ui.label("Places");
                ui.add(DragValue::new(precision).range(0..=8))
                    .labelled_by(label.id);
            }
            Boolean { true_pct } => percent(ui, "True", true_pct),
            RandomString { length } => {
                let label = ui.label("Length");
                ui.add(
                    DragValue::new(length)
                        .min_size(number_size(ui, "8888"))
                        .range(1..=1024),
                )
                .labelled_by(label.id);
            }
            _ => {}
        }
        percent(ui, "Null", &mut field.null_pct);
    });
}
fn percent(ui: &mut Ui, title: &str, value: &mut u8) {
    let label = ui.label(title);
    ui.add(
        DragValue::new(value)
            .min_size(number_size(ui, "888%"))
            .range(0..=100)
            .suffix("%"),
    )
    .labelled_by(label.id)
    .on_hover_text(format!("Probability per row · {title}"));
}
fn value(ui: &mut Ui, title: &str, text: &mut String, hint: &str, multiline: bool) {
    ui.horizontal(|ui| {
        let label = ui.label(title);
        let edit = if multiline {
            TextEdit::multiline(text).desired_rows(1)
        } else {
            TextEdit::singleline(text)
        };
        ui.add(
            edit.desired_width(f32::INFINITY)
                .hint_text(hint)
                .char_limit(4096),
        )
        .labelled_by(label.id)
        .on_hover_text(hint);
    });
}
fn dates(ui: &mut Ui, start: &mut String, end: &mut String, format: &mut TimeFormat) {
    ui.horizontal_wrapped(|ui| {
        let label = ui.label("Format");
        egui::ComboBox::from_id_salt("time-format")
            .selected_text(format.label())
            .show_ui(ui, |ui| {
                for f in TimeFormat::ALL {
                    ui.selectable_value(format, f, f.label());
                }
            })
            .response
            .labelled_by(label.id);
        ui.weak("UTC");
    });
    for (name, text) in [("From", start), ("To", end)] {
        ui.horizontal(|ui| {
            let label = view::aligned(ui, 48., 22., egui::Label::new(name));
            ui.add(
                TextEdit::singleline(text)
                    .desired_width(f32::INFINITY)
                    .hint_text("YYYY-MM-DD")
                    .char_limit(32),
            )
            .labelled_by(label.id)
            .on_hover_text("Include whole dates or enter YYYY-MM-DD HH:MM:SS");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn new_fields_require_a_type_and_duplicate_names_are_numbered() {
        let mut h = Harness::builder()
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .with_size([430., 680.])
            .build_ui_state(
                |ui, (builder, rows): &mut (Builder, Vec<Field>)| {
                    builder.show(ui, rows);
                },
                (Builder::default(), Vec::new()),
            );
        h.get_by_label("Add field").click();
        h.run();
        assert!(h.state().1.is_empty());
        h.get_by_label("Back").click();
        h.run();
        assert!(h.state().1.is_empty());
        for count in 1..=2 {
            h.get_by_label("Add field").click();
            h.run();
            h.get_by_label("Email").click();
            h.run();
            assert_eq!(h.state().1.len(), count);
        }
        let fields = &h.state().1;
        assert_ne!(fields[0].id, fields[1].id);
        assert_eq!((&*fields[0].name, &*fields[1].name), ("email", "email_2"));
    }

    #[test]
    fn editing_a_type_preserves_identity_and_existing_options_and_disallows_null_keys() {
        let mut fields = vec![Field::new(41, "key", Kind::Integer { min: 10, max: 15 })];
        fields[0].null_pct = 30;
        set_kind(&mut fields, Some(41), Kind::Integer { min: 0, max: 1 });
        assert_eq!(fields[0].kind, Kind::Integer { min: 10, max: 15 });
        set_kind(
            &mut fields,
            Some(41),
            Kind::PrimaryKey { first: 1, step: 1 },
        );
        assert_eq!(
            (fields[0].id, &*fields[0].name, fields[0].null_pct),
            (41, "key", 0)
        );
    }
}
