use super::glow;
use crate::gl_mesh::headless::{Headless, eglGetProcAddress};

/// Rasterize only the GL callback layer. The surrounding controls and overlays
/// remain native egui meshes, in their original paint order.
pub fn serve<T>(
    ctx: &egui::Context,
    paint: impl FnMut(&mut egui::Ui),
    install: impl FnOnce(&std::sync::Arc<glow::Context>) -> T,
    destroy: impl FnOnce(T, &glow::Context),
) -> Result<(), Box<dyn std::error::Error>> {
    const SIZE: [u32; 2] = [1200, 720];
    let context = Headless::with_size(SIZE[0] as i32, SIZE[1] as i32);
    #[allow(clippy::arc_with_non_send_sync)]
    let gl = std::sync::Arc::new(context.gl());
    let mut painter = egui_glow::Painter::new(gl.clone(), "", None, true)?;
    // SAFETY: The loader receives a live, NUL-terminated CStr, and resolves
    // against the same current EGL context as Headless::gl on this thread.
    // The runtime is destroyed below before the pbuffer goes out of scope.
    let mut vectors = match unsafe {
        clip_ui::vectors::Runtime::install(ctx, &gl, &|name| eglGetProcAddress(name.as_ptr()))
    } {
        Ok(runtime) => runtime,
        Err(error) => {
            painter.destroy();
            return Err(error.into());
        }
    };
    let mut maps = super::Runtime::install(ctx, &gl);
    let host = install(&gl);
    let result = clip_docs::serve(
        ctx,
        clip_docs::Viewport::Graphics(&mut |primitive| {
            painter.clear(SIZE, [0.; 4]);
            painter.paint_primitives(SIZE, 1., std::slice::from_ref(primitive));
            painter.read_screen_rgba(SIZE)
        }),
        paint,
    );
    // SAFETY: All Runtime::destroy calls require their original context current.
    // Headless::with_size made this pbuffer current on this thread. The synchronous
    // serve loop never switches contexts and has returned from every paint callback.
    // All runtimes were installed with this exact Arc. The painter, gl and context
    // locals stay alive through cleanup and drop in that order.
    let cleanup = unsafe {
        destroy(host, &gl);
        maps.destroy(&gl);
        vectors.destroy(&gl)
    };
    painter.destroy();
    cleanup?;
    result
}
