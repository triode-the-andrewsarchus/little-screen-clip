//! Project inventories come only from the selected manifest and its archive.
//! In particular, a listed external path never becomes a read request.
use super::*;
use crate::zip_content;
use serde_json::Value;

pub(super) fn project(ext: &str, data: &[u8], out: &mut Inventory) -> Result {
    if ext == "json" {
        return standard(data, out);
    }
    let mut archive = zip_content::archive(data)?;
    out.files = Some(
        archive
            .file_names()
            .flatten()
            .filter(|name| !name.ends_with('/'))
            .count(),
    );
    if ext == "pdsprj" {
        let count = |ext: &str| {
            archive
                .file_names()
                .flatten()
                .filter(|name| {
                    name.rsplit_once('.')
                        .is_some_and(|(_, e)| e.eq_ignore_ascii_case(ext))
                })
                .count()
        };
        out.boards = Some(count("lyt"));
        out.sheets = Some(count("dsn"));
        return Ok(());
    }
    if archive.file_names().flatten().any(|n| n == "project.json") {
        let data = zip_content::entry(&mut archive, "project.json", 2 << 20)?;
        let project: Value = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        let count = |k: &str| project[k].as_object().map(|map| map.len());
        out.title = project["config"]["title"]
            .as_str()
            .unwrap_or_default()
            .into();
        out.boards = count("pcbs");
        out.sheets = count("schematics");
        out.footprints = count("footprints");
        out.symbols = count("symbols");
    } else if let Ok(data) = crate::eda::foreign::standard_project(archive, 4 << 20) {
        standard(&data, out)?;
    }
    Ok(())
}

fn standard(data: &[u8], out: &mut Inventory) -> Result {
    let root: Value = serde_json::from_slice(data).map_err(|e| e.to_string())?;
    let header = root.get("head").unwrap_or(&root);
    out.version = header["editorVersion"].as_str().unwrap_or_default().into();
    out.title = root["title"].as_str().unwrap_or_default().into();
    if let Some(sheets) = root["schematics"].as_array() {
        out.sheets = Some(sheets.len());
        out.components = sheets
            .iter()
            .map(|sheet| count(&sheet["dataStr"], "LIB~"))
            .sum();
    } else {
        out.components = count(&root, "LIB~");
        if header["docType"] == "3" || header["docType"] == 3 {
            out.boards = Some(1);
            out.vias = count(&root, "VIA~");
        }
    }
    Ok(())
}

fn count(document: &Value, prefix: &str) -> Option<usize> {
    Some(
        document["shape"]
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| s.starts_with(prefix))
            .count(),
    )
}
