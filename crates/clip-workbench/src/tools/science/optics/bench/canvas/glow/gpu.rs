//! OpenGL (`egui_glow`) GPU HDR accumulation, multi-scale Gaussian bloom, and tone mapping.
use super::engine::State;
use clip_kernels::glow::GlowSegment;
use eframe::{
    egui_glow,
    glow::{self, HasContext},
};
use std::sync::{Arc, Mutex, Weak};

const BLOOM_STRENGTH: f32 = 0.20;

fn runtime_key() -> egui::Id {
    egui::Id::unique("optics_glow_gpu_runtime")
}

pub(crate) struct Runtime {
    ctx: egui::Context,
    context: Weak<glow::Context>,
    renderer: Arc<Mutex<Renderer>>,
}

impl Runtime {
    pub(crate) fn install(ctx: &egui::Context, gl: &Arc<glow::Context>) -> Self {
        let renderer = Arc::new(Mutex::new(Renderer {
            context_id: Arc::as_ptr(gl) as usize,
            res: None,
            error: None,
        }));
        ctx.data_mut(|d| d.insert_temp(runtime_key(), Arc::downgrade(&renderer)));
        Self {
            ctx: ctx.clone(),
            context: Arc::downgrade(gl),
            renderer,
        }
    }

    /// # Safety
    ///
    /// The host must retain its owning OpenGL context as current throughout this call.
    pub(crate) unsafe fn destroy(&mut self, gl: &glow::Context) {
        if std::ptr::eq(self.context.as_ptr(), gl)
            && let Ok(mut r) = self.renderer.lock()
            && let Some(res) = r.res.take()
        {
            // SAFETY: caller guarantees owning GL context is current.
            unsafe { res.destroy(gl) };
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.ctx
            .data_mut(|d| d.remove::<Weak<Mutex<Renderer>>>(runtime_key()));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CacheKey {
    epoch: u64,
    center_x: u32,
    center_y: u32,
    scale: u32,
    ppp: u32,
    w: i32,
    h: i32,
}

fn sanitize_exposure(exposure: f32) -> f32 {
    if exposure.is_finite() {
        exposure.max(0.0)
    } else {
        0.0
    }
}

pub(in super::super::super) fn paint(
    painter: &egui::Painter,
    rect: egui::Rect,
    state: &State,
    center: [f32; 2],
    scale_pt: f64,
    exposure: f32,
) -> Result<(), String> {
    if state.batches.is_empty() || !painter.clip_rect().intersects(rect) {
        return Ok(());
    }
    let renderer = painter
        .ctx()
        .data(|d| d.get_temp::<Weak<Mutex<Renderer>>>(runtime_key()))
        .ok_or_else(|| "Glow GPU runtime unavailable".to_owned())?;
    if let Some(err) = renderer
        .upgrade()
        .and_then(|slot| slot.lock().ok()?.error.clone())
    {
        return Err(err);
    }

    let batches: Arc<Vec<Arc<Vec<GlowSegment>>>> = Arc::new(
        state
            .batches
            .iter()
            .filter(|b| !b.segments.is_empty())
            .map(|b| Arc::clone(&b.segments))
            .collect(),
    );
    let epoch = state.epoch;
    let scale_pt = scale_pt as f32;
    let exposure = sanitize_exposure(exposure);
    let ctx = painter.ctx().clone();
    painter.add(egui::PaintCallback {
        rect,
        callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
            let Some(slot) = renderer.upgrade() else {
                return;
            };
            let Ok(mut r) = slot.lock() else {
                return;
            };
            let gl = painter.gl();
            if r.context_id != Arc::as_ptr(gl) as usize || r.error.is_some() {
                return;
            }
            let vp = info.viewport_in_pixels();
            if vp.width_px <= 0 || vp.height_px <= 0 {
                return;
            }
            // SAFETY: egui_glow invokes this callback with its matching context current.
            if let Err(err) =
                unsafe { r.draw(gl, &info, &batches, epoch, center, scale_pt, exposure) }
            {
                tracing::warn!(%err, "Glow GPU pass failed, falling back to SIMD");
                r.error = Some(err);
                ctx.request_repaint();
            }
        })),
    });
    Ok(())
}

