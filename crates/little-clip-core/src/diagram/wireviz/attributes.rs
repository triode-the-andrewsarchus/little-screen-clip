use super::*;

pub(super) fn read(root: &Mapping, preview: bool) -> Result<Harness, String> {
    let connector_definitions = components(root, "connectors")?;
    let cable_definitions = components(root, "cables")?;
    if connector_definitions.len() + cable_definitions.len() > MAX_COMPONENTS {
        return Err("WireViz exceeds the component budget".into());
    }
    let mut terminals = 0;
    let mut connectors = Vec::new();
    for (name, attributes) in connector_definitions {
        let connector = connector(name, attributes, preview)?;
        terminals += connector.pins.len();
        if terminals > MAX_TERMINALS {
            return Err("WireViz exceeds the terminal budget".into());
        }
        connectors.push(connector);
    }
    let mut cables = Vec::new();
    for (name, attributes) in cable_definitions {
        if connectors.iter().any(|connector| connector.name == name) {
            return Err(format!(
                "Designator {name:?} is both a connector and a cable"
            ));
        }
        let cable = cable(name, attributes)?;
        terminals += cable.wires.len();
        if terminals > MAX_TERMINALS {
            return Err("WireViz exceeds the terminal budget".into());
        }
        cables.push(cable);
    }
    if connectors.is_empty() && cables.is_empty() {
        return Err("WireViz needs connector or cable definitions".into());
    }
    let mut harness = Harness {
        connectors,
        cables,
        links: Vec::new(),
        loose_part_notes: Vec::new(),
        background: None,
        warnings: Vec::new(),
    };
    if harness.connectors.iter().any(|c| c.pins.len() < c.pincount) {
        harness.warnings.push("Only explicitly listed connector terminals are shown. Unlisted pin identities are not inferred.".into());
    }
    presentation::apply(root, &mut harness)?;
    Ok(harness)
}

pub(super) fn components<'a>(
    root: &'a Mapping,
    key: &str,
) -> Result<Vec<(&'a str, &'a Mapping)>, String> {
    let Some(value) = root.get_str(key) else {
        return Ok(Vec::new());
    };
    let map = mapping(value, key)?;
    if map.len() > MAX_COMPONENTS {
        return Err("WireViz exceeds the component budget".into());
    }
    map.iter()
        .map(|(name, attrs)| {
            let name = name
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or("Component designators must be nonempty strings")?;
            Ok((name, mapping(attrs, name)?))
        })
        .collect()
}

fn connector(name: &str, attrs: &Mapping, preview: bool) -> Result<Connector, String> {
    let simple = match text(attrs, "style")?.as_deref() {
        None => false,
        Some("simple") => true,
        Some(style) => return Err(format!("Unsupported connector style {style:?}")),
    };
    let (pincount, pins) = connector_pins(name, attrs, simple, preview)?;
    Ok(Connector {
        name: name.to_owned(),
        housing_color: text(attrs, "color")?,
        description: text(attrs, "type")?,
        subtype: attrs
            .get_str("subtype")
            .and_then(Value::as_str)
            .map(str::to_owned),
        notes: text(attrs, "notes")?,
        part_notes: Vec::new(),
        image: None,
        pincount,
        pins,
        simple,
        show_name: presentation::flag(attrs, "show_name", !simple && !name.starts_with("__"))?,
        show_pincount: presentation::flag(attrs, "show_pincount", !simple)?,
        hide_disconnected_pins: presentation::flag(attrs, "hide_disconnected_pins", false)?,
        background: presentation::color(attrs, "bgcolor")?,
        title_background: presentation::color(attrs, "bgcolor_title")?,
        used: false,
    })
}

fn connector_pins(
    name: &str,
    attrs: &Mapping,
    simple: bool,
    preview: bool,
) -> Result<(usize, Vec<Pin>), String> {
    let ids = list(attrs, "pins")?;
    let labels = list(attrs, "pinlabels")?;
    let colors = list(attrs, "pincolors")?;
    let inferred = ids
        .len()
        .max(labels.len())
        .max(colors.len())
        .max(usize::from(simple));
    let count = count(attrs, "pincount", inferred)?;
    let represented = if preview && !ids.is_empty() {
        ids.len().min(count)
    } else {
        count
    };
    if (!ids.is_empty() && ids.len() != represented)
        || labels.len() > represented
        || (simple && count != 1)
    {
        return Err(format!("Inconsistent pin count on {name}"));
    }
    if colors.len() > represented {
        return Err(format!("Too many pin colors on {name}"));
    }
    Ok((
        count,
        numbered_pins(name, ids, labels, colors, represented)?,
    ))
}

