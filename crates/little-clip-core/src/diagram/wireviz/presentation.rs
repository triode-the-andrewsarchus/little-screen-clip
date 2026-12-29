//! Typed, data-only harness presentation; external and report features stay inert.
use super::*;

#[derive(Default)]
struct Backgrounds {
    graph: Option<[u8; 3]>,
    connector: Option<[u8; 3]>,
    cable: Option<[u8; 3]>,
    bundle: Option<[u8; 3]>,
}

/// Applies presentation defaults after physical component normalization.
pub(super) fn apply(root: &Mapping, harness: &mut Harness) -> Result<(), String> {
    let backgrounds = read(root, &mut harness.warnings)?;
    harness.background = backgrounds.graph;
    for connector in &mut harness.connectors {
        connector.background = connector.background.or(backgrounds.connector);
    }
    for cable in &mut harness.cables {
        cable.background = cable.background.or(if cable.bundle {
            backgrounds.bundle
        } else {
            backgrounds.cable
        });
    }
    omissions(root, &mut harness.warnings);
    Ok(())
}

pub(super) fn flag(attrs: &Mapping, name: &str, default: bool) -> Result<bool, String> {
    match attrs.get_str(name) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(format!("{name} must be a boolean")),
    }
}

pub(super) fn color(attrs: &Mapping, name: &str) -> Result<Option<[u8; 3]>, String> {
    match attrs.get_str(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let value = value
                .as_str()
                .ok_or_else(|| format!("{name} must be a color string"))?;
            let bands = colors::bands(value)?;
            if let [color] = bands.as_slice() {
                Ok(Some(*color))
            } else {
                Err(format!("{name} requires one solid color"))
            }
        }
    }
}

fn read(root: &Mapping, warnings: &mut Vec<String>) -> Result<Backgrounds, String> {
    let Some(options) = root.get_str("options") else {
        return Ok(Backgrounds::default());
    };
    let options = mapping(options, "WireViz options")?;
    let graph = color(options, "bgcolor")?;
    let node = color(options, "bgcolor_node")?.or_else(|| {
        matches!(options.get_str("bgcolor_node"), Some(Value::Null))
            .then_some(graph)
            .flatten()
    });
    let cable = color(options, "bgcolor_cable")?.or(node);
    for (key, _) in options.iter() {
        let key = key.as_str().ok_or("WireViz option names must be text")?;
        if [
            "bgcolor",
            "bgcolor_node",
            "bgcolor_connector",
            "bgcolor_cable",
            "bgcolor_bundle",
            "template_separator",
        ]
        .contains(&key)
        {
            continue;
        }
        let message = match key {
            "fontname" => {
                "Requested font settings are not applied; the preview uses its portable font set"
            }
            "color_mode" => {
                "Requested color-name text formatting is not applied; conductor color bands are shown"
            }
            "mini_bom_mode" => "The preview shows catalog details beside each component",
            _ => "Unrecognized harness presentation options are not applied",
        };
        if !warnings.iter().any(|warning| warning == message) {
            warnings.push(message.into());
        }
    }
    Ok(Backgrounds {
        graph,
        connector: color(options, "bgcolor_connector")?.or(node),
        cable,
        bundle: color(options, "bgcolor_bundle")?.or(cable),
    })
}

// WireViz permits inline units or separate unit fields. Leave inline text
// alone and apply the language defaults only to unqualified numbers.
fn measurement(attrs: &Mapping, key: &str, unit: &str, default: &str) -> Option<String> {
    let value = attrs.get_str(key)?;
    let value = match value.as_str() {
        Some(s) if s.parse::<f64>().is_err() => return Some(s.to_owned()),
        Some(s) => s.to_owned(),
        None => value.as_f64()?.to_string(),
    };
    let unit = attrs
        .get_str(unit)
        .and_then(Value::as_str)
        .unwrap_or(default);
    Some(format!("{value} {unit}"))
}

pub(super) fn dimensions(attrs: &Mapping) -> Vec<String> {
    let mut gauge = measurement(attrs, "gauge", "gauge_unit", "mm²");
    if let Some(gauge) = &mut gauge
        && attrs.get_str("show_equiv").and_then(Value::as_bool) == Some(true)
        && let Some(other) = equivalent_gauge(gauge)
    {
        gauge.push_str(&format!(" (≈ {other})"));
    }
    gauge
        .into_iter()
        .chain(measurement(attrs, "length", "length_unit", "m"))
        .collect()
}

