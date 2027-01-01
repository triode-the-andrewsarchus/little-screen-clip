use super::{Color, Drawing, Element, Package, Resources, Result};
use serde_json::Value;

fn json(source: &mut Package, path: &str) -> Result<Value> {
    let data = source.read(path)?;
    // Bound structural expansion as well as encoded size and serde's nesting
    // limit. A flat array of tiny values can otherwise dominate peak memory.
    if data
        .iter()
        .filter(|&&b| matches!(b, b'{' | b'[' | b','))
        .take(500_001)
        .count()
        > 500_000
    {
        return Err("Sketch metadata too complex".into());
    }
    serde_json::from_slice(&data).map_err(|e| e.to_string())
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn rgb(value: &Value) -> Option<Color> {
    let channel = |key: &str| {
        value[key]
            .as_f64()
            .map(|f| (f * 255.).round_ties_even() as u8)
    };
    Some([channel("red")?, channel("green")?, channel("blue")?])
}

fn swatches(resources: &mut Resources, document: &Value) {
    for c in items(&document["swatches"]["objects"]) {
        if let (Some(name), Some(color)) = (c["name"].as_str(), rgb(&c["value"])) {
            resources.swatches.insert(name.into(), color);
        }
    }
    for (i, c) in items(&document["assets"]["colors"]).iter().enumerate() {
        if let Some(color) = rgb(c) {
            resources.swatches.insert(format!("Color {}", i + 1), color);
        }
    }
}

pub(super) fn read(source: &mut Package, resources: &mut Resources) -> Result<Drawing> {
    let mut doc = Drawing::new("Sketch");
    let meta = json(source, "meta.json")?;
    resources.fonts.extend(
        items(&meta["fonts"])
            .iter()
            .filter_map(Value::as_str)
            .map(String::from),
    );
    let document = json(source, "document.json")?;
    swatches(resources, &document);
    let pages = page_refs(source, &document)?;
    for path in &pages {
        page(source, &mut doc, resources, path)?;
    }
    let preview = "previews/preview.png";
    if source.keys.contains(preview) {
        doc.preview(0, &source.read(preview)?);
    }
    let count = doc
        .report
        .rows
        .iter()
        .filter(|r| r.value.split(" · ").next() == Some("artboard"))
        .count();
    doc.report.summary = format!(
        "{} pages · {count} artboards · {} fonts · {} colors",
        pages.len(),
        resources.fonts.len(),
        resources.swatches.len()
    );
    Ok(doc)
}

fn page_refs(source: &Package, document: &Value) -> Result<Vec<String>> {
    let mut pages = Vec::new();
    for page in items(&document["pages"]) {
        let path = page["_ref"]
            .as_str()
            .ok_or("Sketch page reference missing")?;
        pages.push(format!(
            "{}.json",
            path.strip_suffix(".json").unwrap_or(path)
        ));
    }
    if pages.is_empty() {
        pages.extend(
            source
                .keys
                .iter()
                .filter(|s| s.starts_with("pages/") && s.ends_with(".json"))
                .cloned(),
        );
    }
    if pages.len() > 256 {
        return Err("Too many Sketch pages".into());
    }
    Ok(pages)
}

fn page(
    source: &mut Package,
    doc: &mut Drawing,
    resources: &mut Resources,
    path: &str,
) -> Result<()> {
    let page = json(source, path)?;
    let name = page["name"].as_str().unwrap_or(path);
    let sheet = doc.page(name)?;
    let label = doc.art.sheets[sheet].clone();
    doc.row(&label, "Page", path, Some(sheet));
    for item in items(&page["layers"]) {
        if !layer(doc, resources, item, sheet, [0., 0.], &label) {
            break;
        }
        if item["_class"] != "artboard" {
            continue;
        }
        let Some(id) = item["do_objectID"].as_str() else {
            continue;
        };
        for prefix in ["previews", "artboards"] {
            let key = format!("{prefix}/{id}.png");
            if source.keys.contains(&key) {
                let title = item["name"].as_str().unwrap_or("Artboard");
                let art = doc.page(title)?;
                doc.row(title, "Saved artboard", &key, Some(art));
                doc.preview(art, &source.read(&key)?);
                break;
            }
        }
    }
    Ok(())
}

fn layer(
    doc: &mut Drawing,
    resources: &mut Resources,
    item: &Value,
    sheet: usize,
    origin: [f32; 2],
    path: &str,
) -> bool {
    let [dx, dy, w, h] =
        ["x", "y", "width", "height"].map(|k| item["frame"][k].as_f64().unwrap_or_default() as f32);
    let [x, y] = [origin[0] + dx, origin[1] + dy];
    let name = item["name"].as_str().unwrap_or("Layer");
    let mut kind = item["_class"].as_str().unwrap_or("Layer").to_owned();
    let style = &item["style"];
    if let Some(font) = font_name(style) {
        resources.fonts.insert(font.into());
    }
    let path = format!("{path} / {name}");
    let mut detail = format!("{path}\n{x}, {y} · {w} × {h}");
    if kind == "text"
        && let Some(text) = item["attributedString"]["string"].as_str()
    {
        detail.push('\n');
        detail.push_str(text);
    }
    if item["isVisible"] == false {
        kind.push_str(" · hidden");
    }
    let color = items(&style["fills"])
        .iter()
        .filter(|f| f["isEnabled"] != false)
        .find_map(|f| rgb(&f["color"]));
    let elem = Element {
        sheet: Some(sheet),
        bounds: Some([x, y, w, h]),
        color,
    };
    if !doc.element(name, kind, detail, elem) {
        return false;
    }
    let path = &path[path.ceil_char_boundary(path.len().saturating_sub(512))..];
    items(&item["layers"])
        .iter()
        .all(|child| layer(doc, resources, child, sheet, [x, y], path))
}

fn font_name(style: &Value) -> Option<&str> {
    style
        .pointer("/textStyle/encodedAttributes/MSAttributedStringFontAttribute/attributes/name")
        .and_then(Value::as_str)
}

pub(super) fn info(source: &mut Package) -> Result<super::LayoutInfo> {
    let document = json(source, "document.json")?;
    let pages = page_refs(source, &document)?;
    let (mut artboards, mut paths, mut objects) = (0, 0, 0);
    let mut symbols = 0;
    let mut fonts = std::collections::BTreeSet::<String>::new();
    for path in &pages {
        let page = json(source, path)?;
        let mut stack = items(&page["layers"]).iter().collect::<Vec<_>>();
        while let Some(layer) = stack.pop() {
            objects += 1;
            match layer["_class"].as_str() {
                Some("artboard") => artboards += 1,
                Some("symbolMaster") => symbols += 1,
                Some("shapePath") => paths += 1,
                _ => {}
            }
            if let Some(font) = font_name(&layer["style"]) {
                fonts.insert(font.into());
            }
            stack.extend(items(&layer["layers"]));
        }
    }
    let meta = json(source, "meta.json").ok();
    if let Some(meta) = &meta {
        fonts.extend(
            items(&meta["fonts"])
                .iter()
                .filter_map(Value::as_str)
                .map(String::from),
        );
    }
    Ok(super::LayoutInfo {
        fonts: (meta.is_some() || !fonts.is_empty()).then_some(fonts.len()),
        components: Some(symbols),
        styles: Some(
            items(&document["layerStyles"]["objects"]).len()
                + items(&document["layerTextStyles"]["objects"]).len(),
        ),
        swatches: Some(
            items(&document["swatches"]["objects"]).len()
                + items(&document["assets"]["colors"]).len(),
        ),
        pages: Some(pages.len()),
        artboards: Some(artboards),
        paths: Some(paths),
        objects: Some(objects),
        ..Default::default()
    })
}
