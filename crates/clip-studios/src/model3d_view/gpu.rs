//! One resident face buffer per desktop context. Only the full viewer uses
//! this slot, so an orbit, zoom, palette or wireframe change costs no upload.
use super::{Model3d, ModelFormat, projection::Camera, triangle_sample_step};
use crate::gl_mesh::Mesh;
use egui_glow::glow::{self, HasContext};
use little_clip_core::{config::Model3dConfig, model3d::Triangle};
use std::sync::{Arc, Mutex, Weak};

#[cfg(test)]
mod tests;

const MAX_FACES: usize = 1_000_000;
const BLOCK: usize = 16_384;
type Face = [f32; 16];
const STRIDE: i32 = size_of::<Face>() as i32;

/// The shader consumes three corners, one normal and an optional diffuse
/// tint. Material alpha isn't opacity in the existing two-sided viewer.
fn pack(t: &Triangle) -> Face {
    let [a, b, c, n] = [t.v1, t.v2, t.v3, t.normal];
    let [r, g, b_tint, present] = t.color.map_or([0.; 4], |[r, g, b, _]| [r, g, b, 1.]);
    [
        a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z, n.x, n.y, n.z, r, g, b_tint, present,
    ]
}

#[derive(Default)]
struct Renderer {
    // Used only for identity. GpuRuntime keeps this allocation reserved.
    context: usize,
    disabled: bool,
    objects: Option<Mesh>,
    model: Weak<Model3d>,
    step: usize,
}

fn key() -> egui::Id {
    egui::Id::unique("model3d_facet_renderer")
}

/// Owned by the desktop host until it releases the context in on_exit.
pub struct GpuRuntime {
    context: Weak<glow::Context>,
    renderer: Arc<Mutex<Renderer>>,
}

impl GpuRuntime {
    /// Install a lazy renderer. Software projection stays available on other backends.
    pub fn install(ctx: &egui::Context, gl: &Arc<glow::Context>) -> Self {
        let version = gl.version();
        let renderer = Arc::new(Mutex::new(Renderer {
            context: Arc::as_ptr(gl) as usize,
            disabled: version.is_embedded || (version.major, version.minor) < (3, 3),
            ..Default::default()
        }));
        ctx.data_mut(|data| data.insert_temp(key(), Arc::downgrade(&renderer)));
        Self {
            context: Arc::downgrade(gl),
            renderer,
        }
    }

    /// Release the active model and its shader.
    ///
    /// # Safety
    /// The host must keep the original OpenGL context current until this returns.
    pub unsafe fn destroy(self, gl: &glow::Context) {
        let mut state = self.renderer.lock().unwrap_or_else(|e| e.into_inner());
        state.disabled = true;
        if std::ptr::eq(self.context.as_ptr(), gl)
            && let Some(objects) = state.objects.take()
        {
            // SAFETY: identity checked above and the host retains the current
            // context. This consumes the sole owner of the shader, VAO and VBO.
            unsafe { objects.destroy(gl) };
        }
    }
}

pub(super) fn paint(
    painter: &egui::Painter,
    model: &Arc<Model3d>,
    camera: Camera,
    config: &Model3dConfig,
) -> bool {
    if config.gpu_triangle_limit == Some(0)
        || !(model.format == ModelFormat::Obj || model.format.is_step())
        || model.triangles.is_empty()
        || !model.details.marks.is_empty()
        || model.details.scene.is_some()
    {
        return false;
    }
    let ctx = painter.ctx().clone();
    let Some(weak) = ctx.data(|d| d.get_temp::<Weak<Mutex<Renderer>>>(key())) else {
        return false;
    };
    let Some(owner) = weak.upgrade() else {
        return false;
    };
    if !owner.lock().is_ok_and(|s| !s.disabled) {
        return false;
    }
    let model = model.clone();
    let budget = config
        .gpu_triangle_limit
        .unwrap_or(config.workbench_triangle_limit);
    let step = triangle_sample_step(model.triangles.len(), budget.min(MAX_FACES));
    let callback = egui_glow::CallbackFn::new(move |_, painter| {
        let Some(owner) = weak.upgrade() else { return };
        let Ok(mut state) = owner.lock() else { return };
        if state.disabled {
            return;
        }
        let gl = painter.gl();
        // SAFETY: egui_glow has made the painter's GL context current, selected
        // our viewport/scissor and disabled face culling and depth testing.
        // Check its identity before touching any context-specific handles.
        let result = if state.context == Arc::as_ptr(gl) as usize {
            unsafe { state.draw(gl, &model, step, camera) }
        } else {
            Err("unexpected model viewer context".into())
        };
        if let Err(error) = result {
            state.disabled = true;
            tracing::warn!(%error, "Using software model projection");
            ctx.request_repaint();
        }
    });
    painter.add(egui::PaintCallback {
        rect: camera.view.rect,
        callback: Arc::new(callback),
    });
    true
}