// Nominal solid round cross section only. AWG 36 is 0.127 mm in
// diameter, and a 39-step decrease multiplies the diameter by 92.
// Leave nonstandard gauges and custom text exactly as written.
fn equivalent_gauge(gauge: &str) -> Option<String> {
    let (number, unit) = gauge.trim().split_once(char::is_whitespace)?;
    let reference = std::f64::consts::PI * 0.127_f64.powi(2) / 4.;
    match unit.trim().to_ascii_lowercase().as_str() {
        "awg" => {
            let n = number.parse::<u8>().ok()?;
            if n > 40 || (n == 0 && number != "0") {
                return None;
            }
            let area = reference * 92_f64.powf((36. - f64::from(n)) * 2. / 39.);
            let digits = (2. - area.log10().floor()).max(0.) as usize;
            Some(format!("{area:.digits$} mm²"))
        }
        "mm2" | "mm²" => {
            let area = number.parse::<f64>().ok()?;
            let n = (36. - 19.5 * (area / reference).log(92.)).round();
            (0.0..=40.0)
                .contains(&n)
                .then(|| format!("{} AWG", n as u8))
        }
        _ => None,
    }
}

pub(super) fn part_notes(root: &Mapping, harness: &mut Harness) -> Result<(), String> {
    let mut populated = vec![HashSet::new(); harness.connectors.len()];
    for endpoint in harness.links.iter().flat_map(|link| link.endpoints) {
        if let Endpoint::Pin { connector, pin } = endpoint {
            populated[connector].insert(pin);
        }
    }
    let mut truncated = false;
    for ((_, attrs), (connector, pins)) in attributes::components(root, "connectors")?
        .into_iter()
        .zip(harness.connectors.iter_mut().zip(populated))
    {
        if connector.used {
            connector.part_notes = annotations(attrs, Some(pins.len()), None, &mut truncated);
            connector.image = image(attrs);
        }
    }
    for ((_, attrs), cable) in attributes::components(root, "cables")?
        .into_iter()
        .zip(&mut harness.cables)
    {
        if cable.used {
            cable.part_notes = annotations(attrs, None, Some(cable.wires.len()), &mut truncated);
            cable.image = image(attrs);
        }
    }
    if let Some(items) = root
        .get_str("additional_bom_items")
        .and_then(Value::as_sequence)
    {
        truncated |= items.len() > 16;
        for item in items.iter().take(16).filter_map(Value::as_mapping) {
            let description = item.get_str("description").and_then(note_value);
            let qty = item.get_str("qty").and_then(note_value);
            let details = catalog(item, None);
            let row = [
                description,
                qty.map(|qty| format!("Qty {qty}")),
                Some(details),
            ]
            .into_iter()
            .flatten()
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
            .join(" | ");
            if !row.is_empty() {
                let mut text: String = row.chars().take(128).collect();
                if text.len() < row.len() {
                    text.push('…');
                    truncated = true;
                }
                harness.loose_part_notes.push(text);
            }
        }
    }
    if truncated {
        harness.warnings.push(
            "Some catalog details exceed the preview text budget; they remain in Source.".into(),
        );
    }
    Ok(())
}

fn image(attrs: &Mapping) -> Option<ComponentImage> {
    let image = attrs.get_str("image")?.as_mapping()?;
    let source = image.get_str("src")?.as_str()?;
    if source.is_empty() || source.len() > 2048 {
        return None;
    }
    let size = |key| {
        u16::try_from(image.get_str(key)?.as_u64()?)
            .ok()
            .filter(|n| *n > 0)
    };
    Some(ComponentImage {
        source: source.to_owned(),
        width: size("width"),
        height: size("height"),
    })
}

