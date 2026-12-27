//! A code can be advertised even when the device has no corresponding physical key.
use super::{Document, Focus, Topology, WorkbenchColors, cells, leaf, pair, visual};
use crate::system::input::{Capability, Report};
use egui::{Align2, FontId, Rect, Sense, Ui, pos2, vec2};

const GROUPS: &[(Capability, &str, &str)] = &[
    (Capability::Keys, "Key capabilities", "Keys / buttons"),
    (Capability::Relative, "Relative axes", "Relative axes"),
    (Capability::Absolute, "Absolute axes", "Absolute axes"),
    (Capability::Switches, "Switch capabilities", "Switches"),
    (Capability::Lights, "LED capabilities", "LEDs"),
    (
        Capability::Feedback,
        "Force feedback capabilities",
        "Force feedback",
    ),
    (Capability::Properties, "Input properties", "Properties"),
];

struct Group {
    kind: Capability,
    field: &'static str,
    name: &'static str,
    codes: Vec<usize>,
}

fn groups(doc: &Document) -> impl Iterator<Item = Group> {
    GROUPS.iter().filter_map(|&(kind, field, name)| {
        let codes = kind.codes(doc.observed_raw(field)?).ok()?;
        (!codes.is_empty()).then_some(Group {
            kind,
            field,
            name,
            codes,
        })
    })
}

// Linux input key codes, arranged for reference independently of the user's layout.
const KEY_ROWS: &[&[usize]] = &[
    &[1, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88],
    &[41, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14],
    &[15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 43],
    &[58, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 28],
    &[42, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54],
    &[29, 125, 56, 57, 100, 126, 127, 97],
];

fn key_size(code: usize) -> f32 {
    match code {
        14 | 28 => 2.0,
        15 | 43 | 58 => 1.5,
        42 | 54 => 2.5,
        57 => 6.0,
        _ => 1.0,
    }
}

fn key_name(code: usize) -> &'static str {
    match code {
        14 => "Back",
        58 => "Caps",
        29 | 97 => "Ctrl",
        42 | 54 => "Shift",
        56 | 100 => "Alt",
        125 | 126 => "Meta",
        127 => "Menu",
        _ => Capability::Keys.name(code).unwrap_or(""),
    }
}

impl Group {
    fn letter_count(&self) -> usize {
        if !matches!(self.kind, Capability::Keys) {
            return 0;
        }
        self.codes
            .iter()
            .filter(|code| matches!(**code, 16..=25 | 30..=38 | 44..=50))
            .count()
    }

    fn examples(&self, skip_mapped: bool) -> String {
        let mut codes = self
            .codes
            .iter()
            .copied()
            .filter(|code| !skip_mapped || !KEY_ROWS.iter().any(|row| row.contains(code)));
        let mut names: Vec<_> = codes
            .by_ref()
            .take(9)
            .map(|code| {
                self.kind
                    .name(code)
                    .map_or_else(|| format!("0x{code:02x}"), str::to_owned)
            })
            .collect();
        let remaining = codes.count();
        if remaining > 0 {
            names.push(format!("+{remaining} more"));
        }
        names.join(" · ")
    }
}

