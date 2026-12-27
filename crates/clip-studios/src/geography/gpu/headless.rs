//! Private surfaceless EGL for renderer checks and isolated guide examples.
use super::glow;
#[cfg(test)]
use glow::HasContext;
use std::ffi::{CString, c_char, c_void};

type Display = *mut c_void;
#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetPlatformDisplay(
        platform: u32,
        native: *mut c_void,
        attributes: *const isize,
    ) -> Display;
    fn eglInitialize(display: Display, major: *mut i32, minor: *mut i32) -> u32;
    fn eglBindAPI(api: u32) -> u32;
    fn eglChooseConfig(
        display: Display,
        attributes: *const i32,
        configs: *mut Display,
        size: i32,
        count: *mut i32,
    ) -> u32;
    fn eglCreatePbufferSurface(
        display: Display,
        config: Display,
        attributes: *const i32,
    ) -> Display;
    fn eglCreateContext(
        display: Display,
        config: Display,
        shared: Display,
        attributes: *const i32,
    ) -> Display;
    fn eglMakeCurrent(display: Display, draw: Display, read: Display, context: Display) -> u32;
    fn eglGetProcAddress(name: *const c_char) -> *const c_void;
    fn eglDestroyContext(display: Display, context: Display) -> u32;
    fn eglDestroySurface(display: Display, surface: Display) -> u32;
    fn eglTerminate(display: Display) -> u32;
}
pub(super) struct Headless {
    display: Display,
    surface: Display,
    context: Display,
}
impl Headless {
    #[cfg(test)]
    pub(super) fn new() -> Self {
        Self::with_size(512, 384)
    }

    fn with_size(width: i32, height: i32) -> Self {
        // SAFETY: EGL creates a private pbuffer and context on the calling
        // thread. All attribute arrays are terminated and outputs initialized.
        unsafe {
            let display = eglGetPlatformDisplay(0x31dd, std::ptr::null_mut(), std::ptr::null());
            assert!(!display.is_null(), "No surfaceless EGL display");
            let (mut major, mut minor) = (0, 0);
            assert_ne!(eglInitialize(display, &mut major, &mut minor), 0);
            assert_ne!(eglBindAPI(0x30a2), 0);
            let attributes = [
                0x3033, 1, 0x3040, 8, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, 0x3038,
            ];
            let (mut config, mut count) = (std::ptr::null_mut(), 0);
            assert_ne!(
                eglChooseConfig(display, attributes.as_ptr(), &mut config, 1, &mut count),
                0
            );
            assert!(count > 0);
            let surface = eglCreatePbufferSurface(
                display,
                config,
                [0x3057, width, 0x3056, height, 0x3038].as_ptr(),
            );
            let context = eglCreateContext(
                display,
                config,
                std::ptr::null_mut(),
                [0x3098, 3, 0x30fb, 3, 0x30fd, 1, 0x3038].as_ptr(),
            );
            assert!(!surface.is_null() && !context.is_null());
            assert_ne!(eglMakeCurrent(display, surface, surface, context), 0);
            Self {
                display,
                surface,
                context,
            }
        }
    }
    #[cfg(test)]
    pub(super) fn viewport(&self) -> egui::PaintCallbackInfo {
        egui::PaintCallbackInfo {
            viewport: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(512., 384.)),
            clip_rect: egui::Rect::EVERYTHING,
            pixels_per_point: 1.,
            screen_size_px: [512, 384],
        }
    }

    #[cfg(test)]
    pub(super) fn read_rgba(&self, gl: &glow::Context, pixels: &mut [u8]) {
        assert_eq!(pixels.len(), 512 * 384 * 4);
        // SAFETY: this test owns the current 512 × 384 pbuffer and the
        // destination has room for its complete tightly packed RGBA image.
        unsafe {
            gl.read_pixels(
                0,
                0,
                512,
                384,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(pixels)),
            );
        }
    }

    pub(super) fn gl(&self) -> glow::Context {
        // SAFETY: this thread retains the matching context as current until Drop.
        unsafe {
            glow::Context::from_loader_function(|name| {
                eglGetProcAddress(CString::new(name).unwrap().as_ptr())
            })
        }
    }
}
impl Drop for Headless {
    fn drop(&mut self) {
        // SAFETY: all GPU owners are destroyed before this private context.
        unsafe {
            eglMakeCurrent(
                self.display,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            eglDestroyContext(self.display, self.context);
            eglDestroySurface(self.display, self.surface);
            eglTerminate(self.display);
        }
    }
}

/// Rasterize only the GL callback layer. The surrounding controls and overlays
/// remain native egui meshes, in their original paint order.
#[cfg(feature = "docs")]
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
