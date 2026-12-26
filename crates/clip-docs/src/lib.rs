//! The native host owns layout and input. The browser uses the same egui
//! backend to draw clipped triangles and upload textures, including font atlases.
use egui::{Mesh, Rect, TexturesDelta};
use serde::{Deserialize, Serialize};

#[cfg(not(target_arch = "wasm32"))]
mod host;
#[cfg(not(target_arch = "wasm32"))]
pub use host::{Viewport, serve};

#[derive(Serialize, Deserialize)]
pub struct Frame {
    pub size: [u32; 2],
    pub pixels_per_point: f32,
    pub meshes: Vec<(Rect, Mesh)>,
    pub textures: TexturesDelta,
}

impl Frame {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn write_to(
        mut self,
        mut output: impl std::io::Write,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let encoded = bincode::serialize(&self);
        // Ownership of the updates passes to the web painter.
        self.textures.clear();
        let bytes = encoded?;
        output.write_all(&u32::try_from(bytes.len())?.to_le_bytes())?;
        output.write_all(&bytes)?;
        output.flush()?;
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use super::Frame;
    use egui::{ClippedPrimitive, epaint::Primitive};
    use egui_glow::{Painter, glow};
    use std::sync::Arc;
    use wasm_bindgen::prelude::*;
    use web_sys::{HtmlCanvasElement, WebGl2RenderingContext};

    #[wasm_bindgen]
    pub struct Strip {
        canvas: HtmlCanvasElement,
        painter: Painter,
    }

    #[wasm_bindgen]
    impl Strip {
        #[wasm_bindgen(constructor)]
        pub fn new(canvas: HtmlCanvasElement) -> Result<Strip, JsValue> {
            let context = canvas
                .get_context("webgl2")?
                .ok_or("WebGL 2 is unavailable")?
                .dyn_into::<WebGl2RenderingContext>()?;
            let gl = glow::Context::from_webgl2_context(context);
            #[expect(
                clippy::arc_with_non_send_sync,
                reason = "egui_glow requires Arc even for a browser-thread WebGL context"
            )]
            let gl = Arc::new(gl);
            let painter =
                Painter::new(gl, "", None, true).map_err(|e| JsValue::from_str(&e.to_string()))?;
            Ok(Self { canvas, painter })
        }

        pub fn draw(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
            let mut frame: Frame =
                bincode::deserialize(bytes).map_err(|e| JsValue::from_str(&e.to_string()))?;
            if self.canvas.width() != frame.size[0] || self.canvas.height() != frame.size[1] {
                self.canvas.set_width(frame.size[0]);
                self.canvas.set_height(frame.size[1]);
            }
            let primitives: Vec<_> = frame
                .meshes
                .into_iter()
                .map(|(clip_rect, mesh)| ClippedPrimitive {
                    clip_rect,
                    primitive: Primitive::Mesh(mesh),
                })
                .collect();
            self.painter.clear(frame.size, [0., 0., 0., 0.]);
            self.painter.paint_and_update_textures(
                frame.size,
                frame.pixels_per_point,
                &primitives,
                &mut frame.textures,
            );
            Ok(())
        }
    }

    impl Drop for Strip {
        fn drop(&mut self) {
            self.painter.destroy();
        }
    }
}
