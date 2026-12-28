use super::*;
use crate::system::model::Fact;
use little_clip_core::{config::WorkbenchAppearance, palette::AppPalette};

#[test]
fn plain_strips_preserve_units_and_format_only_visible_values() {
    let readings = [
        ("Period · ns", "20000"),
        ("Rate", "5.0 GT/s"),
        ("Size", "1.5 GiB"),
    ];
    let strips = super::super::testing::strips([190., 330., 500.], |ui, rect, c, _| {
        assert!(!pairs(ui, rect, c, std::iter::empty::<(&str, &str)>()));
        let mut formatted = 0;
        let values = readings.into_iter().inspect(|_| formatted += 1);
        assert!(pairs(ui, rect, c, values));
        assert_eq!(
            formatted,
            ((rect.width() / 125.) as usize).min(readings.len())
        );
    });
    for strip in strips {
        let expected: &[&str] = match strip.rect.width() as usize {
            190 => &["+2", "Period · ns", "20000"],
            330 => &["+1", "Period · ns", "20000", "Rate", "5.0 GT/s"],
            _ => &[
                "Period · ns",
                "20000",
                "Rate",
                "5.0 GT/s",
                "Size",
                "1.5 GiB",
            ],
        };
        assert_eq!(strip.labels, expected);
    }
}

pub(in crate::system::overview) fn snapshot(
    heading: &str,
    name: &str,
    fields: &[(&str, &str, &str)],
) -> Document {
    let mut doc = crate::system::retained_provenance_fixture();
    doc.path = Path::new("/sys/devices/example").join(name);
    doc.interface_directory = true;
    doc.facts = fields
        .iter()
        .map(|(label, value, key)| {
            let source = if key.is_empty() {
                doc.path.clone()
            } else {
                doc.path.join(key)
            };
            Fact::text(*label, *value, source)
        })
        .collect();
    let mut t = Topology::new(heading, String::new());
    t.nodes.push(Node {
        path: doc.path.clone(),
        label: name.into(),
        parent: None,
    });
    doc.topology = Some(t);
    doc
}

#[test]
fn retained_or_sibling_values_do_not_become_device_headlines() {
    let mut doc = snapshot(
        "USB topology",
        "1-4",
        &[
            ("Physical USB port path", "1-4", ""),
            ("USB product", "Selected", "product"),
            ("USB product", "Other", "1-4.2/product"),
            ("Negotiated USB speed", "480 Mb/s", "speed"),
        ],
    );
    assert!(headline(&doc).unwrap().contains("Selected"));
    doc.facts[1].retained = true;
    let value = headline(&doc).unwrap();
    assert!(!value.contains("Selected") && !value.contains("Other"));
    doc.topology.as_mut().unwrap().retained = true;
    assert!(headline(&doc).is_none());
}

#[test]
fn strips_clip_in_both_themes_and_inspectors_fit_narrow_columns() {
    for doc in [
        snapshot(
            "USB topology",
            "1-4",
            &[
                ("Physical USB port path", "1-4", ""),
                ("USB product", "Hub", "product"),
            ],
        ),
        snapshot(
            "ALSA sound card",
            "pcmC2D5p",
            &[
                ("ALSA interface", "PCM playback", ""),
                ("ALSA card number", "2", ""),
            ],
        ),
        snapshot(
            "Input access interfaces",
            "event11",
            &[
                ("Input name", "Device", "name"),
                ("Key capabilities", "10000", "capabilities/key"),
                ("Relative axes", "3", "capabilities/rel"),
            ],
        ),
        snapshot(
            "Media access interfaces",
            "video0",
            &[
                ("Media interface", "V4L2 video interface", ""),
                ("Video device name", "Camera", "name"),
            ],
        ),
    ] {
        assert_layout(&doc, strip, inspector);
    }
}

pub(in crate::system::overview) fn assert_layout(
    doc: &Document,
    strip: fn(&mut Ui, Rect, &Document, WorkbenchColors) -> bool,
    inspector: fn(&mut Ui, &Document, WorkbenchColors, &mut Focus) -> bool,
) {
    for theme in [WorkbenchAppearance::Dark, WorkbenchAppearance::Light] {
        let c = WorkbenchColors::from_palette(&AppPalette::for_appearance(theme));
        let ctx = egui::Context::default();
        for width in [46.0, 180.0, 370.0, 670.0] {
            let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(width, 42.0));
            let output = clip_ui::test_support::run_frame(&ctx, Default::default(), |ctx| {
                ctx.root_ui(|ui| assert!(strip(ui, rect, doc, c)));
            });
            assert!(!output.shapes.is_empty());
            for shape in output.shapes {
                assert!(rect.contains_rect(shape.clip_rect), "{:?}", shape.clip_rect);
                if let egui::Shape::Text(text) = shape.shape {
                    assert_eq!(text.galley.rows.len(), 1);
                }
            }
            if width < 180.0 {
                continue;
            }
            clip_ui::test_support::run_frame(&ctx, Default::default(), |ctx| {
                ctx.root_ui(|ui| {
                    ui.set_width(width);
                    assert!(inspector(ui, doc, c, &mut Focus::default()));
                    assert!(
                        ui.min_rect().width() <= width + 1.0,
                        "{} width {} exceeded {width}",
                        doc.path.display(),
                        ui.min_rect().width()
                    );
                });
            });
        }
    }
}
