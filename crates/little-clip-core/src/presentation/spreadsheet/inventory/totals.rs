//! Sum only worksheets referenced by the workbook. Don't inflate an orphan
//! member or follow an external relationship to fill a missing total.
use super::*;

pub(super) fn excel(
    zip: &mut zip::ZipArchive<File>,
    book: &[u8],
    first: Option<&(String, Vec<u8>)>,
    filled: Option<usize>,
    cancel: &AtomicBool,
) -> Option<usize> {
    let (first, data) = first?;
    let mut total = filled?;
    let mut budget = (4usize << 20).checked_sub(data.len())?;
    for path in remaining(zip, book, first)? {
        check_cancelled(cancel).ok()?;
        let data = zip_content::entry(zip, &path, budget).ok()?;
        budget = budget.checked_sub(data.len())?;
        let mut stats = Inventory::default();
        super::excel(&xml(&data)?, &mut stats);
        total = total.checked_add(stats.filled?)?;
    }
    Some(total)
}

fn remaining(
    zip: &mut zip::ZipArchive<File>,
    book: &[u8],
    first: &str,
) -> Option<std::collections::BTreeSet<String>> {
    let rels = zip_content::entry(zip, "xl/_rels/workbook.xml.rels", 512 << 10).ok()?;
    let rels = xml(&rels)?;
    let mut seen = std::collections::BTreeSet::new();
    for sheet in xml(book)?.descendants().filter(|n| n.has_tag_name("sheet")) {
        if seen.len() >= 64 || !seen.insert(worksheet(&rels, attr(sheet, "id")?)?) {
            return None;
        }
    }
    seen.remove(first).then_some(seen)
}

#[test]
fn requested_total_includes_hidden_sheets_skips_unrelated_members_and_requires_complete_data() {
    use std::io::Write;
    for complete in [false, true] {
        let mut archive = zip::ZipWriter::new(tempfile::tempfile().unwrap());
        for (path, body) in [
            (
                "xl/workbook.xml",
                r#"<book><sheet name="H" state="hidden" id="a"/><sheet name="V" id="b"/></book>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<r><Relationship Id="a" Target="worksheets/a.xml"/><Relationship Id="b" Target="worksheets/b.xml"/></r>"#,
            ),
            ("xl/worksheets/a.xml", "<ws><c><is>name</is></c></ws>"),
            (
                "xl/worksheets/b.xml",
                r#"<ws><c r="B3"><v>5</v></c><c r="B4"><f>1</f></c><c r="B5"/></ws>"#,
            ),
            ("xl/worksheets/extra.xml", "<ws><c><v>900</v></c></ws>"),
            ("xl/charts/chart1.xml", "<chart/>"),
        ] {
            if !complete && path.ends_with("/a.xml") {
                continue;
            }
            archive
                .start_file(path, zip::write::SimpleFileOptions::default())
                .unwrap();
            archive.write_all(body.as_bytes()).unwrap();
        }
        let mut file = archive.finish().unwrap();
        let stats = inventory_with_totals(&mut file, "xlsx", &false.into(), true).unwrap();
        assert_eq!(stats.names, "H, V");
        assert_eq!(stats.charts, Some(1));
        assert_eq!(stats.filled, Some(2));
        assert_eq!(stats.total, complete.then_some(3));
    }
}