struct GlStateBackup {
    draw_fbo: Option<glow::Framebuffer>,
    viewport: [i32; 4],
    scissor: [i32; 4],
    scissor_test: bool,
    blend: bool,
    blend_src_rgb: u32,
    blend_dst_rgb: u32,
    blend_src_alpha: u32,
    blend_dst_alpha: u32,
    program: Option<glow::Program>,
    vao: Option<glow::VertexArray>,
    array_buf: Option<glow::Buffer>,
    active_tex: u32,
    tex0: Option<glow::Texture>,
}

impl GlStateBackup {
    unsafe fn save(gl: &glow::Context) -> Self {
        let mut viewport = [0i32; 4];
        let mut scissor = [0i32; 4];
        // SAFETY: valid queries on current GL context.
        unsafe {
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor);
            let active_tex = gl.get_parameter_i32(glow::ACTIVE_TEXTURE) as u32;
            gl.active_texture(glow::TEXTURE0);
            let tex0 = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
            gl.active_texture(active_tex);
            Self {
                draw_fbo: gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING),
                viewport,
                scissor,
                scissor_test: gl.is_enabled(glow::SCISSOR_TEST),
                blend: gl.is_enabled(glow::BLEND),
                blend_src_rgb: gl.get_parameter_i32(glow::BLEND_SRC_RGB) as u32,
                blend_dst_rgb: gl.get_parameter_i32(glow::BLEND_DST_RGB) as u32,
                blend_src_alpha: gl.get_parameter_i32(glow::BLEND_SRC_ALPHA) as u32,
                blend_dst_alpha: gl.get_parameter_i32(glow::BLEND_DST_ALPHA) as u32,
                program: gl.get_parameter_program(glow::CURRENT_PROGRAM),
                vao: gl.get_parameter_vertex_array(glow::VERTEX_ARRAY_BINDING),
                array_buf: gl.get_parameter_buffer(glow::ARRAY_BUFFER_BINDING),
                active_tex,
                tex0,
            }
        }
    }

    unsafe fn restore(&self, gl: &glow::Context) {
        // SAFETY: restores saved handles belonging to the same current context.
        unsafe {
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, self.draw_fbo);
            gl.viewport(
                self.viewport[0],
                self.viewport[1],
                self.viewport[2],
                self.viewport[3],
            );
            gl.scissor(
                self.scissor[0],
                self.scissor[1],
                self.scissor[2],
                self.scissor[3],
            );
            if self.scissor_test {
                gl.enable(glow::SCISSOR_TEST);
            } else {
                gl.disable(glow::SCISSOR_TEST);
            }
            if self.blend {
                gl.enable(glow::BLEND);
            } else {
                gl.disable(glow::BLEND);
            }
            gl.blend_func_separate(
                self.blend_src_rgb,
                self.blend_dst_rgb,
                self.blend_src_alpha,
                self.blend_dst_alpha,
            );
            gl.use_program(self.program);
            gl.bind_vertex_array(self.vao);
            gl.bind_buffer(glow::ARRAY_BUFFER, self.array_buf);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, self.tex0);
            gl.active_texture(self.active_tex);
        }
    }
}

struct TargetTex {
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    w: i32,
    h: i32,
}

impl TargetTex {
    unsafe fn new(gl: &glow::Context, w: i32, h: i32, float_32: bool) -> Result<Self, String> {
        // SAFETY: caller retains owning current GL context.
        unsafe {
            let fbo = gl.create_framebuffer()?;
            let tex = gl
                .create_texture()
                .inspect_err(|_| gl.delete_framebuffer(fbo))?;
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            let internal = if float_32 {
                glow::RGBA32F
            } else {
                glow::RGBA16F
            };
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                internal as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::DRAW_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(tex),
                0,
            );
            if gl.check_framebuffer_status(glow::DRAW_FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
                gl.delete_texture(tex);
                gl.delete_framebuffer(fbo);
                return Err("Incomplete HDR FBO".into());
            }
            Ok(Self { fbo, tex, w, h })
        }
    }

    unsafe fn destroy(self, gl: &glow::Context) {
        // SAFETY: caller owns current GL context.
        unsafe {
            gl.delete_texture(self.tex);
            gl.delete_framebuffer(self.fbo);
        }
    }
}

