use super::{Document, Focus, Rect, Sense, Ui, Value, WorkbenchColors, line, map_panel, vec2};
use crate::system::model::Outcome;
use std::path::Path;

const ACCESS: &str = "RFkill access stream (unopened)";

struct Radio<'a> {
    path: &'a Path,
    name: String,
    software: Option<bool>,
    hardware: Option<bool>,
    persistent: Option<&'a str>,
}

impl<'a> Radio<'a> {
    fn read(doc: &'a Document, path: &'a Path) -> Self {
        let get = |name| doc.observed_attribute(path, name);
        let identity = get("name")
            .map(|f| f.display_value())
            .or_else(|| path.file_name()?.to_str())
            .unwrap_or("Radio");
        let name = match get("type") {
            Some(kind) => format!("{identity} · {}", kind.display_value()),
            None => identity.to_owned(),
        };
        let blocked = |name| match get(name)?.semantic {
            Some(Value::Boolean(value)) => Some(value),
            _ => None,
        };
        Self {
            path,
            name,
            software: blocked("soft"),
            hardware: blocked("hard"),
            persistent: get("persistent").map(|f| f.display_value()),
        }
    }

    fn states(&self, ui: &mut Ui, rect: Rect, c: WorkbenchColors) {
        let (soft, hard) = rect.split_left_right_at_fraction(0.5);
        for (cell, label, state) in [
            (soft, "Software block", self.software),
            (hard, "Hardware block", self.hardware),
        ] {
            let Some(p) = map_panel(ui, cell.shrink2(vec2(2.0, 0.0)), c, None) else {
                continue;
            };
            let large = cell.height() > 50.0;
            let (text, color) = match state {
                Some(true) => ("Blocked", c.warning),
                Some(false) => ("Unblocked", c.accent),
                None => ("Unavailable", c.text_muted),
            };
            let mut body = cell.shrink2(vec2(8.0, 1.0));
            if cell.width() > 120.0 {
                let r = if large { 12.0 } else { 8.0 };
                let center = body.left_center() + vec2(r + 2.0, 0.0);
                p.circle_stroke(center, r, (1.8, color));
                match state {
                    Some(true) => {
                        let half = vec2(r * 0.67, -r * 0.67);
                        p.line_segment([center - half, center + half], (2.0, color));
                    }
                    Some(false) => {
                        let corner = center + vec2(-0.1, 0.35) * r;
                        p.line_segment([center - vec2(r * 0.54, 0.0), corner], (1.9, color));
                        p.line_segment([corner, center + vec2(0.55, -0.36) * r], (1.9, color));
                    }
                    None => {
                        p.hline(
                            center.x - r * 0.5..=center.x + r * 0.5,
                            center.y,
                            (1.5, color),
                        );
                    }
                }
                body.min.x += 2.0 * r + 13.0;
            }
            let (top, bottom) = body.split_top_bottom_at_fraction(0.42);
            line(
                ui,
                top,
                label,
                if large { 14.0 } else { 11.5 },
                c.text_secondary,
            );
            line(
                ui,
                bottom,
                text,
                if large { 21.0 } else { 14.0 },
                c.text_primary,
            );
        }
    }
}

fn radios(doc: &Document) -> impl Iterator<Item = Radio<'_>> {
    doc.topology.iter().flat_map(|t| {
        let nodes = if doc.title == ACCESS {
            &t.nodes[..]
        } else {
            &t.nodes[t.nodes.len().saturating_sub(1)..]
        };
        nodes.iter().map(|node| Radio::read(doc, &node.path))
    })
}

pub(super) fn title(doc: &Document) -> String {
    if doc.title == ACCESS {
        return "RFkill event/control interface · stream unopened".into();
    }
    radios(doc)
        .next()
        .map_or_else(|| doc.title.clone(), |r| r.name)
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let mut rows = radios(doc);
    let Some(first) = rows.next() else {
        return false;
    };
    if doc.title == ACCESS && rect.width() > 400.0 {
        let (name, cells) = rect.split_left_right_at_fraction(0.33);
        let (top, bottom) = name.split_top_bottom_at_fraction(0.43);
        let others = rows.count();
        let label = if others > 0 {
            format!("First radio · {others} more")
        } else {
            "Radio identity".into()
        };
        line(ui, top, &label, 11.5, c.text_secondary);
        line(ui, bottom, &first.name, 14.0, c.text_primary);
        first.states(ui, cells, c);
    } else {
        first.states(ui, rect, c);
    }
    true
}

pub(super) fn inspector(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let mut rows = radios(doc).peekable();
    if rows.peek().is_none() {
        ui.weak("No registered radio is in this observation.");
    }
    for radio in rows {
        if doc.title == ACCESS {
            focus.link(ui, doc, radio.path, &radio.name);
        }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 68.0), Sense::hover());
        radio.states(ui, rect, c);
        if let Some(persistent) = radio.persistent {
            ui.label(format!(
                "Persistent software-block initialization   {persistent}"
            ));
        }
        ui.separator();
    }
    if let Some(t) = &doc.topology
        && t.coverage != Outcome::Observed
    {
        ui.colored_label(
            c.warning,
            format!("Radio registration coverage · {}", t.coverage),
        );
    }
    ui.weak("Either block can prevent use. Unblocked radios can still be idle or disconnected.");
    if ui.small_button("Show block fields").clicked() {
        focus.query = "block".into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{model::Fact, retained_provenance_fixture};

    #[test]
    fn separate_radios_cannot_supply_each_others_missing_or_retained_block_flags() {
        let mut doc = retained_provenance_fixture();
        let mut facts = vec![
            Fact::text("Radio identity", "wifi", "/a/name".into()),
            Fact::text("Radio identity", "bt", "/b/name".into()),
            Fact::text("Software block", "Unblocked", "/a/soft".into()),
            Fact::text("Software block", "Blocked", "/b/soft".into()),
            Fact::text("Hardware block", "Blocked", "/b/hard".into()),
        ];
        facts[2].semantic = Some(Value::Boolean(false));
        facts[3].semantic = Some(Value::Boolean(true));
        facts[3].retained = true;
        facts[4].semantic = Some(Value::Boolean(true));
        doc.facts = facts;
        let wifi = Radio::read(&doc, Path::new("/a"));
        let bt = Radio::read(&doc, Path::new("/b"));
        assert_eq!(wifi.name, "wifi");
        assert_eq!((wifi.software, wifi.hardware), (Some(false), None));
        assert_eq!(bt.name, "bt");
        assert_eq!((bt.software, bt.hardware), (None, Some(true)));
    }
}
