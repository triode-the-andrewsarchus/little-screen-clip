//! Workbook properties from the directory and first visible worksheet.
//! Never allocate a rectangular range from file-controlled coordinates.
use super::{check_cancelled, delimited_rows, detect_delimiter};
use crate::{file_source::read_held_snapshot, zip_content};
use roxmltree::{Document, Node};
use std::{fs::File, sync::atomic::AtomicBool};
mod binary;

#[derive(Default, Debug, PartialEq)]
pub struct Inventory {
    pub sheets: usize,
    pub rows: Option<usize>,
    pub columns: Option<usize>,
    pub formulas: Option<usize>,
}

/// Inspect an admitted workbook. Missing or oversized worksheet streams don't
/// prevent sorting by sheet count. Text records include any header row.
pub fn inventory(file: &mut File, ext: &str, cancel: &AtomicBool) -> Option<Inventory> {
    check_cancelled(cancel).ok()?;
    if matches!(ext, "csv" | "tsv") {
        let (bytes, _) = read_held_snapshot(file, 4 << 20).ok()?;
        return delimited(std::str::from_utf8(&bytes).ok()?, ext == "tsv", cancel);
    }
    if ext == "xls" {
        let (bytes, _) = read_held_snapshot(file, 8 << 20).ok()?;
        if !bytes.starts_with(b"PK") {
            return binary::legacy(&bytes);
        }
    }
    let mut zip = zip_content::archive_file(file.try_clone().ok()?, 512 << 20).ok()?;
    if matches!(ext, "ods" | "ots") {
        let data = zip_content::entry(&mut zip, "content.xml", 4 << 20).ok()?;
        return opendocument(&xml(&data)?, cancel);
    }
    excel_package(zip, ext == "xlsb", cancel)
}
fn excel_package(
    mut zip: zip::ZipArchive<File>,
    binary: bool,
    cancel: &AtomicBool,
) -> Option<Inventory> {
    let path = if binary {
        "xl/workbook.bin"
    } else {
        "xl/workbook.xml"
    };
    let bytes = zip_content::entry(&mut zip, path, 1 << 20).ok()?;
    let (sheets, id) = if binary {
        binary::directory(&bytes)?
    } else {
        directory(&xml(&bytes)?)
    };
    let mut out = Inventory {
        sheets,
        ..Inventory::default()
    };
    if let Some(data) = id.and_then(|id| worksheet_data(&mut zip, binary, &id)) {
        check_cancelled(cancel).ok()?;
        if binary {
            binary::counts(&data, true, &mut out);
        } else if let Some(doc) = xml(&data) {
            excel(&doc, &mut out)
        }
    }
    Some(out)
}

fn worksheet_data(zip: &mut zip::ZipArchive<File>, binary: bool, id: &str) -> Option<Vec<u8>> {
    let rels = if binary {
        "xl/_rels/workbook.bin.rels"
    } else {
        "xl/_rels/workbook.xml.rels"
    };
    let data = zip_content::entry(zip, rels, 512 << 10).ok()?;
    let path = worksheet(&xml(&data)?, id)?;
    zip_content::entry(zip, &path, 4 << 20).ok()
}

fn delimited(text: &str, tsv: bool, cancel: &AtomicBool) -> Option<Inventory> {
    let delimiter = if tsv { '\t' } else { detect_delimiter(text) };
    let (mut rows, mut columns) = (0, 0);
    for record in delimited_rows(text, delimiter) {
        check_cancelled(cancel).ok()?;
        columns = columns.max(record.ok()?.len());
        rows += 1;
    }
    Some(Inventory {
        sheets: 1,
        rows: Some(rows),
        columns: Some(columns),
        formulas: None,
    })
}

fn xml(data: &[u8]) -> Option<Document<'_>> {
    Document::parse_with_options(
        std::str::from_utf8(data).ok()?,
        roxmltree::ParsingOptions {
            nodes_limit: 200_000,
            ..Default::default()
        },
    )
    .ok()
}
fn attr<'a>(node: Node<'a, '_>, key: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == key)
        .map(|a| a.value())
}
fn directory(doc: &Document<'_>) -> (usize, Option<String>) {
    let mut sheets = doc.descendants().filter(|n| n.has_tag_name("sheet"));
    (
        sheets.clone().count(),
        sheets
            .find(|n| matches!(n.attribute("state"), None | Some("visible")))
            .and_then(|n| attr(n, "id"))
            .map(str::to_owned),
    )
}
fn worksheet(doc: &Document<'_>, id: &str) -> Option<String> {
    let node = doc.descendants().find(|n| {
        n.has_tag_name("Relationship")
            && n.attribute("Id") == Some(id)
            && n.attribute("TargetMode") != Some("External")
    })?;
    let path = node.attribute("Target")?;
    let path = path.strip_prefix("/xl/").unwrap_or(path);
    path.starts_with("worksheets/")
        .then(|| format!("xl/{path}"))
}

