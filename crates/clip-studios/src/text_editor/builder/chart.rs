//! Field-driven chart design. Each layer resolves records, declared fields,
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
mod layers;
mod plot;
mod style;
#[cfg(test)]
mod tests;
mod tuning;
mod vega;

const MAX_LAYERS: usize = 32;
const MAX_ROWS: usize = 512;

#[derive(Clone, Copy, Default, PartialEq)]
enum Page {
    #[default]
    Build,
    Data,
    Style,
    Layers,
}

enum Destination {
    Row(usize),
    Layer(usize, Page),
}

#[derive(Default)]
pub(super) struct Cursor {
    page: Page,
    layer: usize,
    row: usize,
    series: usize,
    column: usize,
    bars: bool,
    next: Option<(Destination, std::sync::Weak<()>)>,
}

impl Cursor {
    fn after_edit(&mut self, layer: &Layer, to: Destination) {
        self.next = Some((to, Arc::downgrade(&layer.tag)));
    }

    fn select(&mut self, index: usize, tools: &mut Tools) {
        if self.layer != index {
            self.layer = index;
            self.row = 0;
            self.series = 0;
            self.column = 0;
            self.bars = false;
            *tools = Tools::default();
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Number,
    Bool,
    Temporal,
    Ordinal,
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
    linked: bool,
    tag: Arc<()>,
    plot: Option<plot::Plot>,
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
    point: Option<plot::Drag>,
    cell_focus: bool,
    last_row: Option<usize>,
    field: Option<usize>,
    cell: Option<(usize, usize, String)>,
    new_field: String,
    text: bool,
    title: Option<String>,
    axis_title: [Option<String>; 2],
    dimensions: [Option<f64>; 2],
    overlay: layers::Draft,
    tuning: tuning::Draft,
}

struct Sheet<'a> {
    root: &'a Node,
    view: &'a Node,
    layer: &'a Layer,
    values: Option<&'a Node>,
    lite: bool,
}

fn values<'a>(root: &'a Node, view: &'a Node, lite: bool) -> Option<&'a Node> {
    let data = source_data(root, view, lite)?;
    data.get("values").or_else(|| {
        lite.then_some(root)?
            .get("datasets")?
            .get(data.text("name")?)
    })
}

fn source_data<'a>(root: &'a Node, view: &'a Node, lite: bool) -> Option<&'a Node> {
    if lite {
        view.get("data").or_else(|| root.get("data"))
    } else {
        dataset(root, view)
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
        let inline = values(root, view, lite);
        let rows = inline.and_then(Node::items).unwrap_or_default();
        let mut fields = vec![];
        if rows.len() <= MAX_ROWS && rows.iter().all(Node::object) {
            fields = record_fields(rows);
        }
        let numeric = fields
            .iter()
            .enumerate()
            .filter_map(|(i, f)| (f.kind == Kind::Number).then_some(i))
            .collect();
        // Only numeric cells from editable rows can be dragged on the plot.
        // Linked fields live exclusively in the channel and layer controls.
        let linked = inline.is_none()
            && source_data(root, view, lite).is_some_and(|data| data.text("url").is_some());
        if linked {
            declared_fields(root, view, lite, &mut fields);
        }
        if lite && index.is_some() {
            transformed(root, &mut fields);
        }
        if let Some(data) = dataset(root, view) {
            transformed(data, &mut fields);
        }
        transformed(view, &mut fields);
        let mut layer = Self {
            index,
            fields,
            numeric,
            linked,
            title: String::new(),
            tag: Arc::new(()),
            plot: None,
        };
        let sheet = Sheet::new(root, lite, &layer);
        let title = match view.text("name") {
            Some(name) => short(name, 24),
            None => {
                let mark = short(sheet.mark(), 14);
                let axis = sheet.overlay_axes()[1];
                if let Some(name) = sheet.binding(axis).and_then(|ch| ch.text("field")) {
                    format!("{mark} · {}", short(name, 15))
                } else {
                    mark
                }
            }
        };
        layer.plot = sheet.plot();
        layer.title = format!("{} · {title}", index.unwrap_or(0) + 1);
        layer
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

fn push_field(fields: &mut Vec<Field>, name: &str, kind: Kind) {
    if fields.len() < 32 && !name.is_empty() && !fields.iter().any(|f| f.name == name) {
        fields.push(Field {
            name: name.into(),
            kind,
        });
    }
}

// The JSON itself is the authority. Don't open the URL or infer the columns
// of an arbitrary file from a matching sample name.
fn declared_fields(root: &Node, view: &Node, lite: bool, fields: &mut Vec<Field>) {
    if lite {
        let local = view.get("encoding");
        let inherited = root.get("encoding").filter(|_| !std::ptr::eq(root, view));
        for (_, _, channel) in local.into_iter().chain(inherited).flat_map(Node::props) {
            for item in channel.items().unwrap_or(std::slice::from_ref(channel)) {
                if let Some(name) = item.text("field") {
                    let kind = match item.text("type") {
                        Some("quantitative") => Kind::Number,
                        Some("temporal") => Kind::Temporal,
                        Some("ordinal") => Kind::Ordinal,
                        _ => Kind::Text,
                    };
                    push_field(fields, name, kind);
                }
            }
        }
    } else if let Some(parse) = dataset(root, view)
        .and_then(|data| data.get("format"))
        .and_then(|format| format.get("parse"))
    {
        for (field, _, target) in parse.props() {
            let kind = match target.string().and_then(|s| s.split(':').next()) {
                Some("number") => Kind::Number,
                Some("boolean") => Kind::Bool,
                Some("date" | "utc") => Kind::Temporal,
                Some("string") => Kind::Text,
                _ => continue,
            };
            push_field(fields, field, kind);
        }
    }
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
            push_field(fields, name, Kind::Computed);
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
        let views = root.elements(if lite { "layer" } else { "marks" });
        if views.len() > MAX_LAYERS {
            return Err(format!(
                "The chart designer supports up to {MAX_LAYERS} layers."
            ));
        }
        if lite && root.get("mark").is_some() && root.get("layer").is_some() {
            return Err("Choose a mark or a layer array at the chart root.".into());
        }
        let layers = if lite && root.get("mark").is_some() {
            vec![Layer::index(&root, &root, None, true)]
        } else {
            views
                .iter()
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
        self.tools.point = None;
        self.tools.field = None;
        self.tools.tuning = tuning::Draft::default();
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
        // Keep the previous selection while the worker checks a proposal.
        // Rejection keeps the old layer alive and cancels the navigation.
        if ui.is_enabled()
            && let Some((to, layer)) = at.next.take()
            && layer.upgrade().is_none()
        {
            match to {
                Destination::Row(i) => at.row = i,
                Destination::Layer(index, page) => {
                    at.select(index, &mut self.tools);
                    at.page = page;
                }
            }
        }
        at.layer = at.layer.min(self.layers.len() - 1);
        ui.horizontal_wrapped(|ui| {
            for (page, name) in [
                (Page::Build, "Build"),
                (Page::Data, "Data"),
                (Page::Style, "Style"),
            ] {
                choice(ui, &mut at.page, page, name);
            }
            let label = format!("Layers ({})", self.layers.len());
            if ui
                .add(clip_ui::buttons::selection_button(
                    Some(clip_ui::icons::Icon::Layers),
                    label,
                    at.page == Page::Layers,
                    p,
                ))
                .on_hover_text("Add, duplicate, reorder or remove chart layers")
                .clicked()
            {
                at.page = Page::Layers;
            }
            if self.layers.len() > 1 && at.page != Page::Layers {
                if ui.available_size_before_wrap().x > 144. {
                    ui.separator();
                } else {
                    ui.end_row();
                    ui.label("Layer");
                }
                egui::ComboBox::from_id_salt("chart_layer")
                    .selected_text(&self.layers[at.layer].title)
                    .show_ui(ui, |ui| {
                        for (i, layer) in self.layers.iter().enumerate() {
                            if ui.selectable_label(at.layer == i, &layer.title).clicked() {
                                at.select(i, &mut self.tools);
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
            Page::Layers => self.layer_page(ui, s, p, at),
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
        .width(if id == "type" { 116. } else { 84. })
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
