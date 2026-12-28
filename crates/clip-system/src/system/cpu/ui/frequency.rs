//! Policy and hardware ranges share an axis only when their sources match.
use super::{Document, Focus, WorkbenchColors, visual};
use crate::system::{
    model::{Fact, Value},
    strip::line,
};
use egui::{Rect, Sense, Ui, pos2, vec2};

const CURRENT: &str = "Requested/current policy frequency";
const LOWER: &str = "Minimum policy frequency";
const UPPER: &str = "Maximum policy frequency";

fn hz(fact: &Fact) -> Option<f64> {
    match &fact.semantic {
        Some(Value::Measurement { value, unit })
            if unit == "Hz" && value.is_finite() && *value > 0.0 =>
        {
            Some(*value)
        }
        _ => None,
    }
}

#[derive(Debug, PartialEq)]
struct Range(f64, f64);

impl Range {
    fn read(a: &Fact, b: &Fact) -> Option<Self> {
        let (low, high) = (hz(a)?, hz(b)?);
        (low <= high).then_some(Self(low, high))
    }

    fn caption(&self) -> String {
        format!("{:.3} – {:.3} GHz", self.0 / 1e9, self.1 / 1e9)
    }
}

#[derive(Debug)]
pub(super) struct Scale {
    policy: Range,
    hardware: Option<Range>,
    requested: Option<f64>,
}

impl Scale {
    pub(super) fn read(doc: &Document) -> Option<Self> {
        let (a, b) = doc.comparison_pair(LOWER, UPPER)?;
        let sibling = |key| doc.comparison_pair(LOWER, key).map(|(_, fact)| fact);
        let hardware = sibling("Minimum hardware frequency")
            .zip(sibling("Maximum hardware frequency"))
            .and_then(|(a, b)| Range::read(a, b));
        Some(Self {
            policy: Range::read(a, b)?,
            hardware,
            requested: sibling(CURRENT).and_then(hz),
        })
    }

    fn draw(&self, ui: &Ui, rect: Rect, c: WorkbenchColors) {
        let mut span = self
            .hardware
            .as_ref()
            .map_or((self.policy.0, self.policy.1), |range| {
                (range.0.min(self.policy.0), range.1.max(self.policy.1))
            });
        if let Some(value) = self.requested {
            span = (span.0.min(value), span.1.max(value));
        }
        if span.0 >= span.1 {
            return;
        }
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let track = rect.shrink2(vec2(6.0, 0.0));
        let x = |hz| track.left() + track.width() * ((hz - span.0) / (span.1 - span.0)) as f32;
        let bar = |range: &Range, width, color| {
            let y = track.center().y;
            painter.line_segment([pos2(x(range.0), y), pos2(x(range.1), y)], (width, color));
            if range.0 == range.1 {
                painter.circle_filled(pos2(x(range.0), y), width * 0.5, color);
            }
        };
        if let Some(hardware) = &self.hardware {
            bar(hardware, 11.0, c.border);
        }
        bar(&self.policy, 7.0, c.accent);
        if let Some(value) = self.requested {
            let center = pos2(x(value), track.center().y);
            painter.vline(center.x, track.y_range(), (2.0, c.text_primary));
            painter.circle_filled(center, 5.0, c.text_primary);
            painter.circle_filled(center, 2.5, c.panel);
        }
    }

    pub(super) fn strip(&self, ui: &mut Ui, rect: Rect, c: WorkbenchColors) {
        let (label, scale) = rect.split_top_bottom_at_fraction(0.48);
        line(
            ui,
            label,
            &format!("Policy · {}", self.policy.caption()),
            13.0,
            c.text_primary,
        );
        self.draw(ui, scale, c);
    }
}