struct VboBatch {
    ptr: usize,
    vbo: glow::Buffer,
    count: i32,
}

struct Renderer {
    context_id: usize,
    res: Option<Resources>,
    error: Option<String>,
}

impl Renderer {
    unsafe fn draw(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
        batches: &[Arc<Vec<GlowSegment>>],
        epoch: u64,
        center: [f32; 2],
        scale_pt: f32,
        exposure: f32,
    ) -> Result<(), String> {
        let vp = info.viewport_in_pixels();
        let w = vp.width_px.max(1);
        let h = vp.height_px.max(1);
        let ppp = info.pixels_per_point.max(0.5);
        let scale_px = scale_pt * ppp;

        // SAFETY: callback runs on owning GL context. Backup restores all GL state on exit.
        unsafe {
            let backup = GlStateBackup::save(gl);
            let res = match &mut self.res {
                Some(r) => r,
                slot => slot.insert(Resources::new(gl)?),
            };
            let result = res.render(
                gl, info, w, h, ppp, center, scale_px, exposure, epoch, batches,
            );
            backup.restore(gl);
            result
        }
    }
}

struct Resources {
    splat_prog: glow::Program,
    splat_u_vp: Option<glow::UniformLocation>,
    splat_u_center: Option<glow::UniformLocation>,
    splat_u_scale: Option<glow::UniformLocation>,
    splat_u_ppp: Option<glow::UniformLocation>,
    splat_vao: glow::VertexArray,

    blur_prog: glow::Program,
    blur_u_tex: Option<glow::UniformLocation>,
    blur_u_dir: Option<glow::UniformLocation>,
    blur_u_texel: Option<glow::UniformLocation>,
    blur_u_scale: Option<glow::UniformLocation>,

    comp_prog: glow::Program,
    comp_u_hdr: Option<glow::UniformLocation>,
    comp_u_b1: Option<glow::UniformLocation>,
    comp_u_b2: Option<glow::UniformLocation>,
    comp_u_b3: Option<glow::UniformLocation>,
    comp_u_exp: Option<glow::UniformLocation>,
    comp_u_bloom: Option<glow::UniformLocation>,
    quad_vao: glow::VertexArray,

    use_f32: bool,
    hdr: Option<TargetTex>,
    bloom: Option<[(TargetTex, TargetTex); 3]>,
    epoch: u64,
    vbos: Vec<VboBatch>,
    last_key: Option<CacheKey>,
    drawn_batches: usize,
}

