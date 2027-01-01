use super::*;
use little_clip_core::{ClipItem, ClipPayload};
use std::{fs, sync::Arc};

fn copied(path: &Path) -> Option<Arc<Preview>> {
    let item = ClipItem::from_text(path.to_str().unwrap());
    crate::ScreenRenderer::fallback(Default::default()).file_preview(&item)
}

#[test]
fn named_documents_require_a_copied_file_and_actual_text() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "Dockerfile",
        "makefile",
        "README",
        ".editorconfig",
        ".gitignore",
        ".gitattributes",
        "COPYING",
        "LICENCE",
        "LICENSE",
    ] {
        let path = dir.path().join(name);
        fs::write(&path, "Notes about this project").unwrap();
        assert!(
            ClipItem::from_text(path.to_str().unwrap())
                .subtitle
                .starts_with("TXT •")
        );
        assert!(
            matches!(copied(&path).as_deref(),
            Some(Preview::Text { contents, .. }) if contents.starts_with("Notes")),
            "{name}"
        );
        let mut message = ClipItem::from_text("Message");
        message.payload = ClipPayload::Text(path.display().to_string());
        let renderer = crate::ScreenRenderer::fallback(Default::default());
        assert!(renderer.file_preview(&message).is_none());
        fs::write(&path, b"\x7fELF\0bin").unwrap();
        assert!(copied(&path).is_none());
    }
    let path = dir.path().join("note.mdown");
    fs::write(&path, "# Heading\n\nA note").unwrap();
    assert!(
        matches!(copied(&path).as_deref(), Some(Preview::Text { extension: Some(ext), .. })
        if little_clip_core::syntax::map_extension_to_language(ext) == Some("md"))
    );
}

#[test]
fn environment_cards_never_echo_values_or_multiline_fragments() {
    let dir = tempfile::tempdir().unwrap();
    for name in [".env", "production.env"] {
        let path = dir.path().join(name);
        fs::write(
            &path,
            "# private\nexport HOST=example.org\nTOKEN='value\nSECRET=bad\n'\n",
        )
        .unwrap();
        let card = copied(&path).unwrap();
        let Preview::Summary(card) = card.as_ref() else {
            panic!("expected redaction")
        };
        assert_eq!(
            card.rows,
            [
                ("HOST".into(), "•••".into()),
                ("TOKEN".into(), "•••".into())
            ]
        );
        assert_eq!(card.subtitle, "Values hidden");
    }
}

#[test]
fn a_modified_license_is_a_comparison_candidate_only() {
    let catalog: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../clip-file-formats/src/license/catalog.json"
    ))
    .unwrap();
    let template = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "MIT")
        .unwrap();
    let source = template["text"].as_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    for name in ["COPYING", "licence.md", "license.txt"] {
        let path = dir.path().join(name);
        fs::write(&path, source).unwrap();
        let exact = copied(&path).unwrap();
        assert!(matches!(exact.as_ref(), Preview::Summary(c)
            if c.title == "MIT template" && c.rows.len() == 3 && c.rows[0].1.contains("Commercial use")));
        fs::write(&path, format!("{source}\nAn additional condition applies.")).unwrap();
        assert!(matches!(copied(&path).as_deref(), Some(Preview::Summary(c))
            if c.title == "Similar license" && c.rows.len() == 1));
    }
}
