//! Counts are for one complete document. Validation accepts only known,
//! bundled meta-schemas. Never resolve a URI supplied by a file.
use super::{Field, Summary};
use little_clip_core::markdown_metadata::{self, Format};
use serde_json::Value;

pub(super) fn inspect(text: &str, lang: &str, validate: bool, out: &mut Summary) {
    let format = match lang {
        "md" => return front(text, out),
        "xml" => return xml(text, validate, out),
        "json" => Format::Json,
        "yaml" => Format::Yaml,
        "toml" => Format::Toml,
        _ => return,
    };
    let Ok(value) = markdown_metadata::decode_value(text, format) else {
        return;
    };
    let root = match &value {
        Value::Array(_) => "Array",
        Value::Object(_) => "Object",
        Value::Number(_) => "Number",
        Value::String(_) => "String",
        Value::Bool(_) => "Boolean",
        Value::Null => "Null",
    };
    let mut pending = vec![(&value, 1usize)];
    let (mut nodes, mut keys, mut depth) = (0usize, 0usize, 0usize);
    while let Some((entry, d)) = pending.pop() {
        nodes += 1;
        depth = depth.max(d);
        match entry {
            Value::Object(map) => {
                keys += map.len();
                pending.extend(map.values().map(|child| (child, d + 1)));
            }
            Value::Array(list) => pending.extend(list.iter().map(|child| (child, d + 1))),
            _ => {}
        }
    }
    out.text(Field::StructRoot, root);
    out.number(Field::Nodes, nodes);
    out.number(Field::StructDepth, depth);
    out.number(Field::StructKeys, keys);
    let uri = value["$schema"].as_str().unwrap_or("");
    out.text(Field::SchemaUri, uri);
    if validate {
        let result = if depth <= 24 {
            validate_schema(uri, &value)
        } else {
            None
        };
        out.text(
            Field::SchemaCheck,
            match result {
                Some(true) => "Valid",
                Some(false) => "Invalid",
                None => "Unvalidated",
            },
        );
    }
}

fn validate_schema(uri: &str, value: &Value) -> Option<bool> {
    use jsonschema::{draft4, draft6, draft7, draft201909, draft202012};
    let path = uri
        .strip_prefix("https://")
        .or_else(|| uri.strip_prefix("http://"))?
        .strip_prefix("json-schema.org/")?;
    Some(match path.strip_suffix('#').unwrap_or(path) {
        "draft-04/schema" => draft4::meta::is_valid(value),
        "draft-06/schema" => draft6::meta::is_valid(value),
        "draft-07/schema" => draft7::meta::is_valid(value),
        "draft/2019-09/schema" => draft201909::meta::is_valid(value),
        "draft/2020-12/schema" => draft202012::meta::is_valid(value),
        _ => return None,
    })
}

fn front(text: &str, out: &mut Summary) {
    let Some(header) = markdown_metadata::parse(text) else {
        out.text(Field::FrontMatter, "None");
        out.number(Field::FrontKeys, 0);
        return;
    };
    out.text(Field::FrontMatter, header.format.name());
    if let Ok(Value::Object(fields)) = header.value {
        out.number(Field::FrontKeys, fields.len());
    }
}

fn xml(text: &str, validate: bool, out: &mut Summary) {
    if text.len() > 1 << 20 {
        return;
    }
    let options = roxmltree::ParsingOptions {
        nodes_limit: 65536,
        ..Default::default()
    };
    let Ok(doc) = roxmltree::Document::parse_with_options(text, options) else {
        return;
    };
    let root = doc.root_element();
    out.text(Field::StructRoot, root.tag_name().name());
    if let Some(namespace) = root.tag_name().namespace() {
        out.text(Field::SchemaUri, namespace);
    }
    let mut pending = vec![(root, 1usize)];
    let (mut count, mut depth) = (0usize, 0usize);
    while let Some((node, d)) = pending.pop() {
        count += 1;
        depth = depth.max(d);
        pending.extend(
            node.children()
                .filter(|n| n.is_element())
                .map(|n| (n, d + 1)),
        );
    }
    out.number(Field::Nodes, count);
    out.number(Field::StructDepth, depth);
    if validate {
        out.text(Field::SchemaCheck, "Unvalidated");
    }
}