impl Resources {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        // SAFETY: owns current GL context; deletes partial handles on any failure.
        unsafe {
            let hdr_str = if gl.version().is_embedded {
                "#version 300 es\nprecision highp float;"
            } else {
                "#version 330 core"
            };
            let splat_prog = compile_program(
                gl,
                &format!("{hdr_str}\n{SPLAT_VERT}"),
                &format!("{hdr_str}\n{SPLAT_FRAG}"),
            )?;
            let blur_prog = compile_program(
                gl,
                &format!("{hdr_str}\n{FULLSCREEN_VERT}"),
                &format!("{hdr_str}\n{BLUR_FRAG}"),
            )
            .inspect_err(|_| gl.delete_program(splat_prog))?;
            let comp_prog = compile_program(
                gl,
                &format!("{hdr_str}\n{FULLSCREEN_VERT}"),
                &format!("{hdr_str}\n{COMP_FRAG}"),
            )
            .inspect_err(|_| {
                gl.delete_program(blur_prog);
                gl.delete_program(splat_prog);
            })?;
            let splat_vao = gl.create_vertex_array().inspect_err(|_| {
                gl.delete_program(comp_prog);
                gl.delete_program(blur_prog);
                gl.delete_program(splat_prog);
            })?;
            let quad_vao = gl.create_vertex_array().inspect_err(|_| {
                gl.delete_vertex_array(splat_vao);
                gl.delete_program(comp_prog);
                gl.delete_program(blur_prog);
                gl.delete_program(splat_prog);
            })?;

            Ok(Self {
                splat_u_vp: gl.get_uniform_location(splat_prog, "u_vp"),
                splat_u_center: gl.get_uniform_location(splat_prog, "u_center"),
                splat_u_scale: gl.get_uniform_location(splat_prog, "u_scale"),
                splat_u_ppp: gl.get_uniform_location(splat_prog, "u_ppp"),
                splat_prog,
                splat_vao,

                blur_u_tex: gl.get_uniform_location(blur_prog, "u_tex"),
                blur_u_dir: gl.get_uniform_location(blur_prog, "u_dir"),
                blur_u_texel: gl.get_uniform_location(blur_prog, "u_texel"),
                blur_u_scale: gl.get_uniform_location(blur_prog, "u_scale"),
                blur_prog,

                comp_u_hdr: gl.get_uniform_location(comp_prog, "u_hdr"),
                comp_u_b1: gl.get_uniform_location(comp_prog, "u_b1"),
                comp_u_b2: gl.get_uniform_location(comp_prog, "u_b2"),
                comp_u_b3: gl.get_uniform_location(comp_prog, "u_b3"),
                comp_u_exp: gl.get_uniform_location(comp_prog, "u_exp"),
                comp_u_bloom: gl.get_uniform_location(comp_prog, "u_bloom"),
                comp_prog,
                quad_vao,

                use_f32: true,
                hdr: None,
                bloom: None,
                epoch: 0,
                vbos: Vec::new(),
                last_key: None,
                drawn_batches: 0,
            })
        }
    }

    unsafe fn ensure_targets(&mut self, gl: &glow::Context, w: i32, h: i32) -> Result<(), String> {
        let resize = self.hdr.as_ref().is_none_or(|t| t.w != w || t.h != h);
        if !resize {
            return Ok(());
        }
        // SAFETY: caller owns current GL context.
        unsafe {
            if let Some(old) = self.hdr.take() {
                old.destroy(gl);
            }
            if let Some(levels) = self.bloom.take() {
                for (a, b) in levels {
                    a.destroy(gl);
                    b.destroy(gl);
                }
            }
            let hdr = match TargetTex::new(gl, w, h, self.use_f32) {
                Ok(t) => t,
                Err(_) if self.use_f32 => {
                    self.use_f32 = false;
                    TargetTex::new(gl, w, h, false)?
                }
                Err(e) => return Err(e),
            };
            let lw = |shift: u32| (w >> shift).max(1);
            let lh = |shift: u32| (h >> shift).max(1);
            let b1a = TargetTex::new(gl, lw(1), lh(1), false)?;
            let b1b = TargetTex::new(gl, lw(1), lh(1), false)?;
            let b2a = TargetTex::new(gl, lw(2), lh(2), false)?;
            let b2b = TargetTex::new(gl, lw(2), lh(2), false)?;
            let b3a = TargetTex::new(gl, lw(3), lh(3), false)?;
            let b3b = TargetTex::new(gl, lw(3), lh(3), false)?;
            self.hdr = Some(hdr);
            self.bloom = Some([(b1a, b1b), (b2a, b2b), (b3a, b3b)]);
            self.last_key = None;
            self.drawn_batches = 0;
        }
        Ok(())
    }

    unsafe fn sync_vbos(
        &mut self,
        gl: &glow::Context,
        epoch: u64,
        batches: &[Arc<Vec<GlowSegment>>],
    ) -> Result<(), String> {
        // SAFETY: caller retains owning current GL context.
        unsafe {
            if self.epoch != epoch {
                for b in self.vbos.drain(..) {
                    gl.delete_buffer(b.vbo);
                }
                self.epoch = epoch;
                self.last_key = None;
                self.drawn_batches = 0;
            }
            while self.vbos.len() > batches.len() {
                if let Some(b) = self.vbos.pop() {
                    gl.delete_buffer(b.vbo);
                }
            }
            for (idx, segs) in batches.iter().enumerate() {
                let ptr = Arc::as_ptr(segs) as usize;
                let unchanged = self.vbos.get(idx).is_some_and(|v| v.ptr == ptr);
                if unchanged {
                    continue;
                }
                let vbo = if let Some(existing) = self.vbos.get(idx) {
                    existing.vbo
                } else {
                    gl.create_buffer()?
                };
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
                let bytes = std::slice::from_raw_parts(
                    segs.as_ptr().cast::<u8>(),
                    std::mem::size_of_val(segs.as_slice()),
                );
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
                let err = gl.get_error();
                if err != glow::NO_ERROR {
                    if idx >= self.vbos.len() {
                        gl.delete_buffer(vbo);
                    }
                    return Err(format!("Glow VBO upload failed: GL {err:#x}"));
                }
                let entry = VboBatch {
                    ptr,
                    vbo,
                    count: segs.len() as i32,
                };
                if idx < self.vbos.len() {
                    self.vbos[idx] = entry;
                    self.drawn_batches = self.drawn_batches.min(idx);
                } else {
                    self.vbos.push(entry);
                }
            }
        }
        Ok(())
    }

    #[expect(clippy::too_many_arguments)]
    unsafe fn render(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
        w: i32,
        h: i32,
        ppp: f32,
        center: [f32; 2],
        scale_px: f32,
        exposure: f32,
        epoch: u64,
        batches: &[Arc<Vec<GlowSegment>>],
    ) -> Result<(), String> {
        let prev_fbo;
        // SAFETY: GL context is current and state is backed up by caller.
        unsafe {
            prev_fbo = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            self.ensure_targets(gl, w, h)?;
            self.sync_vbos(gl, epoch, batches)?;

            let key = CacheKey {
                epoch,
                center_x: center[0].to_bits(),
                center_y: center[1].to_bits(),
                scale: scale_px.to_bits(),
                ppp: ppp.to_bits(),
                w,
                h,
            };
            let hdr = self.hdr.as_ref().ok_or("Missing HDR target")?;
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);

            if self.last_key != Some(key) {
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(hdr.fbo));
                gl.viewport(0, 0, hdr.w, hdr.h);
                gl.clear_color(0.0, 0.0, 0.0, 0.0);
                gl.clear(glow::COLOR_BUFFER_BIT);
                self.drawn_batches = 0;
                self.last_key = Some(key);
            }

            if self.drawn_batches < self.vbos.len() {
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(hdr.fbo));
                gl.viewport(0, 0, hdr.w, hdr.h);
                gl.enable(glow::BLEND);
                gl.blend_func(glow::ONE, glow::ONE);
                gl.use_program(Some(self.splat_prog));
                gl.uniform_2_f32(self.splat_u_vp.as_ref(), w as f32, h as f32);
                gl.uniform_2_f32(self.splat_u_center.as_ref(), center[0], center[1]);
                gl.uniform_1_f32(self.splat_u_scale.as_ref(), scale_px);
                gl.uniform_1_f32(self.splat_u_ppp.as_ref(), ppp);
                gl.bind_vertex_array(Some(self.splat_vao));
                let stride = std::mem::size_of::<GlowSegment>() as i32;
                for batch in &self.vbos[self.drawn_batches..] {
                    gl.bind_buffer(glow::ARRAY_BUFFER, Some(batch.vbo));
                    gl.vertex_attrib_pointer_f32(0, 4, glow::FLOAT, false, stride, 0);
                    gl.vertex_attrib_pointer_f32(1, 4, glow::FLOAT, false, stride, 16);
                    gl.enable_vertex_attrib_array(0);
                    gl.enable_vertex_attrib_array(1);
                    gl.vertex_attrib_divisor(0, 1);
                    gl.vertex_attrib_divisor(1, 1);
                    gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, batch.count);
                }
                self.drawn_batches = self.vbos.len();
            }

            // Downsample + separable 9-tap bloom pyramid.
            let bloom = self.bloom.as_ref().ok_or("Missing bloom pyramid")?;
            gl.disable(glow::BLEND);
            gl.use_program(Some(self.blur_prog));
            gl.bind_vertex_array(Some(self.quad_vao));
            gl.active_texture(glow::TEXTURE0);
            gl.uniform_1_i32(self.blur_u_tex.as_ref(), 0);
            let mut src_tex = hdr.tex;
            let mut src_w = hdr.w;
            let mut src_h = hdr.h;
            for (level, (ping, pong)) in bloom.iter().enumerate() {
                let gain = if level == 0 { exposure } else { 1.0 };
                // Horizontal blur + downsample into ping.
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(ping.fbo));
                gl.viewport(0, 0, ping.w, ping.h);
                gl.bind_texture(glow::TEXTURE_2D, Some(src_tex));
                gl.uniform_2_f32(self.blur_u_dir.as_ref(), 1.0, 0.0);
                gl.uniform_2_f32(
                    self.blur_u_texel.as_ref(),
                    1.0 / src_w as f32,
                    1.0 / src_h as f32,
                );
                gl.uniform_1_f32(self.blur_u_scale.as_ref(), gain);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);

                // Vertical blur from ping -> pong.
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(pong.fbo));
                gl.viewport(0, 0, pong.w, pong.h);
                gl.bind_texture(glow::TEXTURE_2D, Some(ping.tex));
                gl.uniform_2_f32(self.blur_u_dir.as_ref(), 0.0, 1.0);
                gl.uniform_2_f32(
                    self.blur_u_texel.as_ref(),
                    1.0 / ping.w as f32,
                    1.0 / ping.h as f32,
                );
                gl.uniform_1_f32(self.blur_u_scale.as_ref(), 1.0);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);

                src_tex = pong.tex;
                src_w = pong.w;
                src_h = pong.h;
            }

            // Final composite + filmic tone map additively onto egui target FBO.
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, prev_fbo);
            let vp = info.viewport_in_pixels();
            let clip = info.clip_rect_in_pixels();
            gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(
                clip.left_px,
                clip.from_bottom_px,
                clip.width_px,
                clip.height_px,
            );
            gl.enable(glow::BLEND);
            gl.blend_func_separate(glow::ONE, glow::ONE, glow::ZERO, glow::ONE);
            gl.use_program(Some(self.comp_prog));
            gl.bind_vertex_array(Some(self.quad_vao));

            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(hdr.tex));
            gl.uniform_1_i32(self.comp_u_hdr.as_ref(), 0);

            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(bloom[0].1.tex));
            gl.uniform_1_i32(self.comp_u_b1.as_ref(), 1);

            gl.active_texture(glow::TEXTURE2);
            gl.bind_texture(glow::TEXTURE_2D, Some(bloom[1].1.tex));
            gl.uniform_1_i32(self.comp_u_b2.as_ref(), 2);

            gl.active_texture(glow::TEXTURE3);
            gl.bind_texture(glow::TEXTURE_2D, Some(bloom[2].1.tex));
            gl.uniform_1_i32(self.comp_u_b3.as_ref(), 3);

            gl.uniform_1_f32(self.comp_u_exp.as_ref(), exposure);
            gl.uniform_1_f32(self.comp_u_bloom.as_ref(), BLOOM_STRENGTH);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
        Ok(())
    }

    unsafe fn destroy(self, gl: &glow::Context) {
        // SAFETY: caller owns current GL context.
        unsafe {
            for b in self.vbos {
                gl.delete_buffer(b.vbo);
            }
            if let Some(h) = self.hdr {
                h.destroy(gl);
            }
            if let Some(levels) = self.bloom {
                for (a, b) in levels {
                    a.destroy(gl);
                    b.destroy(gl);
                }
            }
            gl.delete_vertex_array(self.splat_vao);
            gl.delete_vertex_array(self.quad_vao);
            gl.delete_program(self.splat_prog);
            gl.delete_program(self.blur_prog);
            gl.delete_program(self.comp_prog);
        }
    }
}

