use super::*;
use little_clip_core::ClipItem;
use std::fs;

#[test]
fn passive_blender_preview_uses_the_embedded_picture() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("drawing.blend");
    let mut bytes = b"BLENDER_v276TEST".to_vec();
    bytes.extend_from_slice(&12_u32.to_le_bytes());
    bytes.extend_from_slice(&[0; 12]);
    bytes.extend_from_slice(&1_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u32.to_le_bytes());
    bytes.extend_from_slice(&[124, 60, 16, 255]);
    fs::write(&path, bytes).unwrap();
    let item = ClipItem::from_text(path.to_str().unwrap());
    let renderer = crate::ScreenRenderer::fallback(Default::default());
    let card = renderer.file_preview(&item).unwrap();
    assert!(
        matches!(card.as_ref(), Preview::Page(p) if !p.thumbnail.premultiplied_rgba.is_empty()
        && p.thumbnail.premultiplied_rgba.as_chunks::<4>().0.iter().all(|px| *px == [124, 60, 16, 255]))
    );
    let mut slots = little_clip_core::SlotManager::default();
    slots.push_left(item.clone());
    renderer.render_pixmap(&slots).unwrap();
    assert!(!renderer.needs_animation_frame());
    assert!(load(&path, &true.into()).is_none());
    fs::write(&path, "BLENDER_v276").unwrap();
    assert!(renderer.file_preview(&item).is_none());
}

#[test]
fn overlapping_suffixes_are_not_alone_evidence_of_a_camera_file() {
    let dir = tempfile::tempdir().unwrap();
    for (name, header) in [
        ("trace.cap", b"\xd4\xc3\xb2\xa1".as_slice()),
        ("circuit.raw", b"Title: trace"),
        ("project.gpr", b"project Sample is"),
    ] {
        let path = dir.path().join(name);
        fs::write(&path, header).unwrap();
        assert!(candidate(&path));
        assert!(load(&path, &false.into()).is_none());
    }
}
