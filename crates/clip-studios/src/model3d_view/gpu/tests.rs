use super::*;
use crate::{
    gl_mesh::headless::Headless,
    model3d_view::{UpAxis, Vec3, projection::View, tests::inline_test_mesh},
};
use egui::{Color32, Vec2};

#[test]
fn all_face_attributes_occupy_the_declared_stride() {
    let mut tri = inline_test_mesh().triangles[0];
    let packed = pack(&tri);
    assert_eq!(STRIDE, 64);
    assert_eq!(&packed[0..3], &[-0.5, -0.5, 0.]);
    assert_eq!(&packed[6..9], &[0., 0.5, 0.]);
    assert_eq!(&packed[9..12], &[0., 0., 1.]);
    assert_eq!(&packed[12..], &[0.; 4]);
    tri.color = Some([1., 0.5, 0., 0.]);
    assert_eq!(&pack(&tri)[12..], &[1., 0.5, 0., 1.]);
}

fn overlapping_faces() -> Arc<Model3d> {
    let mut model = inline_test_mesh();
    let mesh = Arc::get_mut(&mut model).unwrap();
    mesh.triangles.truncate(2);
    let [front, back] = mesh.triangles.as_mut_slice() else {
        unreachable!()
    };
    front.color = Some([1., 0., 0., 1.]);
    back.color = Some([0., 1., 0., 1.]);
    for p in [&mut front.v1, &mut front.v2, &mut front.v3] {
        p.z = 0.25;
    }
    mesh.center = Vec3::new(0., 0., 0.125);
    mesh.size.z = 0.25;
    model
}

#[test]
#[ignore = "requires a surfaceless desktop EGL context"]
fn orbit_respects_depth_reuses_the_buffer_and_replaces_the_source() {
    let window = Headless::new();
    #[allow(clippy::arc_with_non_send_sync)]
    let gl = Arc::new(window.gl());
    let ctx = egui::Context::default();
    let renderer = GpuRuntime::install(&ctx, &gl);
    let mut painter = egui_glow::Painter::new(gl.clone(), "", None, true).unwrap();
    let size = [512, 384];
    let rect = window.viewport().viewport;
    let mut view = View {
        rect,
        pan: Vec2::ZERO,
        yaw: 0.,
        pitch: 0.,
        zoom: 1.,
        axis: UpAxis::YUp,
        wireframe: false,
        accent: Color32::BLUE,
    };
    let mut draw = |model: &Arc<Model3d>, v: View| {
        let input = egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        };
        let mut frame = ctx.run_pass(input, |ctx| {
            let layer = ctx.layer_painter(egui::LayerId::background());
            assert!(paint(
                &layer,
                model,
                v.camera(model, true),
                &Model3dConfig::default()
            ));
        });
        let shapes = ctx.tessellate(frame.shapes, frame.pixels_per_point);
        painter.clear(size, [0., 0., 0., 1.]);
        painter.paint_and_update_textures(size, 1., &shapes, &mut frame.textures_delta);
        let image = painter.read_screen_rgba(size);
        let gpu = renderer.renderer.lock().unwrap();
        assert!(!gpu.disabled);
        assert!(gpu.model.ptr_eq(&Arc::downgrade(model)));
        // SAFETY: this thread is still drawing to the private pbuffer.
        assert_ne!(
            unsafe { gl.get_parameter_buffer(glow::ARRAY_BUFFER_BINDING) },
            Some(gpu.objects.as_ref().unwrap().buffer)
        );
        (image, gpu.objects.as_ref().unwrap().buffer)
    };
    // SAFETY: the private pbuffer is current. Exercise non-default state so
    // an accidental write-mask or depth-function leak fails the check below.
    unsafe {
        gl.depth_mask(false);
        gl.depth_func(glow::GREATER);
    }
    let model = overlapping_faces();
    let (front, buffer) = draw(&model, view);
    assert!(front[(256, 192)][0] > 150);
    view.yaw = std::f32::consts::PI;
    let (back, same) = draw(&model, view);
    assert!(back[(256, 192)][1] > 150);
    assert_eq!(buffer, same);
    view.wireframe = true;
    let (wire, same) = draw(&model, view);
    assert_eq!(buffer, same);
    assert!(wire.pixels().iter().any(|p| p[2] > 200));
    assert_eq!(wire[(256, 192)], Color32::BLACK);
    let mut next = overlapping_faces();
    let replacement = Arc::get_mut(&mut next).unwrap();
    replacement.format = ModelFormat::Step;
    replacement.triangles[1].color = None;
    view.wireframe = false;
    view.pan = Vec2::new(-130., 60.);
    let (changed, _) = draw(&next, view);
    assert!(changed[(126, 252)][2] > 150);
    assert_eq!(changed[(256, 192)], Color32::BLACK);
    // SAFETY: the test keeps the matching context current through destruction.
    unsafe {
        assert!(!gl.get_parameter_bool(glow::DEPTH_WRITEMASK));
        assert_eq!(gl.get_parameter_i32(glow::DEPTH_FUNC), glow::GREATER as i32);
        assert!(!gl.is_enabled(glow::DEPTH_TEST));
        renderer.destroy(&gl);
        assert!(!gl.is_buffer(buffer));
        assert_eq!(gl.get_error(), glow::NO_ERROR);
    }
    painter.destroy();
}