fn keyboard(ui: &Ui, rect: Rect, c: WorkbenchColors, codes: &[usize]) {
    let row_height = rect.height() / KEY_ROWS.len() as f32;
    let mini = row_height < 14.0;
    let p = ui.painter().with_clip_rect(rect);
    for (i, row) in KEY_ROWS.iter().enumerate() {
        let unit = rect.width() / row.iter().copied().map(key_size).sum::<f32>();
        let mut x = rect.left();
        for &code in *row {
            let width = unit * key_size(code);
            let y = rect.top() + i as f32 * row_height;
            let key = Rect::from_min_size(pos2(x, y), vec2(width, row_height)).shrink(if mini {
                0.5
            } else {
                1.5
            });
            let present = codes.binary_search(&code).is_ok();
            if mini {
                p.rect_filled(key, 1.0, if present { c.accent } else { c.border_subtle });
            } else {
                let edge = if present { c.accent } else { c.border_subtle };
                p.rect_filled(
                    key,
                    3.0,
                    if present {
                        c.accent.gamma_multiply(0.12)
                    } else {
                        c.recessed
                    },
                );
                p.rect_stroke(key, 3.0, (1.0, edge), egui::StrokeKind::Inside);
                let label = key_name(code);
                if key.width() > label.len() as f32 * 7.2 + 2.0 {
                    p.with_clip_rect(key).text(
                        key.center(),
                        Align2::CENTER_CENTER,
                        label,
                        FontId::proportional(13.0),
                        if present {
                            c.text_primary
                        } else {
                            c.text_muted
                        },
                    );
                }
            }
            x += width;
        }
    }
}

fn event_classes(doc: &Document) -> Option<String> {
    // Only shorten the display captions. Counts and plots use validated bitmaps.
    Some(
        doc.reading("Input event categories")?
            .split(" · ")
            .map(|s| s.split(" (EV_").next().unwrap_or(s))
            .collect::<Vec<_>>()
            .join(" · "),
    )
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    let name = doc
        .reading("Input name")
        .or_else(|| doc.reading("HID name"))?;
    let node = leaf(doc.shared_object().unwrap_or(&doc.path));
    let driver = doc.reading("Input driver").unwrap_or("driver unavailable");
    Some(format!("{name} · {node} · {driver}"))
}

fn bit_label(report: &Report) -> String {
    format!("{} bits · {} B", report.bits, report.bits.div_ceil(8))
}

fn reports<'a>(doc: &Document, t: &'a Topology) -> &'a [Report] {
    if doc.observed_fact("HID declared reports").is_some() {
        &t.hid_reports
    } else {
        &[]
    }
}

fn report_strip(ui: &mut Ui, rect: Rect, c: WorkbenchColors, reports: &[Report]) {
    let mut kinds = std::collections::BTreeMap::<&str, Vec<u32>>::new();
    for report in reports {
        kinds
            .entry(&report.kind)
            .or_default()
            .push(report.bits.div_ceil(8));
    }
    let groups: Vec<_> = kinds.into_iter().collect();
    cells(ui, rect, c, groups.len(), |ui, cell, i| {
        let (kind, sizes) = &groups[i];
        let title = format!("{kind} · {}", sizes.len());
        let min = sizes.iter().min().copied().unwrap_or(0);
        let max = sizes.iter().max().copied().unwrap_or(0);
        let label = if min == max {
            format!("{min} B")
        } else {
            format!("{min}–{max} B")
        };
        if cell.width() < 158.0 {
            pair(ui, cell, c, &title, &label);
            return;
        }
        let (text, chart) = cell.split_left_right_at_fraction(0.56);
        pair(ui, text, c, &title, &label);
        let p = ui.painter().with_clip_rect(cell);
        let chart = chart.shrink(6.0);
        let column = (chart.width() / sizes.len() as f32).min(14.0);
        for (j, size) in sizes.iter().enumerate() {
            let height = chart.height() * (*size as f32 / max.max(1) as f32);
            let x = chart.left() + column * j as f32;
            let r =
                Rect::from_min_size(pos2(x, chart.bottom() - height), vec2(column * 0.8, height));
            p.rect_filled(r, 1.0, c.accent);
        }
    });
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, t: &Topology, c: WorkbenchColors) {
    let groups: Vec<_> = groups(doc).collect();
    let reports = reports(doc, t);
    if groups.is_empty() && !reports.is_empty() {
        report_strip(ui, rect, c, reports);
        return;
    }
    let classes = event_classes(doc);
    cells(ui, rect, c, groups.len() + 1, |ui, cell, i| {
        if let Some(group) = groups.get(i) {
            let mut bounds = cell;
            let title = format!("{} · {}", group.name, group.codes.len());
            let letters = group.letter_count();
            if letters > 0 && cell.width() >= 178.0 {
                let (keys, text) = cell.split_left_right_at_x(cell.left() + 84.0);
                keyboard(ui, keys.shrink(4.0), c, &group.codes);
                bounds = text;
            }
            let examples = if letters > 0 {
                format!("{letters} letter codes")
            } else {
                group.examples(false)
            };
            pair(ui, bounds, c, &title, &examples);
        } else if let Some(classes) = &classes {
            pair(ui, cell, c, "Event types", classes);
        } else {
            let value = doc
                .reading("HID declared reports")
                .unwrap_or("No capability map available");
            pair(ui, cell, c, &doc.title, value);
        }
    });
}

