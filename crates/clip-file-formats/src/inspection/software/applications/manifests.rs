use super::{Contents, Package, Result};
use serde_json::Value;

pub(super) fn java(data: &mut Contents, package: &mut Package, ext: &str) -> Result<Vec<String>> {
    let manifest = "META-INF/MANIFEST.MF";
    if data.names.contains_key(manifest) {
        // Continuation lines can split a multi-byte UTF-8 character.
        let bytes = data.member(manifest)?;
        let mut line = Vec::new();
        for part in bytes.split(|&b| b == b'\n').chain([&[][..]]) {
            let part = part.strip_suffix(b"\r").unwrap_or(part);
            if let Some(rest) = part.strip_prefix(b" ") {
                line.extend_from_slice(rest);
                continue;
            }
            if let Some((key, value)) = String::from_utf8_lossy(&line).split_once(": ") {
                package.field(
                    if key.eq_ignore_ascii_case("Implementation-Title") {
                        "Name"
                    } else {
                        key
                    },
                    value,
                );
            }
            if part.is_empty() {
                break;
            }
            line.clear();
            line.extend_from_slice(part);
        }
    }
    if package.fields.is_empty() {
        package.field("Container", &ext.to_ascii_uppercase());
    }
    let mut icons = Vec::new();
    for name in data.names.keys() {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".jar") || lower.ends_with(".war") || lower.ends_with(".rar") {
            package.field("Bundled dependency", name);
        }
        if matches!(lower.rsplit('/').next(), Some("icon.png" | "logo.png")) {
            icons.push(name.clone());
        }
    }
    Ok(icons)
}

fn json(data: &mut Contents, name: &str) -> Result<Value> {
    serde_json::from_slice(&data.member(name)?).map_err(|e| e.to_string())
}

pub(super) fn extension(data: &mut Contents, package: &mut Package) -> Result<Vec<String>> {
    let manifest = json(data, "manifest.json")?;
    if manifest["manifest_version"].as_u64().unwrap_or_default() == 0 {
        return Err("Missing extension manifest".into());
    }
    if let Some(minimum) = ["browser_specific_settings", "applications"]
        .into_iter()
        .find_map(|key| manifest[key]["gecko"]["strict_min_version"].as_str())
    {
        package.field("Minimum Firefox", minimum);
    }
    let locale = manifest["default_locale"].as_str().unwrap_or("en");
    let path = format!("_locales/{locale}/messages.json");
    let messages = if data.names.contains_key(&path) {
        json(data, &path)?
    } else {
        Value::Null
    };
    for (key, label) in [
        ("name", "Name"),
        ("version", "Version"),
        ("description", "Description"),
        ("manifest_version", "Manifest_version"),
        ("author", "Author"),
        ("license", "License"),
        ("minimum_chrome_version", "Minimum Chrome"),
        ("homepage_url", "Homepage_url"),
    ] {
        if let Some(value) = manifest.get(key) {
            let text = value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string());
            let translation = text
                .strip_prefix("__MSG_")
                .and_then(|s| s.strip_suffix("__"))
                .and_then(|name| messages[name]["message"].as_str());
            package.field(label, translation.unwrap_or(&text));
        }
    }
    for key in [
        "permissions",
        "optional_permissions",
        "host_permissions",
        "optional_host_permissions",
    ] {
        for item in manifest[key].as_array().into_iter().flatten() {
            if let Some(name) = item.as_str() {
                package.field(key, name);
            } else if item.is_object() {
                package.field(key, &item.to_string());
            }
        }
    }
    for script in manifest["content_scripts"].as_array().into_iter().flatten() {
        for item in script["matches"].as_array().into_iter().flatten() {
            package.field("Injects into", item.as_str().unwrap_or_default());
        }
    }
    Ok(icons(&manifest["icons"]))
}

fn icons(value: &Value) -> Vec<String> {
    if let Some(icon) = value.as_str() {
        return vec![icon.into()];
    }
    let mut icons: Vec<_> = value
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(size, path)| Some((size.parse::<u32>().unwrap_or_default(), path.as_str()?)))
        .collect();
    icons.sort_by_key(|&(size, _)| std::cmp::Reverse(size));
    icons.into_iter().take(12).map(|(_, s)| s.into()).collect()
}