pub(super) fn inventory(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let mut policies = doc
        .relations
        .iter()
        .filter(|r| r.label == "Frequency policy")
        .filter_map(|r| {
            let name = r.target.file_name()?.to_str()?;
            Some((super::numbered(name, "policy")?, name, &r.target))
        })
        .collect::<Vec<_>>();
    policies.sort_unstable_by_key(|(number, _, _)| *number);
    visual::panel(ui, c, |ui| {
        ui.strong("Frequency policies");
        ui.label("Open a policy to see its related CPUs, governor and frequency range.");
        ui.horizontal_wrapped(|ui| {
            for (_, name, target) in policies {
                focus.link(ui, doc, target, name);
            }
        });
    });
}

pub(super) fn inspector(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let values = [
        ("Policy reading", CURRENT),
        ("Governor", "Governor"),
        ("Scaling driver", "Scaling driver"),
        ("Hardware reading", "Hardware frequency"),
    ]
    .into_iter()
    .filter_map(|(caption, key)| Some((caption, doc.observed_fact(key)?.display_value(), key)))
    .collect::<Vec<_>>();
    let scale = Scale::read(doc);
    if values.is_empty() && scale.is_none() {
        return;
    }
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Frequency policy");
            if let Some(link) = doc.relations.iter().find(|r| r.label == "Frequency policy") {
                let name = link
                    .target
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                focus.link(ui, doc, &link.target, &name);
            }
        });
        visual::metrics(ui, c, focus, &values);
        if let Some(scale) = scale {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
            scale.draw(ui, rect, c);
            ui.horizontal_wrapped(|ui| {
                clip_ui::ui_ext::legend_item(
                    ui,
                    c.accent,
                    &format!("Policy · {}", scale.policy.caption()),
                );
                if let Some(hardware) = scale.hardware {
                    clip_ui::ui_ext::legend_item(
                        ui,
                        c.border,
                        &format!("Hardware · {}", hardware.caption()),
                    );
                }
                if scale.requested.is_some() {
                    clip_ui::ui_ext::legend_item(ui, c.text_primary, "Policy reading");
                }
            });
        }
        ui.small("A policy reading may be a requested P-state. The hardware clock can differ.");
        if let Some(governors) = doc.observed_raw("Available governors") {
            ui.label(format!("Available governors · {governors}"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::retained_provenance_fixture;

    #[test]
    fn policy_scale_uses_only_matching_current_hz_measurements() {
        let mut doc = retained_provenance_fixture();
        doc.facts = [
            (LOWER, 1e9),
            (UPPER, 4e9),
            (CURRENT, 3.65e9),
            ("Minimum hardware frequency", 0.5e9),
            ("Maximum hardware frequency", 4.1e9),
        ]
        .into_iter()
        .map(|(key, value)| {
            let mut fact = Fact::text(
                key,
                "fixture",
                std::path::Path::new("/fixture/policy0").join(key.replace('/', "-")),
            );
            fact.semantic = Some(Value::Measurement {
                value,
                unit: "Hz".into(),
            });
            fact.observed_generation = Some(45);
            fact
        })
        .collect();
        let scale = Scale::read(&doc).unwrap();
        assert_eq!(scale.hardware, Some(Range(0.5e9, 4.1e9)));
        assert_eq!(scale.policy, Range(1e9, 4e9));
        assert_eq!(scale.requested, Some(3.65e9));
        doc.facts[2].observed_generation = Some(46);
        doc.facts[3].source = "/fixture/policy1/low".into();
        let partial = Scale::read(&doc).unwrap();
        assert!(partial.hardware.is_none() && partial.requested.is_none());
        doc.facts[0].retained = true;
        assert!(Scale::read(&doc).is_none());
        doc.facts[0].retained = false;
        for (value, unit) in [(5e9, "Hz"), (1.0, "GHz"), (f64::NAN, "Hz"), (0.0, "Hz")] {
            doc.facts[0].semantic = Some(Value::Measurement {
                value,
                unit: unit.into(),
            });
            assert!(Scale::read(&doc).is_none());
        }
    }
}
