use super::*;

fn template(id: &str) -> &'static str {
    &CATALOG.iter().find(|v| v.id == id).unwrap().text
}

#[test]
fn every_offline_reference_matches_itself_without_a_diff() {
    let path = Path::new("COPYING.md");
    assert_eq!(CATALOG.len(), 47);
    for entry in CATALOG.iter() {
        let result = compare(path, &entry.text).unwrap();
        assert_eq!(result.matched.template.id, entry.id);
        assert_eq!(result.matched.quality, Quality::Exact);
        assert!(result.hunks.is_empty());
    }
}

#[test]
fn notices_and_formatting_are_compared_byte_for_byte() {
    let path = Path::new("LICENSE.md");
    let official = template("MIT");
    let local = official.replace("[year] [fullname]", "2026 Lin");
    let result = compare(path, &local).unwrap();
    assert_eq!(result.matched.template.id, "MIT");
    assert_eq!(result.matched.quality, Quality::Notice);
    assert!(
        result
            .matched
            .template
            .permissions
            .contains(&"Commercial use")
    );
    assert!(result.matched.template.limitations.contains(&"Warranty"));
    assert_eq!(result.hunks.len(), 1);
    assert_eq!(result.hunks[0].saved_line, 3);
    for changed in [
        format!("# {official}"),
        official.replace("MIT License", "mit license"),
        official.replace('\n', "\r\n"),
        official.trim_end().to_string(),
    ] {
        let report = compare(path, &changed).unwrap();
        assert_eq!(report.matched.quality, Quality::Formatting);
        assert!(!report.hunks.is_empty());
    }
}

#[test]
fn changed_terms_are_never_certified_and_have_word_level_differences() {
    let local = template("MIT").replace("without restriction", "for educational use only");
    let local = format!("{local}\nAdditional condition.");
    let result = compare(Path::new("terms.txt"), &local).unwrap();
    assert_eq!(result.matched.template.id, "MIT");
    assert!(matches!(result.matched.quality, Quality::Similar(80..=99)));
    assert_eq!(result.hunks.len(), 2);
    let changed = |side| {
        result
            .hunks
            .iter()
            .flat_map(|h| &h.fragments)
            .filter(|f| f.side == side)
            .map(|f| f.text.as_str())
            .collect::<String>()
    };
    assert!(changed(Side::Delete).contains("restriction"));
    assert!(changed(Side::Insert).contains("educational"));
    assert!(changed(Side::Insert).contains("Additional condition."));
}

#[test]
fn every_template_can_be_compared_after_adding_a_clause() {
    for entry in CATALOG.iter() {
        let custom = entry
            .text
            .replace("[year]", "2026")
            .replace("[fullname]", "A. Author");
        let report = compare(Path::new("COPYING"), &format!("{custom}\nExtra clause.")).unwrap();
        assert_eq!(report.matched.template.id, entry.id);
        assert!(matches!(report.matched.quality, Quality::Similar(_)));
    }
}

#[test]
fn avoid_irrelevant_names_partial_text_and_ambiguous_templates() {
    let text = template("MIT");
    assert!(recognize(Path::new("README.md"), text).is_none());
    let path = Path::new("LICENSE");
    assert!(recognize(path, "MIT License\nSPDX-License-Identifier: MIT").is_none());
    assert!(recognize(path, &text[..500]).is_none());
    assert!(recognize(path, &"Custom terms. ".repeat(500)).is_none());
    assert!(recognize(path, &text.repeat(65)).is_none());
    // Two related licenses agree on most of their words. Mixing equal
    // halves should not assign either set of terms.
    let a: Vec<_> = template("OSL-3.0").split_whitespace().collect();
    let b: Vec<_> = template("AFL-3.0").split_whitespace().collect();
    let mixed = [a[..a.len() / 2].join(" "), b[b.len() / 2..].join(" ")].join(" ");
    assert!(recognize(path, &mixed).is_none());
}