fn address(s: &str) -> Option<(usize, usize)> {
    let i = s.find(|c: char| c.is_ascii_digit())?;
    let col = s[..i].bytes().try_fold(0usize, |n, c| {
        if c.is_ascii_uppercase() {
            n.checked_mul(26)?.checked_add((c - b'A' + 1) as usize)
        } else {
            None
        }
    })?;
    let row = s[i..].parse::<usize>().ok()?;
    (row > 0 && row <= 1_048_576 && col > 0 && col <= 16_384).then_some((row, col))
}
fn excel(doc: &Document<'_>, out: &mut Inventory) {
    let mut formulas = 0;
    let (mut last, mut first) = ((0, 0), (usize::MAX, usize::MAX));
    for cell in doc.descendants().filter(|n| n.has_tag_name("c")) {
        formulas += usize::from(cell.children().any(|n| n.has_tag_name("f")));
        if let Some((row, col)) = cell.attribute("r").and_then(address) {
            first = (first.0.min(row), first.1.min(col));
            last = (last.0.max(row), last.1.max(col));
        }
    }
    out.rows = last.0.checked_sub(first.0).map(|n| n + 1);
    out.columns = last.1.checked_sub(first.1).map(|n| n + 1);
    out.formulas = Some(formulas);
}

fn repeat(node: Node<'_, '_>, name: &str) -> usize {
    attr(node, name)
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 1_048_576)
}

fn opendocument(doc: &Document<'_>, cancel: &AtomicBool) -> Option<Inventory> {
    let mut tables = doc.descendants().filter(|node| {
        node.has_tag_name("table") && node.parent().is_some_and(|p| p.has_tag_name("spreadsheet"))
    });
    let mut out = Inventory {
        sheets: tables.clone().count(),
        ..Inventory::default()
    };
    let Some(sheet) = tables.find(|n| attr(*n, "display") != Some("false")) else {
        return Some(out);
    };
    let (mut rows, mut columns, mut formulas, mut y) = (0, 0, 0usize, 0usize);
    for row in sheet.descendants().filter(|n| n.has_tag_name("table-row")) {
        check_cancelled(cancel).ok()?;
        let height = repeat(row, "number-rows-repeated");
        y = y.checked_add(height)?.min(1_048_576);
        let mut x = 0;
        for cell in row
            .children()
            .filter(|n| n.has_tag_name("table-cell") || n.has_tag_name("covered-table-cell"))
        {
            let width = repeat(cell, "number-columns-repeated").min(16_384);
            x = (x + width).min(16_384);
            let formula = attr(cell, "formula").is_some();
            if formula {
                formulas = formulas.checked_add(height.checked_mul(width)?)?
            }
            if formula
                || attr(cell, "value-type").is_some()
                || cell.children().any(|n| n.has_tag_name("p"))
            {
                columns = columns.max(x);
                rows = y;
            }
        }
    }
    out.rows = Some(rows);
    out.columns = Some(columns);
    out.formulas = Some(formulas);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sparse_excel_and_repeated_opendocument_do_not_allocate_cells() {
        let mut out = Inventory::default();
        excel(
            &xml(br#"<worksheet><row><c r="A1"/><c r="XFD1048576"><f>1</f></c></row></worksheet>"#)
                .unwrap(),
            &mut out,
        );
        assert_eq!(
            (out.rows, out.columns, out.formulas),
            (Some(1048576), Some(16384), Some(1))
        );
        let ods=xml(br#"<spreadsheet><table display="false"/><table><table-row number-rows-repeated="50"><table-cell formula="of:=1" number-columns-repeated="4"/><table-cell number-columns-repeated="700"/></table-row></table></spreadsheet>"#).unwrap();
        assert_eq!(
            opendocument(&ods, &false.into()).unwrap(),
            Inventory {
                sheets: 2,
                rows: Some(50),
                columns: Some(4),
                formulas: Some(200)
            }
        );
    }
}