unsafe fn compile_program(
    gl: &glow::Context,
    vert_src: &str,
    frag_src: &str,
) -> Result<glow::Program, String> {
    // SAFETY: caller retains current GL context.
    unsafe {
        let prog = gl.create_program()?;
        let compile = |kind, src| -> Result<glow::Shader, String> {
            let sh = gl.create_shader(kind)?;
            gl.shader_source(sh, src);
            gl.compile_shader(sh);
            if !gl.get_shader_compile_status(sh) {
                let log = gl.get_shader_info_log(sh);
                gl.delete_shader(sh);
                return Err(format!("Glow shader compile error: {log}"));
            }
            Ok(sh)
        };
        let vs = match compile(glow::VERTEX_SHADER, vert_src) {
            Ok(s) => s,
            Err(e) => {
                gl.delete_program(prog);
                return Err(e);
            }
        };
        let fs = match compile(glow::FRAGMENT_SHADER, frag_src) {
            Ok(s) => s,
            Err(e) => {
                gl.delete_shader(vs);
                gl.delete_program(prog);
                return Err(e);
            }
        };
        gl.attach_shader(prog, vs);
        gl.attach_shader(prog, fs);
        gl.link_program(prog);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !gl.get_program_link_status(prog) {
            let log = gl.get_program_info_log(prog);
            gl.delete_program(prog);
            return Err(format!("Glow shader link error: {log}"));
        }
        Ok(prog)
    }
}