fn numbered_pins(
    name: &str,
    ids: &[Value],
    labels: &[Value],
    colors: &[Value],
    count: usize,
) -> Result<Vec<Pin>, String> {
    let mut pins = Vec::with_capacity(count);
    let mut identities = HashSet::new();
    for index in 0..count {
        let id = match ids.get(index) {
            Some(id) => PinId::read(id)?,
            None => PinId::Number((index + 1) as i64),
        };
        if !identities.insert(id.clone()) {
            return Err(format!("Duplicate pin identity {id:?} on {name}"));
        }
        pins.push(Pin {
            id,
            label: optional_text(labels.get(index), "pin label")?,
            color: optional_color(colors.get(index), "pin color")?,
        });
    }
    Ok(pins)
}

fn cable(name: &str, attrs: &Mapping) -> Result<Cable, String> {
    let bundle = match text(attrs, "category")?.as_deref() {
        None | Some("cable") => false,
        Some("bundle") => true,
        Some(category) => return Err(format!("Unsupported cable category {category:?}")),
    };
    Ok(Cable {
        name: name.to_owned(),
        jacket_color: text(attrs, "color")?,
        description: text(attrs, "type")?,
        dimensions: presentation::dimensions(attrs),
        notes: text(attrs, "notes")?,
        part_notes: Vec::new(),
        image: None,
        wires: cable_wires(name, attrs)?,
        shield: shield(attrs)?,
        bundle,
        show_name: presentation::flag(attrs, "show_name", !name.starts_with("__"))?,
        show_wirecount: presentation::flag(attrs, "show_wirecount", true)?,
        show_wirenumbers: presentation::flag(attrs, "show_wirenumbers", !bundle)?,
        background: presentation::color(attrs, "bgcolor")?,
        title_background: presentation::color(attrs, "bgcolor_title")?,
        used: false,
    })
}

fn cable_wires(name: &str, attrs: &Mapping) -> Result<Vec<Wire>, String> {
    let explicit = list(attrs, "colors")?;
    let count = count(attrs, "wirecount", explicit.len())?;
    let generated;
    let colors = if explicit.is_empty() {
        generated = match text(attrs, "color_code")? {
            Some(code) => colors::palette(&code, count)?
                .into_iter()
                .map(Value::from)
                .collect::<Vec<_>>(),
            None => Vec::new(),
        };
        generated.as_slice()
    } else {
        explicit
    };
    let labels = list(attrs, "wirelabels")?;
    if labels.len() > count {
        return Err(format!("Too many wire labels on {name}"));
    }
    let mut wires = Vec::with_capacity(count);
    for index in 0..count {
        let color = if colors.is_empty() {
            None
        } else {
            colors.get(index % colors.len())
        };
        wires.push(Wire {
            label: optional_text(labels.get(index), "wire label")?,
            color: optional_color(color, "wire color")?,
        });
    }
    Ok(wires)
}

fn shield(attrs: &Mapping) -> Result<Option<String>, String> {
    match attrs.get_str("shield") {
        None | Some(Value::Bool(false)) => Ok(None),
        Some(Value::Bool(true)) => Ok(Some("BK".into())),
        Some(value) => optional_color(Some(value), "Cable shield"),
    }
}

fn optional_color(value: Option<&Value>, context: &str) -> Result<Option<String>, String> {
    let color = optional_text(value, context)?;
    if let Some(color) = &color {
        colors::bands(color)?;
    }
    Ok(color)
}

fn list<'a>(attrs: &'a Mapping, key: &str) -> Result<&'a [Value], String> {
    attrs
        .get_str(key)
        .map_or(Ok(&[]), |value| sequence(value, key))
}

fn text(attrs: &Mapping, key: &str) -> Result<Option<String>, String> {
    optional_text(attrs.get_str(key), key)
}

fn optional_text(value: Option<&Value>, context: &str) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_str()
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| format!("{context} must be text; quote numeric or boolean-like labels")),
    }
}

fn count(attrs: &Mapping, key: &str, inferred: usize) -> Result<usize, String> {
    let count = match attrs.get_str(key) {
        None => inferred,
        Some(value) => value
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("{key} must be a positive integer"))?,
    };
    if count == 0 || count > MAX_PINS {
        return Err(format!("{key} must be between 1 and {MAX_PINS}"));
    }
    Ok(count)
}