fn annotations(
    attrs: &Mapping,
    populated: Option<usize>,
    wires: Option<usize>,
    truncated: &mut bool,
) -> Vec<String> {
    let mut rows = Vec::new();
    let mut line = |row: String| {
        if row.is_empty() {
            return;
        }
        if rows.len() >= 24 {
            *truncated = true;
            return;
        }
        let mut text: String = row.chars().take(128).collect();
        if text.len() < row.len() {
            text.push('…');
            *truncated = true;
        }
        rows.push(text);
    };
    line(catalog(attrs, None));
    if let Some(caption) = attrs
        .get_str("image")
        .and_then(Value::as_mapping)
        .and_then(|image| image.get_str("caption"))
        .and_then(Value::as_str)
    {
        line(format!("Image: {caption}"));
    }
    let per_wire_catalog = ["pn", "mpn", "spn", "supplier", "manufacturer"]
        .into_iter()
        .any(|key| attrs.get_str(key).is_some_and(Value::is_sequence));
    if per_wire_catalog {
        for index in 0..wires.unwrap_or(0).min(25) {
            let details = catalog(attrs, Some(index));
            if !details.is_empty() {
                line(format!("Wire {}: {details}", index + 1));
            }
        }
    }
    if let Some(items) = attrs
        .get_str("additional_components")
        .and_then(Value::as_sequence)
    {
        for item in items.iter().filter_map(Value::as_mapping).take(25) {
            let title = ["type", "subtype"]
                .into_iter()
                .filter_map(|key| item.get_str(key).and_then(note_value))
                .collect::<Vec<_>>()
                .join(" — ");
            if title.is_empty() {
                continue;
            }
            let qty = item
                .get_str("qty")
                .and_then(note_value)
                .unwrap_or_else(|| "1".into());
            let quantity = match item.get_str("qty_multiplier").and_then(Value::as_str) {
                Some("populated") if populated.is_some() => {
                    format!("{qty} × {} populated pins", populated.unwrap_or_default())
                }
                Some("length") if wires.is_some() => format!("{qty} × cable length"),
                Some(multiplier) => format!("{qty} × {multiplier}"),
                None => qty,
            };
            line(format!("{title} ({quantity})"));
            line(catalog(item, None));
        }
    }
    rows
}

fn catalog(attrs: &Mapping, wire: Option<usize>) -> String {
    [
        ("pn", "P/N"),
        ("manufacturer", "Maker"),
        ("mpn", "MPN"),
        ("supplier", "Supplier"),
        ("spn", "SPN"),
    ]
    .into_iter()
    .filter_map(|(name, label)| {
        let value = attrs.get_str(name)?;
        let value = match wire {
            Some(index) => value.as_sequence()?.get(index)?,
            None => value,
        };
        note_value(value).map(|text| format!("{label} {text}"))
    })
    .collect::<Vec<_>>()
    .join(" · ")
}

fn note_value(value: &Value) -> Option<String> {
    if let Some(text) = value.as_str() {
        // Reuse visible text from WireViz's documented anchor markup. The
        // Graphviz table receives escaped text only and never the href.
        let label = text
            .strip_prefix("<a ")
            .and_then(|text| text.split_once('>')?.1.strip_suffix("</a>"));
        Some(label.unwrap_or(text).to_owned())
    } else {
        value.as_i64().map(|value| value.to_string()).or_else(|| {
            value
                .as_f64()
                .filter(|v| v.is_finite())
                .map(|v| v.to_string())
        })
    }
}

fn omissions(root: &Mapping, warnings: &mut Vec<String>) {
    let components = ["connectors", "cables"]
        .into_iter()
        .filter_map(|section| root.get_str(section).and_then(Value::as_mapping))
        .flat_map(Mapping::values)
        .filter_map(Value::as_mapping)
        .collect::<Vec<_>>();
    if components.iter().any(|attrs| {
        attrs.iter().any(|(key, _)| {
            key.as_str().is_some_and(|key| {
                (key.starts_with("show_") || key.starts_with("hide_"))
                    && ![
                        "show_name",
                        "show_pincount",
                        "hide_disconnected_pins",
                        "show_wirecount",
                        "show_wirenumbers",
                        "show_equiv",
                    ]
                    .contains(&key)
            })
        })
    }) {
        warnings.push("Unrecognized component visibility options are not applied".into());
    }
    if root.get_str("tweak").is_some() {
        warnings.push("Graphviz tweaks are not executed by the native harness preview".into());
    }
    if components
        .iter()
        .any(|attrs| attrs.get_str("image").is_some())
    {
        warnings
            .push("Linked component images require registered offline copies. Referenced paths are never opened.".into());
    }
}
