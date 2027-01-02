use super::{Contents, Package, Result};
use std::sync::LazyLock;

type Element<'a> = roxmltree::Node<'a, 'a>;

pub(super) fn read(data: &mut Contents, package: &mut Package) -> Result<Vec<String>> {
    let bytes = data.member("AppxManifest.xml")?;
    let text = super::xml_text(&bytes)?;
    if text.contains("<!DOCTYPE") {
        return Err("Windows manifest document types are unsupported".into());
    }
    let document = crate::xml(text.as_bytes())?;
    let root = document.root_element();
    let name = root.tag_name();
    if name.name() != "Package"
        || !matches!(
            name.namespace(),
            Some(
                "http://schemas.microsoft.com/appx/2010/manifest"
                    | "http://schemas.microsoft.com/appx/manifest/foundation/windows10"
            )
        )
    {
        return Err("Unrecognized Windows package manifest".into());
    }
    identity(root, package)?;
    let signed = data.names.contains_key("AppxSignature.p7x");
    package.field(
        "Signature file",
        if signed {
            "Present · unverified"
        } else {
            "Not listed"
        },
    );
    let mut logos = applications(root, package);
    requirements(root, package);
    if let Some(logo) = children(root, "Properties")
        .flat_map(|node| children(node, "Logo"))
        .find_map(|node| node.text())
    {
        logos.push(logo);
    }
    Ok(logo_candidates(data, logos))
}

fn applications<'a>(root: Element<'a>, package: &mut Package) -> Vec<&'a str> {
    let mut logos = Vec::new();
    for app in children(root, "Applications").flat_map(|node| children(node, "Application")) {
        package.field("Application", app.attribute("Id").unwrap_or_default());
        package.field(
            "Executable",
            app.attribute("Executable").unwrap_or_default(),
        );
        package.field(
            "Entry point",
            app.attribute("EntryPoint")
                .or_else(|| app.attribute("StartPage"))
                .unwrap_or_default(),
        );
        for visual in children(app, "VisualElements") {
            for attr in ["Square150x150Logo", "Logo", "Square44x44Logo", "SmallLogo"] {
                if logos.len() < 24
                    && let Some(logo) = visual.attribute(attr)
                {
                    logos.push(logo);
                }
            }
        }
    }
    logos
}

fn children<'a>(node: Element<'a>, name: &'static str) -> impl Iterator<Item = Element<'a>> {
    node.children()
        .filter(move |n| n.is_element() && n.tag_name().name() == name)
}

fn identity(root: Element<'_>, package: &mut Package) -> Result<()> {
    let direct = |node: &Element<'_>| node.tag_name().namespace() == root.tag_name().namespace();
    let mut identities = children(root, "Identity").filter(direct);
    let identity = identities
        .next()
        .ok_or("Missing Windows package identity")?;
    if identities.next().is_some()
        || ["Name", "Version", "Publisher"]
            .iter()
            .any(|key| identity.attribute(*key).is_none_or(str::is_empty))
    {
        return Err("Ambiguous or incomplete Windows package identity".into());
    }
    let properties = children(root, "Properties").find(direct);
    let property = |name| {
        properties
            .and_then(|p| children(p, name).next()?.text())
            .unwrap_or_default()
            .trim()
    };
    let display = property("DisplayName");
    let name = identity.attribute("Name").unwrap_or_default();
    if display.is_empty() || display.to_ascii_lowercase().starts_with("ms-resource:") {
        package.field("Name", name);
        package.field("Display resource", display);
    } else {
        package.field("Name", display);
        package.field("Identity", name);
    }
    package.field("Version", identity.attribute("Version").unwrap_or_default());
    package.field(
        "Architecture",
        identity
            .attribute("ProcessorArchitecture")
            .unwrap_or("neutral"),
    );
    package.field(
        "Publisher",
        identity.attribute("Publisher").unwrap_or_default(),
    );
    package.field(
        "Resource ID",
        identity.attribute("ResourceId").unwrap_or_default(),
    );
    for (key, label) in [
        ("PublisherDisplayName", "Publisher label"),
        ("Description", "Description"),
        ("Framework", "Framework"),
        ("ResourcePackage", "Resource package"),
    ] {
        package.field(label, property(key));
    }
    Ok(())
}

fn requirements(root: Element<'_>, package: &mut Package) {
    for node in children(root, "Prerequisites").flat_map(|n| children(n, "OSMinVersion")) {
        package.field("Minimum OS", node.text().unwrap_or_default());
    }
    for child in children(root, "Dependencies")
        .flat_map(|node| node.children().filter(roxmltree::Node::is_element))
    {
        let label = match child.tag_name().name() {
            "PackageDependency" => "Depends",
            "TargetDeviceFamily" => {
                package.field(
                    "Minimum OS",
                    child.attribute("MinVersion").unwrap_or_default(),
                );
                "Device family"
            }
            other => other,
        };
        let mut fields = vec![child.attribute("Name").unwrap_or_default().to_owned()];
        for (key, title) in [
            ("MinVersion", "minimum"),
            ("MaxVersionTested", "tested through"),
            ("ProcessorArchitecture", "architecture"),
            ("Publisher", "publisher"),
        ] {
            if let Some(value) = child.attribute(key) {
                fields.push(format!("{title} {value}"));
            }
        }
        package.field(label, &fields.join(" · "));
    }
    for child in children(root, "Capabilities")
        .flat_map(|node| node.children().filter(roxmltree::Node::is_element))
    {
        let name = child.tag_name();
        let label = if name
            .namespace()
            .is_some_and(|ns| ns.split('/').any(|part| part == "restrictedcapabilities"))
        {
            "Restricted capability"
        } else {
            match name.name() {
                "DeviceCapability" => "Device capability",
                "CustomCapability" => "Custom capability",
                other => other,
            }
        };
        package.field(label, child.attribute("Name").unwrap_or_default());
    }
    for resource in children(root, "Resources").flat_map(|node| children(node, "Resource")) {
        package.field(
            "Language",
            resource.attribute("Language").unwrap_or_default(),
        );
    }
}

// Match the complete asset path. Prefer the exact file over a qualified
// variant and never substitute an unrelated application's logo.
fn logo_candidates(data: &Contents, logos: Vec<&str>) -> Vec<String> {
    static QUALIFIER: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\.(?:scale|targetsize)-[0-9]+(?:_[^/]*)?\.png$").unwrap()
    });
    let paths: Vec<_> = logos
        .into_iter()
        .take(24)
        .map(|s| s.replace('\\', "/").trim_start_matches('/').to_lowercase())
        .collect();
    let mut candidates = Vec::new();
    for name in data.names.keys() {
        let path = name.to_lowercase();
        if !path.ends_with(".png") {
            continue;
        }
        let base = QUALIFIER.replace(&path, ".png");
        if let Some(index) = paths.iter().position(|logo| *logo == path || *logo == base) {
            candidates.push((index, paths[index] != path, name));
        }
    }
    candidates.sort_unstable();
    candidates
        .into_iter()
        .take(12)
        .map(|(_, _, name)| name.clone())
        .collect()
}