impl Renderer {
    unsafe fn draw(
        &mut self,
        gl: &glow::Context,
        model: &Arc<Model3d>,
        step: usize,
        camera: Camera,
    ) -> Result<(), String> {
        let count = model.triangles.len().div_ceil(step);
        if count == 0 || count > MAX_FACES {
            return Err("Invalid model buffer size".into());
        }
        // SAFETY: called only for the active, matching egui_glow context.
        // egui_glow restores its VAO, program and viewport after
        // the callback. Restore depth state here, including the write mask.
        unsafe {
            if self.step != step || !self.model.ptr_eq(&Arc::downgrade(model)) {
                let previous = gl.get_parameter_buffer(glow::ARRAY_BUFFER_BINDING);
                let result = upload(gl, &mut self.objects, &model.triangles, step, count);
                gl.bind_buffer(glow::ARRAY_BUFFER, previous);
                result?;
                self.model = Arc::downgrade(model);
                self.step = step;
            }
            let objects = self.objects.as_ref().ok_or("Missing model renderer")?;
            gl.bind_vertex_array(Some(objects.vao));
            gl.use_program(Some(objects.program));
            uniforms(gl, objects.program, model, camera);
            if camera.view.wireframe {
                gl.draw_arrays_instanced(glow::LINES, 0, 6, count as i32);
            } else {
                let mask = gl.get_parameter_bool(glow::DEPTH_WRITEMASK);
                let func = gl.get_parameter_i32(glow::DEPTH_FUNC);
                gl.enable(glow::DEPTH_TEST);
                gl.depth_mask(true);
                gl.depth_func(glow::LEQUAL);
                gl.clear_buffer_f32_slice(glow::DEPTH, 0, &[1., 0., 0., 0.]);
                gl.draw_arrays_instanced(glow::TRIANGLES, 0, 3, count as i32);
                gl.depth_func(func as u32);
                gl.depth_mask(mask);
                gl.disable(glow::DEPTH_TEST);
            }
            if gl.get_error() != glow::NO_ERROR {
                return Err("Model draw failed".into());
            }
        }
        Ok(())
    }
}

unsafe fn create(gl: &glow::Context) -> Result<Mesh, String> {
    // SAFETY: matching current desktop GL 3.3 context. All attributes read
    // from this VAO's bound VBO with divisor one, within a single 64-byte Face.
    unsafe {
        let attachment = if gl
            .get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING)
            .is_none()
        {
            glow::DEPTH
        } else {
            glow::DEPTH_ATTACHMENT
        };
        if gl.get_framebuffer_attachment_parameter_i32(
            glow::DRAW_FRAMEBUFFER,
            attachment,
            glow::FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE,
        ) == glow::NONE as i32
        {
            return Err("The model viewer needs a depth buffer".into());
        }
        let mesh = Mesh::new(
            gl,
            include_str!("gpu/facet.vert"),
            include_str!("gpu/facet.frag"),
        )?;
        for (slot, width, offset) in [(0, 3, 0), (1, 3, 12), (2, 3, 24), (3, 3, 36), (4, 4, 48)] {
            gl.enable_vertex_attrib_array(slot);
            gl.vertex_attrib_pointer_f32(slot, width, glow::FLOAT, false, STRIDE, offset);
            gl.vertex_attrib_divisor(slot, 1);
        }
        if gl.get_error() != glow::NO_ERROR {
            mesh.destroy(gl);
            return Err("Model vertex layout unavailable".into());
        }
        Ok(mesh)
    }
}

unsafe fn upload(
    gl: &glow::Context,
    objects: &mut Option<Mesh>,
    faces: &[Triangle],
    step: usize,
    count: usize,
) -> Result<(), String> {
    let size = count as i32 * STRIDE;
    let mut scratch = Vec::with_capacity(count.min(BLOCK));
    let mut iter = faces.iter().step_by(step).map(pack);
    // SAFETY: caller owns this current context and bounded count to MAX_FACES.
    // Each block is an initialized array of floats. GL copies its bytes
    // before returning. Check allocation and complete the write before drawing.
    unsafe {
        match objects {
            Some(mesh) => gl.bind_buffer(glow::ARRAY_BUFFER, Some(mesh.buffer)),
            None => *objects = Some(create(gl)?),
        }
        gl.buffer_data_size(glow::ARRAY_BUFFER, size, glow::STATIC_DRAW);
        if gl.get_error() != glow::NO_ERROR
            || gl.get_buffer_parameter_i32(glow::ARRAY_BUFFER, glow::BUFFER_SIZE) != size
        {
            return Err("Model buffer allocation failed".into());
        }
        let mut offset = 0;
        while iter.len() > 0 {
            scratch.clear();
            scratch.extend(iter.by_ref().take(BLOCK));
            let bytes = bytemuck::cast_slice(&scratch);
            gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, offset, bytes);
            offset += bytes.len() as i32;
        }
        if gl.get_error() != glow::NO_ERROR || offset != size {
            return Err("Model upload failed".into());
        }
    }
    Ok(())
}

unsafe fn uniforms(gl: &glow::Context, program: glow::Program, mesh: &Model3d, camera: Camera) {
    let Camera {
        view,
        scale,
        right: r,
        up: u,
        toward: t,
    } = camera;
    let p = mesh.center;
    let sx = 2. / view.rect.width();
    let sy = 2. / view.rect.height();
    let [red, green, blue, _] = view.accent.to_normalized_gamma_f32();
    // SAFETY: the linked facet shader is current. Uniform dimensions match
    // the GLSL declaration, and the column-major matrix contains nine floats.
    unsafe {
        let loc = |name| gl.get_uniform_location(program, name);
        gl.uniform_3_f32(loc("origin").as_ref(), p.x, p.y, p.z);
        gl.uniform_matrix_3_f32_slice(
            loc("rotation").as_ref(),
            false,
            &[r.x, u.x, t.x, r.y, u.y, t.y, r.z, u.z, t.z],
        );
        gl.uniform_3_f32(
            loc("factor").as_ref(),
            sx * scale,
            sy * scale,
            -1.9 / mesh.size.length().max(0.001),
        );
        gl.uniform_2_f32(loc("pan").as_ref(), sx * view.pan.x, -sy * view.pan.y);
        gl.uniform_3_f32(loc("accent").as_ref(), red, green, blue);
        gl.uniform_1_i32(loc("wire").as_ref(), i32::from(view.wireframe));
    }
}