const SPLAT_VERT: &str = r#"
layout(location = 0) in vec4 a_ab;
layout(location = 1) in vec4 a_rgb_w;

uniform vec2 u_vp;
uniform vec2 u_center;
uniform float u_scale;
uniform float u_ppp;

flat out vec2 v_pa;
flat out vec2 v_dir;
flat out float v_len;
flat out vec3 v_color;
flat out float v_radius;

void main() {
    vec2 pa = vec2(
        0.5 * u_vp.x + (a_ab.x - u_center.x) * u_scale,
        0.5 * u_vp.y - (a_ab.y - u_center.y) * u_scale
    );
    vec2 pb = vec2(
        0.5 * u_vp.x + (a_ab.z - u_center.x) * u_scale,
        0.5 * u_vp.y - (a_ab.w - u_center.y) * u_scale
    );
    vec2 d = pb - pa;
    float len = length(d);
    vec2 dir = (len > 1e-4) ? (d / len) : vec2(1.0, 0.0);
    vec2 n = vec2(-dir.y, dir.x);
    float radius = max(abs(a_rgb_w.w) * u_ppp, 0.75);
    float pad = radius * 3.0 + 1.5;

    float sx = (gl_VertexID >= 2) ? (len + pad) : -pad;
    float sy = ((gl_VertexID & 1) == 1) ? pad : -pad;
    vec2 px = pa + dir * sx + n * sy;
    gl_Position = vec4((px / u_vp) * 2.0 - 1.0, 0.0, 1.0);

    float gain = (a_rgb_w.w < 0.0) ? (u_ppp * 2.5) : u_scale;
    float norm_const = 0.79788456 / radius;
    v_pa = pa;
    v_dir = dir;
    v_len = len;
    v_color = a_rgb_w.rgb * (gain * norm_const);
    v_radius = radius;
}
"#;

