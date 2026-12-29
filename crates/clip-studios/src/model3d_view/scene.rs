//! Scene selection shares the original face buffers with the full model.
use super::{Model3d, ModelFormat};
use egui::{Pos2, TextureHandle, TextureId};
use little_clip_core::model3d::{Atlas, SceneFormat};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Controls {
    group: Option<usize>,
    texture: Option<TextureHandle>,
}

impl Controls {
    pub fn show(&mut self, ui: &mut egui::Ui, mesh: &Model3d) {
        let Some(scene) = &mesh.details.scene else {
            return;
        };
        if let Some(atlas) = &scene.atlas
            && self.texture.is_none()
        {
            self.texture = Some(ui.ctx().load_texture(
                "Model diffuse atlas",
                egui::ColorImage::from_rgba_unmultiplied([Atlas::EDGE; 2], &atlas.rgba),
                egui::TextureOptions::LINEAR,
            ));
        }
        if scene.groups.is_empty() {
            return;
        }
        let (label, all) = if matches!(
            mesh.format,
            ModelFormat::Scene(SceneFormat::Ifc | SceneFormat::IfcZip)
        ) {
            ("Storey", "Whole building")
        } else {
            ("Part", "Whole scene")
        };
        let selected = self.group.and_then(|i| scene.groups.get(i));
        let caption = selected.map_or(all, |(name, _)| name.as_str());
        egui::ComboBox::from_label(label)
            .width(ui.available_width().clamp(96., 285.))
            .truncate()
            .selected_text(caption)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.group, None, all);
                for (i, (name, _)) in scene.groups.iter().enumerate() {
                    ui.selectable_value(&mut self.group, Some(i), name);
                }
            });
    }
}

pub(super) struct Selection<'a> {
    mesh: &'a Model3d,
    pub range: Range<usize>,
    pub texture: TextureId,
    atlas: Option<&'a Atlas>,
}

impl<'a> Selection<'a> {
    pub fn new(mesh: &'a Model3d, controls: Option<&Controls>) -> Self {
        let scene = mesh.details.scene.as_deref();
        let chosen = controls.and_then(|c| c.group);
        let range = scene
            .and_then(|s| s.groups.get(chosen?))
            .map_or(0..mesh.triangles.len(), |(_, faces)| faces.clone());
        let handle = controls.and_then(|c| c.texture.as_ref());
        Self {
            mesh,
            range,
            texture: handle.map(TextureHandle::id).unwrap_or_default(),
            atlas: handle.and_then(|_| scene?.atlas.as_ref()),
        }
    }

    pub fn surface(&self, index: usize) -> (Option<[f32; 4]>, [Pos2; 3]) {
        if let Some(uv) = self.atlas.and_then(|a| a.uv.get(index))
            && uv[0][0] > 0.
        {
            return (Some([1.; 4]), uv.map(Pos2::from));
        }
        (
            self.mesh.triangles[index].color,
            [egui::epaint::WHITE_UV; 3],
        )
    }
}

#[test]
fn selection_preserves_global_face_indices_and_keeps_the_uploaded_map() {
    let mut mesh = super::tests::inline_test_mesh();
    let model = std::sync::Arc::get_mut(&mut mesh).unwrap();
    model.format = ModelFormat::Scene(SceneFormat::Ifc);
    model.triangles.truncate(2);
    model.details.scene = Some(Box::new(little_clip_core::model3d::Scene {
        groups: vec![("Ground".into(), 0..1), ("Deck".into(), 1..2)],
        atlas: Some(Atlas {
            rgba: vec![255; 4 * Atlas::EDGE * Atlas::EDGE],
            uv: vec![[[0.; 2]; 3], [[0.25, 0.5]; 3]],
        }),
    }));
    let mut controls = Controls::default();
    let ctx = egui::Context::default();
    let draw = |controls: &mut Controls| {
        let _ = clip_ui::test_support::run_ui(&ctx, Default::default(), |ui| {
            controls.show(ui, model);
        });
    };
    draw(&mut controls);
    let all = Selection::new(model, Some(&controls));
    assert_eq!(all.range, 0..2);
    assert_eq!(all.surface(0).1, [egui::epaint::WHITE_UV; 3]);
    controls.group = Some(1);
    draw(&mut controls);
    let deck = Selection::new(model, Some(&controls));
    assert_eq!(deck.range, 1..2);
    assert_eq!(deck.surface(1).1, [Pos2::new(0.25, 0.5); 3]);
    assert_eq!(deck.texture, all.texture);
    assert_ne!(deck.texture, TextureId::default());
}
