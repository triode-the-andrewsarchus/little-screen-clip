//! One desktop URI target for the visible tool. Never dispatch a previous
//! tab's unfinished drop to a new destination.
mod wayland_drop;

use super::{Category, Tools};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Duration};

#[derive(Copy, Clone, PartialEq)]
pub(super) enum Destination {
    Palette,
    Composition,
    Optics,
    SpeakerProject,
    ImageTool(usize),
    Hashes,
    DrumRecording,
    KeyboardConfig,
}

/// Paint above the current frame so a drag never moves the target. Use an
/// opaque caption because the source may contain any combination of colors.
pub(super) fn drop_overlay(ui: &egui::Ui, area: egui::Rect, message: &str) {
    use egui::{Color32, Rect, StrokeKind, TextStyle, vec2};
    let rect = area.intersect(ui.clip_rect());
    if !rect.is_positive() {
        return;
    }
    let p = ui.painter_at(rect);
    let selection = ui.visuals().selection;
    p.rect_filled(rect, 6., Color32::from_black_alpha(115));
    p.rect_stroke(rect, 6., (3., selection.bg_fill), StrokeKind::Inside);
    let label = p.layout(
        message.to_owned(),
        TextStyle::Button.resolve(ui.style()),
        selection.stroke.color,
        (rect.width() - 48.).max(30.),
    );
    let card = Rect::from_center_size(rect.center(), label.size());
    p.rect_filled(card.expand2(vec2(14., 9.)), 6., selection.bg_fill);
    p.galley(card.min, label, selection.stroke.color);
}

#[derive(Default)]
pub(super) struct Drops {
    target: Option<wayland_drop::Target>,
    owner: Option<Destination>,
}
impl Drops {
    fn receive(
        &mut self,
        ctx: &egui::Context,
        owner: Option<Destination>,
    ) -> (Option<PathBuf>, bool) {
        if self.owner != owner
            && let Some(target) = self.target.as_mut()
        {
            target.retire();
        }
        self.owner = owner;
        let native = self
            .target
            .as_mut()
            .and_then(|target| target.poll(ctx, owner.is_some()));
        if owner.is_none() {
            return (None, false);
        }
        let hovered = self.target.as_ref().is_some_and(|t| t.hovering())
            || ctx.input(|i| !i.raw.hovered_files.is_empty());
        let path = native
            .or_else(|| ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned())));
        (path, hovered)
    }
}

impl Tools {
    pub(crate) fn attach(&mut self, cc: &eframe::CreationContext<'_>) {
        self.drops.target = wayland_drop::Target::new(cc);
        if let Some((gl, _)) = cc.gl.as_ref().zip(cc.get_proc_address.as_deref()) {
            self.model_gpu = Some(clip_studios::model3d_view::GpuRuntime::install(
                &cc.egui_ctx,
                gl,
            ));
            self.globe_gpu = Some(clip_studios::geography::Runtime::install(&cc.egui_ctx, gl));
            self.optics_glow = Some(super::science::GlowGpuRuntime::install(&cc.egui_ctx, gl));
        }
    }
    pub(crate) fn release_gpu(&mut self, gl: Option<&eframe::glow::Context>) {
        if let (Some(runtime), Some(gl)) = (self.model_gpu.take(), gl) {
            // SAFETY: eframe holds the workbench context current through on_exit.
            unsafe { runtime.destroy(gl) };
        }
        if let (Some(mut runtime), Some(gl)) = (self.globe_gpu.take(), gl) {
            // SAFETY: eframe retains the owning GL context as current during on_exit.
            unsafe { runtime.destroy(gl) };
        }
        if let (Some(mut runtime), Some(gl)) = (self.optics_glow.take(), gl) {
            // SAFETY: eframe retains the owning GL context as current during on_exit.
            unsafe { runtime.destroy(gl) };
        }
    }
    pub(crate) fn poll_files(&mut self, ctx: &egui::Context, visible: Option<Category>) {
        let owner = match visible.filter(|_| !self.finder.open && !self.art.capturing()) {
            Some(Category::Art) => self.art.destination(),
            Some(Category::Science) => self
                .science
                .destination(self.selected.get(&Category::Science).copied()),
            Some(Category::Audio)
                if self.selected.get(&Category::Audio) == Some(&super::live_audio::DRUMS) =>
            {
                Some(Destination::DrumRecording)
            }
            Some(Category::Developer)
                if self.selected.get(&Category::Developer)
                    == Some(&super::developer::HASH_PAGE) =>
            {
                Some(Destination::Hashes)
            }
            Some(Category::Hardware)
                if self.selected.get(&Category::Hardware).copied().unwrap_or(0) == 0 =>
            {
                Some(Destination::KeyboardConfig)
            }
            _ => None,
        };
        let (mut path, hovered) = self.drops.receive(ctx, owner);
        if owner == Some(Destination::DrumRecording) {
            self.audio.drum_recording(path.take(), hovered);
        }
        if owner == Some(Destination::Hashes) {
            self.developer.hash_drop(path.take(), hovered);
        }
        if owner == Some(Destination::KeyboardConfig) {
            self.hardware.keyboard_drop(ctx, path.take(), hovered);
        }
        self.science.poll_files(ctx, owner, &mut path, hovered);
        self.art.poll_studio(ctx, owner, path, hovered);
    }
}

pub(super) fn choose_file(args: &[&str], cancel: &AtomicBool) -> Result<Option<PathBuf>, String> {
    file_selection(args, cancel)?.map(absolute_file).transpose()
}

pub(super) fn choose_files(
    title: &str,
    cancel: &AtomicBool,
) -> Result<Option<Vec<PathBuf>>, String> {
    // A record separator preserves ordinary whitespace and newlines in filenames.
    let args = [
        "--multiple",
        "--separator=\x1e",
        &format!("--title={title}"),
    ];
    file_selection(&args, cancel)?
        .map(|bytes| {
            bytes
                .split(|&b| b == 0x1e)
                .map(|part| absolute_file(part.to_vec()))
                .collect()
        })
        .transpose()
}

fn absolute_file(bytes: Vec<u8>) -> Result<PathBuf, String> {
    use std::os::unix::ffi::OsStringExt;
    let path = PathBuf::from(std::ffi::OsString::from_vec(bytes));
    if !path.is_absolute() {
        return Err(
            "File chooser returned a relative path. Enter an absolute path instead.".into(),
        );
    }
    Ok(path)
}

fn file_selection(args: &[&str], cancel: &AtomicBool) -> Result<Option<Vec<u8>>, String> {
    let output = little_clip_core::CommandRequest::new("zenity")
        .arg("--file-selection")
        .args(args.iter().copied())
        .timeout(Duration::from_secs(600))
        .max_output_bytes(16 * 1024)
        .die_with_parent()
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if output.status.code() == Some(1) {
        return Ok(None);
    }
    if !output.status.success() || output.stdout_truncated {
        return Err("File chooser failed. Enter a path below instead.".into());
    }
    let mut bytes = output.stdout;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    Ok((!bytes.is_empty()).then_some(bytes))
}
