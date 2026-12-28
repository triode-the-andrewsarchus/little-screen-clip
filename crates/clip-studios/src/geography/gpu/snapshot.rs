//! GPU-only copy of a chart viewport for lensing and the final zoom.
use egui_glow::glow::{self, HasContext};

#[derive(Default)]
pub(super) struct Snapshot(Option<(glow::Texture, [i32; 2])>);

impl Snapshot {
    pub(super) fn texture(&self) -> Option<glow::Texture> {
        self.0.map(|s| s.0)
    }

    pub(super) unsafe fn capture(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
    ) -> Result<(), String> {
        let v = info.viewport_in_pixels();
        let size = [v.width_px, v.height_px];
        // SAFETY: copy only this viewport of the active framebuffer, GPU to GPU.
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            if self.0.is_some_and(|s| s.1 != size)
                && let Some((texture, _)) = self.0.take()
            {
                gl.delete_texture(texture);
            }
            if let Some((texture, _)) = self.0 {
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.copy_tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    0,
                    0,
                    v.left_px,
                    v.from_bottom_px,
                    size[0],
                    size[1],
                );
            } else {
                let texture = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.copy_tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8,
                    v.left_px,
                    v.from_bottom_px,
                    size[0],
                    size[1],
                    0,
                );
                for filter in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, filter, glow::LINEAR as i32);
                }
                self.0 = Some((texture, size));
            }
        }
        Ok(())
    }

    pub(super) unsafe fn destroy(&mut self, gl: &glow::Context) {
        // SAFETY: destruction runs on the owning context.
        unsafe {
            if let Some((texture, _)) = self.0.take() {
                gl.delete_texture(texture);
            }
        }
    }
}