const SPLAT_FRAG: &str = r#"
flat in vec2 v_pa;
flat in vec2 v_dir;
flat in float v_len;
flat in vec3 v_color;
flat in float v_radius;

out vec4 frag_color;

void main() {
    vec2 rel = gl_FragCoord.xy - v_pa;
    float t = dot(rel, v_dir);
    float d = rel.x * (-v_dir.y) + rel.y * v_dir.x;
    float along = smoothstep(-0.5, 0.5, t) * smoothstep(v_len + 0.5, v_len - 0.5, t);
    float q = d / v_radius;
    float u = 2.0 * q * q;
    float w = (u < 18.0) ? (along * exp(-u)) : 0.0;
    frag_color = vec4(v_color * w, 0.0);
}
"#;

const FULLSCREEN_VERT: &str = r#"
out vec2 v_uv;
void main() {
    vec2 pos = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
    v_uv = 0.5 * pos + 0.5;
    gl_Position = vec4(pos, 0.0, 1.0);
}
"#;

const BLUR_FRAG: &str = r#"
in vec2 v_uv;
uniform sampler2D u_tex;
uniform vec2 u_dir;
uniform vec2 u_texel;
uniform float u_scale;
out vec4 frag_color;

void main() {
    const float W0 = 0.227027;
    const float W1 = 0.1945946;
    const float W2 = 0.1216216;
    const float W3 = 0.054054;
    const float W4 = 0.016216;
    vec3 sum = texture(u_tex, v_uv).rgb * W0;
    sum += (texture(u_tex, v_uv + u_dir * u_texel * 1.0).rgb + texture(u_tex, v_uv - u_dir * u_texel * 1.0).rgb) * W1;
    sum += (texture(u_tex, v_uv + u_dir * u_texel * 2.0).rgb + texture(u_tex, v_uv - u_dir * u_texel * 2.0).rgb) * W2;
    sum += (texture(u_tex, v_uv + u_dir * u_texel * 3.0).rgb + texture(u_tex, v_uv - u_dir * u_texel * 3.0).rgb) * W3;
    sum += (texture(u_tex, v_uv + u_dir * u_texel * 4.0).rgb + texture(u_tex, v_uv - u_dir * u_texel * 4.0).rgb) * W4;
    frag_color = vec4(max(sum * u_scale, vec3(0.0)), 0.0);
}
"#;

