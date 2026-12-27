//! Action attributes live after the semicolon, before any URL. A legacy
//! #color: prefix is ignored by the native renderer and must not be emitted.
use super::*;

const SHAPES: [&str; 7] = [
    "task",
    "procedure",
    "input",
    "output",
    "load",
    "save",
    "object",
];

fn recognized(name: &str) -> bool {
    let normalized = name.trim().replace('-', "").to_ascii_lowercase();
    SHAPES.contains(&normalized.as_str())
        || matches!(
            normalized.as_str(),
            "continuous" | "objectsignal" | "trigger" | "sendsignal" | "acceptevent" | "timeevent"
        )
}

#[derive(Debug)]
pub(super) struct Style {
    pub color: Option<Range<usize>>,
    pub shape: Option<Range<usize>>,
    at: usize,
}

impl Style {
    pub(super) fn read(mut tail: &str, end: usize) -> Self {
        let mut style = Self {
            color: None,
            shape: None,
            at: end - tail.len(),
        };
        while let Some((name, rest)) = tail
            .trim_start()
            .strip_prefix("<<")
            .and_then(|v| v.split_once(">>"))
        {
            let finish = end - rest.len() - 2;
            let span = finish - name.len()..finish;
            if name.starts_with('#')
                && !name.starts_with("##")
                && name[1..].chars().all(|c| c.is_ascii_alphanumeric())
            {
                style.color = Some(span);
            } else if style.shape.is_none() && recognized(name) {
                style.shape = Some(span);
            }
            tail = rest;
            style.at = end - rest.len();
        }
        style
    }

    pub(super) fn write(&self, s: &str, slot: &Option<Range<usize>>, value: &str) -> String {
        if let Some(span) = slot {
            if value.is_empty() {
                let mut start = span.start - 2;
                if s[..start].ends_with(' ') {
                    start -= 1;
                }
                return replace(s, start..span.end + 2, "");
            }
            return replace(s, span.clone(), value);
        }
        if value.is_empty() {
            s.into()
        } else {
            replace(s, self.at..self.at, &format!(" <<{value}>>"))
        }
    }

    pub(super) fn shape<'a>(&self, s: &'a str) -> &'a str {
        self.shape.as_ref().map_or("", |r| &s[r.clone()])
    }

    pub(super) fn choose_shape(&self, ui: &mut Ui, s: &str) -> Option<String> {
        let current = self.shape(s);
        let mut kind = current;
        let label = |v: &'static str| if v.is_empty() { "Rounded" } else { v };
        egui::ComboBox::from_id_salt("action_shape")
            .width(110.)
            .selected_text(if current.is_empty() {
                "Rounded"
            } else {
                current
            })
            .show_ui(ui, |ui| {
                for choice in std::iter::once("").chain(SHAPES) {
                    ui.selectable_value(&mut kind, choice, label(choice));
                }
            });
        (kind != current).then(|| self.write(s, &self.shape, kind))
    }

    pub(super) fn fill(&self, ui: &mut Ui, s: &str) -> Option<String> {
        let swatches = [
            "#A9D7FF",
            "#A7E6C6",
            "#FFE3A7",
            "#FFC1C1",
            "#D7C1F6",
            "#E0E0E0",
            "transparent",
        ];
        let current = self.color.as_ref().map_or("transparent", |r| &s[r.clone()]);
        let chosen = drawing::paint_picker(ui, "Fill", current, &swatches)?;
        let value = if chosen == "transparent" { "" } else { &chosen };
        (chosen != current).then(|| self.write(s, &self.color, value))
    }
}

pub(super) fn outline(sc: &canvas::Scene<'_>, r: Rect, shape: &str, fill: Color32, stroke: Stroke) {
    let d = vec2(12. * sc.scale(), 0.);
    let [a, b, c, e] = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ];
    let points = match shape {
        "input" => vec![a, b, r.right_center() - d, c, e],
        "output" => vec![a, b - d, r.right_center(), c - d, e],
        "load" => vec![a, b - d, c, e + d],
        "save" => vec![a + d, b, c - d, e],
        _ => {
            sc.paint.rect(
                r,
                if shape.is_empty() { 10. } else { 0. },
                fill,
                stroke,
                StrokeKind::Inside,
            );
            if shape == "procedure" {
                for x in [a.x + d.x, b.x - d.x] {
                    sc.paint.line_segment([pos2(x, a.y), pos2(x, e.y)], stroke);
                }
            }
            return;
        }
    };
    if shape == "input" {
        sc.paint
            .rect_filled(r.shrink2(vec2(d.x * 0.5, 0.)).translate(-d * 0.5), 0., fill);
        for p in [b, c] {
            sc.paint.add(egui::Shape::convex_polygon(
                vec![p, p - d, r.right_center() - d],
                fill,
                Stroke::NONE,
            ));
        }
        sc.paint.add(egui::Shape::closed_line(points, stroke));
    } else {
        sc.paint
            .add(egui::Shape::convex_polygon(points, fill, stroke));
    }
}
