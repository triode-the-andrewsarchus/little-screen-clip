//! Field-driven chart design. Each layer resolves its own inline records,
//! transforms, marks and encodings against one immutable JSON index.
use super::*;
use clip_ui::buttons::choice;
use clip_ui::ui_appearance::WorkbenchColors;
use json::{Node, Patch, quote};

mod build;
mod data;
mod edit;
mod gallery;
pub(super) use gallery::paint_mark;
mod json;
mod style;
#[cfg(test)]
mod tests;
mod vega;

#[derive(Clone, Copy, Default, PartialEq)]
enum Page {
    #[default]
    Build,
    Data,
    Style,
}

#[derive(Default)]
pub(super) struct Cursor {
    page: Page,
    layer: usize,
    row: usize,
    series: usize,
    column: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Number,
    Bool,
    Computed,
}

struct Field {
    name: String,
    kind: Kind,
}

struct Layer {
    index: Option<usize>,
    title: String,
    fields: Vec<Field>,
    numeric: Vec<usize>,
    tag: Arc<()>,
}

pub(super) struct Chart {
    root: Node,
    lite: bool,
    layers: Vec<Layer>,
    tools: Tools,
}

#[derive(Default)]
struct Tools {
    drag: Option<(usize, f64)>,
    field: Option<usize>,
    cell: Option<(usize, usize, String)>,
    new_field: String,
    text: bool,
    title: Option<String>,
    axis_title: [Option<String>; 2],
    dimensions: [Option<f64>; 2],
}

struct Sheet<'a> {
    root: &'a Node,
    view: &'a Node,
    layer: &'a Layer,
    values: Option<&'a Node>,
    lite: bool,
}

fn values<'a>(root: &'a Node, view: &'a Node, lite: bool) -> Option<&'a Node> {
    if lite {
        let data = view.get("data").or_else(|| root.get("data"))?;
        data.get("values")
            .or_else(|| root.get("datasets")?.get(data.text("name")?))
    } else {
        dataset(root, view)?.get("values")
    }
}

fn dataset<'a>(root: &'a Node, view: &Node) -> Option<&'a Node> {
    let name = view.get("from")?.text("data")?;
    root.elements("data")
        .iter()
        .find(|d| d.text("name") == Some(name))
}

impl Layer {
    fn index(root: &Node, view: &Node, index: Option<usize>, lite: bool) -> Self {
        let rows = values(root, view, lite)
            .and_then(Node::items)
            .unwrap_or_default();
        let mut fields = vec![];
        if rows.len() <= 128 && rows.iter().all(Node::object) {
            fields = record_fields(rows);
        }
        let numeric = fields
            .iter()
            .enumerate()
            .filter_map(|(i, f)| (f.kind == Kind::Number).then_some(i))
            .collect();
        if lite && index.is_some() {
            transformed(root, &mut fields);
        }
        if let Some(data) = dataset(root, view) {
            transformed(data, &mut fields);
        }
        transformed(view, &mut fields);
        let title = view
            .text("name")
            .or_else(|| view.get("from")?.text("data"))
            .unwrap_or_else(|| mark_name(view, lite));
        Self {
            index,
            fields,
            numeric,
            title: format!("{} · {}", index.unwrap_or(0) + 1, short(title, 24)),
            tag: Arc::new(()),
        }
    }
}

fn record_fields(rows: &[Node]) -> Vec<Field> {
    let Some(head) = rows.first() else {
        return vec![];
    };
    head.props()
        .iter()
        .take(24)
        .filter_map(|(name, _, value)| {
            let kind = if value.number().is_some() {
                Kind::Number
            } else if value.string().is_some() {
                Kind::Text
            } else {
                Kind::Bool
            };
            let consistent = rows.iter().all(|row| {
                row.get(name).is_some_and(|n| match kind {
                    Kind::Number => n.number().is_some(),
                    Kind::Text => n.string().is_some(),
                    _ => n.boolean(),
                })
            });
            consistent.then(|| Field {
                name: name.clone(),
                kind,
            })
        })
        .collect()
}

