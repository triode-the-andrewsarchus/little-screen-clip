use super::{artwork::*, graph::*};
use crate::BackgroundJobs;
use egui::{Context, Ui};
use image::{DynamicImage, ImageFormat, RgbaImage};
use little_clip_core::{
    file_source::{create_file_in, read_file_snapshot},
    jobs::task::Task,
    kernel_interface::create_content_directory,
};
use std::{io::Cursor, path::PathBuf, sync::atomic::AtomicBool, time::Duration};

pub enum Loaded {
    Art(Artwork),
    Graph(Graph),
    Saved,
    Cancelled,
}
fn load(ctx: &Context, path: PathBuf) -> Result<Loaded, String> {
    if path.extension().is_some_and(|s| s == "json") {
        return Graph::load(&read_file_snapshot(&path, 512 * 1024)?).map(Loaded::Graph);
    }
    Ok(Loaded::Art(Artwork::new(
        ctx,
        decode(&read_file_snapshot(&path, 64 * 1024 * 1024)?, None)?,
    )))
}
fn choose_file(ctx: &Context, cancel: &AtomicBool) -> Result<Loaded, String> {
    use std::os::unix::ffi::OsStringExt;
    let output = little_clip_core::CommandRequest::new("zenity")
        .args(["--file-selection", "--title=Open image or palette"])
        .timeout(Duration::from_secs(600))
        .max_output_bytes(16 * 1024)
        .die_with_parent()
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if output.status.code() == Some(1) {
        return Ok(Loaded::Cancelled);
    }
    if !output.status.success() || output.stdout_truncated {
        return Err("File chooser failed. Drop an image or enter its path instead.".into());
    }
    let mut bytes = output.stdout;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    load(ctx, std::ffi::OsString::from_vec(bytes).into())
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Format {
    #[default]
    Image,
    Strip,
    Project,
    Gimp,
}
fn png(img: RgbaImage) -> Result<Vec<u8>, String> {
    let mut data = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut data, ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(data.into_inner())
}
impl Format {
    fn encode(
        self,
        graph: &Graph,
        map: &Mapping,
        img: &RgbaImage,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, String> {
        match self {
            Self::Project => serde_json::to_vec_pretty(graph).map_err(|e| e.to_string()),
            Self::Image => png(map.apply(img, cancel)?),
            Self::Strip => png(RgbaImage::from_fn(map.colors.len() as u32, 1, |x, _| {
                let [r, g, b] = map.colors[x as usize];
                image::Rgba([r, g, b, 255])
            })),
            Self::Gimp => {
                let mut text = String::from("GIMP Palette\nName: Little Screen Clip\n#\n");
                for [r, g, b] in &map.colors {
                    text.push_str(&format!("{r:3} {g:3} {b:3}\t#{r:02X}{g:02X}{b:02X}\n"));
                }
                Ok(text.into_bytes())
            }
        }
    }
}
#[derive(Default)]
pub struct Files {
    job: Option<Task<Result<Loaded, String>>>,
    saving: bool,
    path: String,
    export: bool,
    format: Format,
    notice: String,
}
impl Files {
    fn start(&mut self, run: impl FnOnce(&AtomicBool) -> Result<Loaded, String> + Send + 'static) {
        self.notice.clear();
        self.job = Some(Task::start_unbounded(BackgroundJobs::global(), run));
    }
    pub fn open_path(&mut self, ctx: &Context, path: PathBuf) {
        if self.saving {
            self.notice = "Wait for the export to finish before dropping an image".into();
            return;
        }
        let ctx = ctx.clone();
        self.start(move |_| load(&ctx, path));
    }
    fn reference(&mut self, ctx: &Context, reference: Reference) {
        let ctx = ctx.clone();
        self.start(move |_| {
            Ok(Loaded::Art(Artwork::prepare(
                &ctx,
                reference.image()?,
                Some(reference),
            )))
        });
    }
    pub fn initial(&mut self, ui: &mut Ui) {
        if self.job.is_none() {
            if self.notice.is_empty() || ui.button("Retry").clicked() {
                self.reference(ui.ctx(), Reference::Synth);
            } else {
                ui.label(&self.notice);
            }
        }
        ui.spinner();
    }
    pub fn saving(&self) -> bool {
        self.saving
    }
    pub fn poll(&mut self, ctx: &Context) -> Option<Loaded> {
        let job = self.job.as_ref()?;
        let Some(result) = job.poll() else {
            if self.saving && ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            ctx.request_repaint_after(Duration::from_millis(25));
            return None;
        };
        self.job = None;
        self.saving = false;
        match result.map_err(|e| e.to_string()).and_then(|v| v) {
            Ok(Loaded::Saved) => self.notice = "Saved".into(),
            Ok(Loaded::Cancelled) => return None,
            Ok(v) => return Some(v),
            Err(e) => self.notice = e,
        }
        None
    }
    pub fn references(&mut self, ui: &mut Ui, art: &Artwork) {
        ui.horizontal_wrapped(|ui| {
            if ui.available_width() >= 350. {
                ui.strong("Reference");
            }
            for (source, name) in [
                (Reference::Synth, "Synth"),
                (Reference::Pedals, "Pedals"),
                (Reference::Cat, "Cat"),
            ] {
                let selected = art.reference == Some(source);
                if ui
                    .add_enabled(self.job.is_none(), egui::Button::selectable(selected, name))
                    .clicked()
                    && !selected
                {
                    self.reference(ui.ctx(), source);
                }
            }
            let chooser = self.job.is_none() && clip_studios::ui_ext::is_zenity_available();
            if ui
                .add_enabled(chooser, egui::Button::new("Open…"))
                .on_hover_text("Choose an image or palette JSON, or drop a file here.")
                .on_disabled_hover_text(
                    "Drop a file or enter a path below. The chooser requires Zenity.",
                )
                .clicked()
            {
                let ctx = ui.ctx().clone();
                self.start(move |cancel| choose_file(&ctx, cancel));
            }
        });
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        item: Option<&crate::ClipItem>,
        graph: &Graph,
        map: &Mapping,
        art: &Artwork,
    ) {
        let busy = self.job.is_some();
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.export, false, "Import");
                ui.selectable_value(&mut self.export, true, "Export");
                ui.separator();
                if self.export {
                    self.output(ui, graph, map, art);
                } else {
                    self.input(ui, item);
                }
                if busy {
                    ui.spinner();
                }
            });
        });
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }
    }
    fn input(&mut self, ui: &mut Ui, item: Option<&crate::ClipItem>) {
        let ctx = ui.ctx().clone();
        let edit = ui.add(
            egui::TextEdit::singleline(&mut self.path)
                .desired_width(250.)
                .hint_text("Drop image / JSON or enter path"),
        );
        let open = ui.button("Load").clicked()
            || edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let item = item.filter(|i| i.is_image());
        let left = ui
            .add_enabled(item.is_some(), egui::Button::new("Left hand"))
            .on_hover_text("Use the clipboard image")
            .clicked();
        if self.job.is_some() {
            return;
        }
        if open {
            self.open_path(&ctx, PathBuf::from(self.path.trim()));
        } else if left && let Some(item) = item.cloned() {
            self.start(move |_| {
                let (bytes, mime, _) = item.resolve_image_data().ok_or("Image unavailable")?;
                Ok(Loaded::Art(Artwork::new(
                    &ctx,
                    decode(&bytes, Some(&mime))?,
                )))
            });
        }
    }
    fn output(&mut self, ui: &mut Ui, graph: &Graph, map: &Mapping, art: &Artwork) {
        for (format, title) in [
            (Format::Image, "Art PNG"),
            (Format::Strip, "Strip PNG"),
            (Format::Project, "Nodes JSON"),
            (Format::Gimp, "GPL"),
        ] {
            ui.selectable_value(&mut self.format, format, title);
        }
        ui.add(
            egui::TextEdit::singleline(&mut self.path)
                .desired_width(235.)
                .hint_text("New absolute file path"),
        );
        if !ui.button("Save").clicked() {
            return;
        }
        let path = PathBuf::from(self.path.trim());
        if !path.is_absolute() || path.file_name().is_none() {
            self.notice = "Enter an absolute file path".into();
            return;
        }
        let (format, graph, map, img) = (self.format, graph.clone(), map.clone(), art.full.clone());
        self.saving = true;
        self.start(move |cancel| {
            let dir = create_content_directory(path.parent().ok_or("Missing folder")?)
                .map_err(|e| e.to_string())?;
            let bytes = format.encode(&graph, &map, &img, cancel)?;
            create_file_in(&path, &bytes, &dir)?;
            Ok(Loaded::Saved)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exports_reopen_with_palette_order_and_alpha_intact() {
        let graph = Graph::from_colors(vec![[0; 3], [255; 3]]);
        let map = Mapping {
            colors: graph.colors(),
            method: little_clip_ops::creative_fx::DitherMethod::None,
        };
        let src = RgbaImage::from_raw(2, 1, vec![23, 30, 29, 81, 230, 217, 240, 0]).unwrap();
        let encode = |f: Format| {
            f.encode(&graph, &map, &src, &AtomicBool::new(false))
                .unwrap()
        };
        assert_eq!(
            decode(&encode(Format::Image), None).unwrap().as_raw(),
            &[0, 0, 0, 81, 255, 255, 255, 0]
        );
        assert_eq!(
            decode(&encode(Format::Strip), None).unwrap().as_raw(),
            &[0, 0, 0, 255, 255, 255, 255, 255]
        );
        assert_eq!(Graph::load(&encode(Format::Project)).unwrap(), graph);
        assert!(
            String::from_utf8(encode(Format::Gimp))
                .unwrap()
                .contains("#FFFFFF")
        );
    }
}
