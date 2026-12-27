//! Keep logical GPIO values, configured PWM timing and access-node
//! permissions distinct. None of these reveal the current line consumer.
use super::*;
use crate::system::pins::line_range;
use std::ops::Range;

const PERIOD: &str = "PWM configured period (ns)";
const DUTY: &str = "PWM configured duty (ns)";
const FIELDS: &[(&str, &str)] = &[
    ("GPIO device number", "GPIO device number"),
    ("Controller", "GPIO controller label"),
    ("Line count", "GPIO line count"),
    ("Exported GPIO", "Legacy exported GPIO number"),
    ("Line offset", "GPIO line offset"),
    ("Logical value", "GPIO logical value (active-low applies)"),
    ("Direction", "GPIO direction"),
    ("Active low", "GPIO active-low configuration"),
    ("Edge", "GPIO edge configuration"),
    ("Supported channels", "PWM channel count"),
    ("Exported channel", "Exported PWM channel"),
    ("Enable flag", "PWM enable flag"),
    ("Period · ns", PERIOD),
    ("Duty · ns", DUTY),
    ("Polarity", "PWM configured polarity"),
];

fn readings(doc: &Document) -> Vec<(&'static str, &str, &'static str)> {
    FIELDS
        .iter()
        .filter_map(|&(label, key)| Some((label, doc.reading(key)?, key)))
        .collect()
}

fn range(doc: &Document) -> Option<Range<u64>> {
    let (base, count) = doc.comparison_pair("Legacy GPIO base", "GPIO line count")?;
    line_range(base.unsigned_value()?, count.unsigned_value()?).ok()
}

fn duty(doc: &Document) -> Option<f64> {
    let (duty, period) = doc.comparison_pair(DUTY, PERIOD)?;
    let duty = duty.unsigned_value()?;
    let period = period.unsigned_value()?;
    (period > 0 && duty <= period).then(|| duty as f64 / period as f64)
}

fn parent<'a>(doc: &Document, tree: &'a Topology) -> Option<&'a crate::system::buses::Node> {
    let root = doc.shared_object().unwrap_or(&doc.path);
    let selected = tree.nodes.iter().find(|node| node.path == root)?;
    tree.nodes.get(selected.parent?)
}

pub(super) fn headline(doc: &Document, tree: &Topology) -> String {
    let root = doc.shared_object().unwrap_or(&doc.path);
    if let Some(geometry) = range(doc) {
        format!(
            "{} · GPIO {}–{}",
            leaf(root),
            geometry.start,
            geometry.end - 1
        )
    } else if let Some(host) = parent(doc, tree) {
        format!("{} · {}", tree.summary, host.label)
    } else {
        tree.summary.clone()
    }
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, tree: &Topology, c: WorkbenchColors) {
    let mut fields = readings(doc);
    if doc.reading("GPIO device number").is_some() {
        fields.extend(access_readings(doc));
    }
    if let Some(controller) = parent(doc, tree) {
        fields.push(("Parent", &controller.label, ""));
    }
    if fields.is_empty() {
        line(
            ui,
            rect,
            "Registration metadata unavailable",
            13.0,
            c.text_secondary,
        );
        return;
    }
    let mut body = rect;
    if let Some(ratio) = duty(doc)
        && rect.height() > 35.0
    {
        let (main, rail) = rect.split_top_bottom_at_y(rect.bottom() - 6.0);
        body = main;
        super::super::proportion(
            &ui.painter().with_clip_rect(ui.clip_rect().intersect(rect)),
            rail,
            ratio,
            c,
        );
    }
    cells(ui, body, c, fields.len(), |ui, cell, i| {
        pair(ui, cell, c, fields[i].0, fields[i].1)
    });
}

pub(super) fn show(
    ui: &mut Ui,
    doc: &Document,
    tree: &Topology,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    let root = doc.shared_object().unwrap_or(&doc.path);
    ui.heading(format!("GPIO/PWM registration · {}", leaf(root)));
    if let Some(controller) = parent(doc, tree) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Parent");
            focus.link(ui, doc, &controller.path, &controller.label);
        });
    }
    if tree.coverage != Outcome::Observed {
        ui.colored_label(
            c.warning,
            format!("Partial registration · {}", tree.coverage),
        );
    }
    visual::metrics(ui, c, focus, &readings(doc));
    if let Some(geometry) = range(doc) {
        legacy(ui, doc, c, geometry);
    }
    if doc.title == "PWM controller" {
        channels(ui, doc, tree, root, focus);
    } else if let Some(timing) = doc
        .facts
        .iter()
        .find(|f| f.label == "PWM timing summary" && !f.retained)
    {
        if let Some(ratio) = duty(doc)
            && timing.outcome == Outcome::Observed
        {
            ui.strong(timing.display_value());
            let (rail, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 14.0), egui::Sense::hover());
            super::super::proportion(ui.painter(), rail, ratio, c);
        } else {
            ui.label(
                timing
                    .value
                    .as_deref()
                    .or(timing.error.as_deref())
                    .unwrap_or("No comparable timing readings"),
            );
        }
        ui.weak("Requested timing only. The electrical output was not measured.");
    } else if doc.title == "GPIO character-device registration" {
        ui.weak("Line consumers and signal states were not queried. The chip and event streams remain unopened.");
    } else if doc.title.contains("GPIO") {
        ui.weak("Line consumers were not queried. Exported values are logical and reflect active-low configuration.");
    }
    for r in doc
        .relations
        .iter()
        .filter(|r| r.label == "GPIO access interface" && r.target != doc.path)
    {
        ui.horizontal_wrapped(|ui| {
            ui.label("Access interface");
            focus.link(ui, doc, &r.target, &display_path_cow(&r.target));
        });
    }
    access(ui, doc, c, focus);
}

fn legacy(ui: &mut Ui, doc: &Document, c: WorkbenchColors, geometry: Range<u64>) {
    ui.strong(format!(
        "Legacy GPIO range · {}–{}",
        geometry.start,
        geometry.end - 1
    ));
    let count = geometry.end - geometry.start;
    let Some(offset) = doc
        .observed_fact("GPIO line offset")
        .and_then(Fact::unsigned_value)
        .filter(|n| *n < count)
    else {
        return;
    };
    let (rail, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), egui::Sense::hover());
    ui.painter().rect_filled(rail, 2.0, c.recessed);
    let width = rail.width() / count as f32;
    let center = rail.left() + (offset as f32 + 0.5) * width;
    let marker = Rect::from_center_size(
        egui::pos2(center, rail.center().y),
        vec2(width.max(5.0), rail.height()),
    );
    ui.painter()
        .rect_filled(marker.intersect(rail), 1.5, c.accent);
    ui.weak(format!(
        "Marked line {} at controller offset {offset}.",
        geometry.start + offset
    ));
}

fn channels(ui: &mut Ui, doc: &Document, tree: &Topology, root: &Path, focus: &mut Focus) {
    let exports: Vec<_> = tree
        .nodes
        .iter()
        .filter(|node| node.path.parent() == Some(root))
        .collect();
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("Observed exports · {}", exports.len()));
        for node in exports {
            focus.link(ui, doc, &node.path, &node.label);
        }
    });
    ui.weak("Exports alone do not identify all requested or active channels.");
}