fn capabilities(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let classes = event_classes(doc);
    let mut codes = groups(doc).peekable();
    if classes.is_none() && codes.peek().is_none() {
        return;
    }
    ui.add_space(4.0);
    visual::panel(ui, c, |ui| {
        if let Some(classes) = classes {
            if ui.link("Input event categories").clicked() {
                focus.query = "Input event categories".into();
            }
            ui.label(classes);
        }
        for group in codes {
            let mapped = group.letter_count() > 0;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .link(format!("{} · {}", group.name, group.codes.len()))
                    .clicked()
                {
                    focus.query = group.field.into();
                }
                if mapped {
                    ui.weak("Advertised key codes · example layout").on_hover_text("Linux key codes can come from buttons or shortcuts. The physical controls and keyboard layout may differ.");
                } else {
                    ui.label(group.examples(false));
                }
            });
            if mapped {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 148.0), Sense::hover());
                keyboard(ui, rect, c, &group.codes);
                let rest = group.examples(true);
                if !rest.is_empty() {
                    ui.weak(format!("Other codes · {rest}"));
                }
            }
        }
    });
}

fn descriptor(ui: &mut Ui, doc: &Document, t: &Topology, c: WorkbenchColors, focus: &mut Focus) {
    let Some(fact) = doc.facts.iter().find(|f| f.label == "HID declared reports") else {
        return;
    };
    let reports = reports(doc, t);
    ui.add_space(4.0);
    visual::panel(ui, c, |ui| {
        if ui.link("HID declared reports").clicked() {
            focus.query = "HID declared reports".into();
        }
        if reports.is_empty() {
            if let Some(summary) = doc.reading("HID declared reports") {
                ui.label(summary);
            } else {
                ui.colored_label(c.warning, fact.outcome.to_string());
            }
            return;
        }
        let max = reports.iter().map(|r| r.bits).max().unwrap_or(0);
        for r in reports {
            visual::measures(
                ui,
                c,
                &[(&r.caption(), r.bits as f64, &bit_label(r))],
                max as f64,
            );
        }
        ui.weak("Payload sizes include padding. Numbered reports use an extra byte for the ID.");
    });
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    t: &Topology,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    visual::panel(ui, c, |ui| {
        let name = if doc.reading("Input name").is_some() {
            "Input name"
        } else {
            "HID name"
        };
        if let Some(value) = doc.reading(name) {
            ui.horizontal_wrapped(|ui| {
                ui.weak(name);
                ui.heading(value);
            });
        }
        let mut fields = Vec::new();
        for (title, labels) in [
            ("Bus", &["Input bus", "HID bus"][..]),
            ("Driver", &["Input driver"][..]),
            ("Vendor ID", &["Input vendor ID", "HID vendor ID"][..]),
            ("Product ID", &["Input product ID", "HID product ID"][..]),
        ] {
            if let Some(key) = labels.iter().find(|key| doc.reading(key).is_some()) {
                fields.push((title, doc.reading(key).unwrap_or("—"), *key));
            }
        }
        visual::metrics(ui, c, focus, &fields);
        ui.weak(
            "Only advertised capabilities are shown. No input events or live key states were read.",
        );
    });
    capabilities(ui, doc, c, focus);
    descriptor(ui, doc, t, c, focus);
}