fn transformed(node: &Node, fields: &mut Vec<Field>) {
    for t in node.elements("transform") {
        let Some(alias) = t.get("as") else { continue };
        for name in alias
            .items()
            .unwrap_or(std::slice::from_ref(alias))
            .iter()
            .filter_map(Node::string)
        {
            if fields.len() < 32 && !fields.iter().any(|f| f.name == name) {
                fields.push(Field {
                    name: name.into(),
                    kind: Kind::Computed,
                });
            }
        }
    }
}

fn mark_name(view: &Node, lite: bool) -> &str {
    let mark = if lite {
        view.get("mark").unwrap_or(view)
    } else {
        view
    };
    mark.string()
        .or_else(|| mark.text("type"))
        .unwrap_or("mark")
}

impl Chart {
    pub fn parse(format: Format, s: &str) -> Result<Self, String> {
        let root = Node::parse(s)?;
        let lite = format == Format::VegaLite;
        let layers = if lite && root.get("mark").is_some() {
            vec![Layer::index(&root, &root, None, true)]
        } else {
            root.elements(if lite { "layer" } else { "marks" })
                .iter()
                .take(32)
                .enumerate()
                .filter(|(_, v)| {
                    if lite {
                        v.get("mark").is_some()
                    } else {
                        v.text("type").is_some_and(|t| t != "group")
                    }
                })
                .map(|(i, view)| Layer::index(&root, view, Some(i), lite))
                .collect::<Vec<_>>()
        };
        if layers.is_empty() {
            return Err(
                "Use a unit chart or a layer with a mark to open the field palette.".into(),
            );
        }
        Ok(Self {
            root,
            lite,
            layers,
            tools: Tools::default(),
        })
    }

    pub fn cancel(&mut self) {
        self.tools.drag = None;
        for layer in &mut self.layers {
            if Arc::strong_count(&layer.tag) > 1 {
                layer.tag = Arc::new(());
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        at: &mut Cursor,
    ) -> Option<String> {
        at.layer = at.layer.min(self.layers.len() - 1);
        ui.horizontal_wrapped(|ui| {
            for (page, name) in [
                (Page::Build, "Build"),
                (Page::Data, "Data"),
                (Page::Style, "Style"),
            ] {
                choice(ui, &mut at.page, page, name);
            }
            if self.layers.len() > 1 {
                ui.separator();
                ui.label("Layer");
                egui::ComboBox::from_id_salt("chart_layer")
                    .selected_text(&self.layers[at.layer].title)
                    .show_ui(ui, |ui| {
                        for (i, layer) in self.layers.iter().enumerate() {
                            if ui
                                .selectable_value(&mut at.layer, i, &layer.title)
                                .changed()
                            {
                                self.tools = Tools::default();
                                at.row = 0;
                                at.series = 0;
                                at.column = 0;
                            }
                        }
                    });
            }
        });
        ui.add_space(5.);
        let spec = Sheet::new(&self.root, self.lite, &self.layers[at.layer]);
        match at.page {
            Page::Build => spec.build(ui, s, p, &mut self.tools),
            Page::Data => spec.data(ui, s, p, at, &mut self.tools),
            Page::Style => spec.style(ui, s, p, &mut self.tools),
        }
    }
}

impl<'a> Sheet<'a> {
    fn new(root: &'a Node, lite: bool, layer: &'a Layer) -> Self {
        let view = match layer.index {
            Some(i) => &root.elements(if lite { "layer" } else { "marks" })[i],
            None => root,
        };
        Self {
            root,
            view,
            lite,
            layer,
            values: values(root, view, lite),
        }
    }

    fn rows(&self) -> &[Node] {
        self.values.and_then(Node::items).unwrap_or_default()
    }

    fn mark(&self) -> &str {
        mark_name(self.view, self.lite)
    }
}

fn select(ui: &mut Ui, id: &str, current: &str, choices: &[&str]) -> Option<String> {
    let mut result = None;
    egui::ComboBox::from_id_salt(id)
        .width(84.)
        .selected_text(short(current, 18))
        .show_ui(ui, |ui| {
            for &name in choices {
                if ui.selectable_label(name == current, name).clicked() && name != current {
                    result = Some(name.into());
                }
            }
        });
    result
}