const COMP_FRAG: &str = r#"
in vec2 v_uv;
uniform sampler2D u_hdr;
uniform sampler2D u_b1;
uniform sampler2D u_b2;
uniform sampler2D u_b3;
uniform float u_exp;
uniform float u_bloom;
out vec4 frag_color;

vec3 linear_to_srgb(vec3 c) {
    c = clamp(c, vec3(0.0), vec3(1.0));
    vec3 lo = c * 12.92;
    vec3 hi = 1.055 * pow(max(c, vec3(0.0031308)), vec3(1.0 / 2.4)) - 0.055;
    return mix(lo, hi, step(vec3(0.0031308), c));
}

void main() {
    vec3 base = max(texture(u_hdr, v_uv).rgb * u_exp, vec3(0.0));
    vec3 bloom = 0.55 * max(texture(u_b1, v_uv).rgb, vec3(0.0))
               + 0.30 * max(texture(u_b2, v_uv).rgb, vec3(0.0))
               + 0.15 * max(texture(u_b3, v_uv).rgb, vec3(0.0));
    vec3 hdr = base + u_bloom * bloom;
    float l = dot(hdr, vec3(0.2126, 0.7152, 0.0722));
    if (l <= 1e-7) {
        frag_color = vec4(0.0);
        return;
    }
    float mapped_l = l / (1.0 + l);
    vec3 scaled = hdr * (mapped_l / l);
    float desat = clamp((l - 1.5) / (l + 3.5), 0.0, 0.75);
    vec3 color = mix(scaled, vec3(mapped_l), desat);
    frag_color = vec4(linear_to_srgb(color), 0.0);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_exposure_preserves_sample_normalized_values() {
        let settled = 1.0 / 65_536.0;
        assert_eq!(sanitize_exposure(settled), settled);
        assert_eq!(sanitize_exposure(-1.0), 0.0);
        assert_eq!(sanitize_exposure(f32::NAN), 0.0);
    }
}
