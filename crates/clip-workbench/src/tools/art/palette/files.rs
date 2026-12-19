use super::{artwork::*, graph::*};
use crate::BackgroundJobs;
use crate::tools::file_input::choose_file;
use egui::{Context, Ui};
use image::{DynamicImage, ImageFormat, RgbaImage};
use little_clip_core::{
    file_source::{read_file_snapshot, write_new_file_in},
    jobs::task::Task,
    kernel_interface::create_content_directory,
};
use std::{
    fs::File,
    io::{Cursor, Write},
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::Duration,
};

pub enum Loaded {
    Art(Artwork),
    Graph(Graph),
    Saved(PathBuf),
    Copied(usize),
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
#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Import,
    Export,
}

#[derive(Default)]
pub struct Files {
    job: Option<Task<Result<Loaded, String>>>,
    saving: bool,
    path: String,
    panel: Option<Panel>,
    // Composition, Lighting and the image tools share one export worker.
    // Keep unfinished filenames and the last result with their own controls.
    destinations: std::collections::BTreeMap<&'static str, String>,
    export_source: Option<&'static str>,
    format: Format,
    notice: String,
}
impl Files {
    fn start(&mut self, run: impl FnOnce(&AtomicBool) -> Result<Loaded, String> + Send + 'static) {
        self.export_source = None;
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
    pub fn reference(&mut self, ctx: &Context, reference: Reference) {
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
            Ok(Loaded::Saved(path)) => self.notice = format!("Saved {}", path.display()),
            Ok(Loaded::Copied(size)) => self.notice = format!("Copied {} bytes", size),
            Ok(Loaded::Cancelled) => return None,
            Ok(v) => return Some(v),
            Err(e) => self.notice = e,
        }
        None
    }
    pub fn references(&mut self, ui: &mut Ui, art: &Artwork) {
        ui.horizontal_wrapped(|ui| self.sources(ui, art, true));
    }
    fn sources(&mut self, ui: &mut Ui, art: &Artwork, palette: bool) {
        if palette && ui.available_width() >= 350. {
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
            .on_hover_text(if palette {
                "Choose an image or palette JSON, or drop a file here."
            } else {
                "Choose an image or drop it here."
            })
            .on_disabled_hover_text("Drop a file or enter a path. The chooser requires Zenity.")
            .clicked()
        {
            let ctx = ui.ctx().clone();
            self.start(move |cancel| {
                match choose_file(
                    &[if palette {
                        "--title=Open image or palette"
                    } else {
                        "--title=Open image"
                    }],
                    cancel,
                )? {
                    Some(path) => load(&ctx, path),
                    None => Ok(Loaded::Cancelled),
                }
            });
        }
    }
    pub fn toolbar(&mut self, ui: &mut Ui) {
        for (panel, label) in [(Panel::Import, "Import"), (Panel::Export, "Export")] {
            let open = self.panel == Some(panel);
            if ui.selectable_label(open, label).clicked() {
                self.panel = (!open).then_some(panel);
            }
        }
        if self.job.is_some() {
            ui.spinner();
        }
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        item: Option<&crate::ClipItem>,
        graph: &Graph,
        method: little_clip_ops::creative_fx::DitherMethod,
        art: &Artwork,
    ) {
        if let Some(panel) = self.panel {
            ui.add_enabled_ui(self.job.is_none(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(format!("{} × {}", art.full.width(), art.full.height()));
                    match panel {
                        Panel::Import => self.input(ui, item, true),
                        Panel::Export => self.output(ui, graph, method, art),
                    }
                });
            });
        }
        self.notice_ui(ui);
    }
    pub fn poll_image(&mut self, ctx: &Context) -> Option<Artwork> {
        match self.poll(ctx) {
            Some(Loaded::Art(a)) => Some(a),
            Some(Loaded::Graph(_)) => {
                self.notice =
                    "Open a palette project in Palette maker. Choose an image here.".into();
                None
            }
            _ => None,
        }
    }
    pub fn image_input(
        &mut self,
        ui: &mut Ui,
        item: Option<&crate::ClipItem>,
        art: Option<&Artwork>,
    ) {
        if let Some(a) = art {
            self.sources(ui, a, false);
        }
        let path = self.panel == Some(Panel::Import);
        if clip_studios::ui_ext::is_zenity_available()
            && ui.selectable_label(path, "Path").clicked()
        {
            self.panel = (!path).then_some(Panel::Import);
        }
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            self.input(
                ui,
                item,
                path || !clip_studios::ui_ext::is_zenity_available(),
            );
        });
        if self.job.is_some() {
            ui.spinner();
        }
    }
    pub fn notice_ui(&mut self, ui: &mut Ui) {
        if !self.notice.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(&self.notice);
                if ui.small_button("Dismiss").clicked() {
                    self.notice.clear();
                }
            });
        }
    }
    fn input(&mut self, ui: &mut Ui, item: Option<&crate::ClipItem>, path: bool) {
        let ctx = ui.ctx().clone();
        let open = path && {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.path)
                    .desired_width(250.)
                    .hint_text("Drop a file or enter a path"),
            );
            ui.button("Load").clicked()
                || edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
        };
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
    pub fn save_image(&mut self, ui: &mut Ui, graph: &Graph, map: &Mapping, art: &Artwork) {
        if !ui
            .add_enabled(self.job.is_none(), egui::Button::new("Save PNG…"))
            .on_hover_text(format!(
                "Save the recolored image at {} × {} with the current dithering",
                art.full.width(),
                art.full.height()
            ))
            .clicked()
        {
            return;
        }
        if clip_studios::ui_ext::is_zenity_available() {
            self.save(Format::Image, None, graph, map, art);
        } else {
            self.panel = Some(Panel::Export);
            self.format = Format::Image;
            self.notice = "Enter a new PNG path under Export".into();
            ui.scroll_to_cursor(Some(egui::Align::TOP));
        }
    }
    fn output(
        &mut self,
        ui: &mut Ui,
        graph: &Graph,
        method: little_clip_ops::creative_fx::DitherMethod,
        art: &Artwork,
    ) {
        for (format, title) in [
            (Format::Image, "Recolored PNG"),
            (Format::Strip, "Strip PNG"),
            (Format::Project, "Nodes JSON"),
            (Format::Gimp, "GPL"),
        ] {
            ui.selectable_value(&mut self.format, format, title);
        }
        let destination = self.destinations.entry("palette").or_default();
        ui.add(
            egui::TextEdit::singleline(destination)
                .desired_width(235.)
                .hint_text("New absolute file path"),
        );
        if !ui.button("Save").clicked() {
            return;
        }
        let path = PathBuf::from(destination.trim());
        if !path.is_absolute() || path.file_name().is_none() {
            self.notice = "Enter an absolute file path".into();
            return;
        }
        let map = Mapping {
            colors: graph.colors(),
            method,
        };
        self.save(self.format, Some(path), graph, &map, art);
    }

    fn save(
        &mut self,
        format: Format,
        path: Option<PathBuf>,
        graph: &Graph,
        map: &Mapping,
        art: &Artwork,
    ) {
        // Snapshot the preview settings before opening the chooser.
        let (graph, map, img) = (graph.clone(), map.clone(), art.full.clone());
        self.save_file(
            path,
            "recolored.png",
            "recolored.png".into(),
            move |out, cancel| {
                let bytes = format.encode(&graph, &map, &img, cancel)?;
                out.write_all(&bytes).map_err(|e| e.to_string())
            },
        );
    }
    pub fn png_export(
        &mut self,
        ui: &mut Ui,
        name: &'static str,
        render: impl FnOnce(&AtomicBool) -> Result<RgbaImage, String> + Send + 'static,
    ) {
        self.bytes_export(ui, name, move |cancel| png(render(cancel)?));
        self.export_status(ui, &[name]);
    }
    /// Deliver a custom clipboard type on the same bounded job owner as
    /// file export. Keep the completion alive through navigation and close.
    pub fn copy_bytes(
        &mut self,
        slot: &'static str,
        mime: &'static str,
        encode: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
    ) {
        if self.job.is_some() {
            return;
        }
        self.saving = true;
        self.start(move |_| {
            let bytes = encode()?;
            little_clip_core::clipboard::copy_bytes_to_system_clipboard(&bytes, mime)
                .map_err(|e| e.to_string())?;
            Ok(Loaded::Copied(bytes.len()))
        });
        self.export_source = Some(slot);
    }

    pub fn bytes_export(
        &mut self,
        ui: &mut Ui,
        name: &'static str,
        encode: impl FnOnce(&AtomicBool) -> Result<Vec<u8>, String> + Send + 'static,
    ) {
        self.bytes_export_named(ui, name, name, encode);
    }
    pub fn bytes_export_named(
        &mut self,
        ui: &mut Ui,
        slot: &'static str,
        filename: &str,
        encode: impl FnOnce(&AtomicBool) -> Result<Vec<u8>, String> + Send + 'static,
    ) {
        self.stream_export(ui, slot, filename, move |out, cancel| {
            let bytes = encode(cancel)?;
            out.write_all(&bytes).map_err(|e| e.to_string())
        });
    }

    /// Write large images or a capture stack directly to the held
    /// staging file, sharing the same destination and completion UI.
    pub fn stream_export(
        &mut self,
        ui: &mut Ui,
        slot: &'static str,
        filename: &str,
        encode: impl FnOnce(&mut File, &AtomicBool) -> Result<(), String> + Send + 'static,
    ) {
        let kind = slot
            .rsplit_once('.')
            .map_or("file", |(_, suffix)| suffix)
            .to_ascii_uppercase();
        let chooser = clip_studios::ui_ext::is_zenity_available();
        ui.horizontal_wrapped(|ui| {
            let path = (!chooser).then(|| {
                let destination = self.destinations.entry(slot).or_default();
                ui.add(
                    egui::TextEdit::singleline(destination)
                        .id_salt(slot)
                        .desired_width(265.)
                        .hint_text(format!("New absolute {kind} path")),
                );
                PathBuf::from(destination.trim())
            });
            let allowed = self.job.is_none()
                && path
                    .as_ref()
                    .is_none_or(|p| p.is_absolute() && p.file_name().is_some());
            if ui
                .add_enabled(
                    allowed,
                    egui::Button::new(format!("Save {kind}{}", if chooser { "…" } else { "" })),
                )
                .clicked()
            {
                self.save_file(path, slot, filename.to_owned(), encode);
                self.export_source = Some(slot);
            }
        });
    }

    /// Place shared progress after a row of export actions. A long filename
    /// must not move other buttons between presses.
    pub fn export_status(&mut self, ui: &mut Ui, sources: &[&str]) {
        if self
            .export_source
            .is_some_and(|name| sources.contains(&name))
        {
            if self.saving {
                ui.spinner();
            }
            self.notice_ui(ui);
        } else if self.saving {
            ui.weak("Another file is being saved");
        }
    }
    fn save_file(
        &mut self,
        path: Option<PathBuf>,
        slot: &'static str,
        filename: String,
        encode: impl FnOnce(&mut File, &AtomicBool) -> Result<(), String> + Send + 'static,
    ) {
        self.saving = true;
        self.start(move |cancel| {
            let path = match path {
                Some(path) => path,
                None => {
                    let (_, suffix) = slot.rsplit_once('.').ok_or("Missing file extension")?;
                    let Some(mut path) = choose_file(
                        &[
                            "--save",
                            &format!("--title=Save {}", suffix.to_ascii_uppercase()),
                            &format!("--filename={filename}"),
                        ],
                        cancel,
                    )?
                    else {
                        return Ok(Loaded::Cancelled);
                    };
                    if !path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case(suffix))
                    {
                        path.as_mut_os_string().push(format!(".{suffix}"));
                    }
                    path
                }
            };
            let dir = create_content_directory(path.parent().ok_or("Missing folder")?)
                .map_err(|e| e.to_string())?;
            write_new_file_in(&path, &dir, |out| encode(out, cancel))?;
            Ok(Loaded::Saved(path))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switching_art_tools_keeps_the_export_notice_on_its_source() {
        use egui_kittest::{Harness, kittest::Queryable};

        let files = Files {
            export_source: Some("relit.png"),
            notice: "Saved result.png".into(),
            ..Default::default()
        };
        let mut h = Harness::builder().build_ui_state(
            |ui, (files, name)| files.png_export(ui, name, |_| unreachable!()),
            (files, "lighting.png"),
        );
        assert!(h.query_by_label("Saved result.png").is_none());
        h.state_mut().1 = "relit.png";
        h.run();
        h.get_by_label("Saved result.png");
        h.get_by_label("Dismiss").click();
        h.run();
        assert!(h.state().0.notice.is_empty());
    }

    #[test]
    fn image_export_dithers_the_entire_source_and_preserves_alpha() {
        let graph = Graph::from_colors(vec![[0; 3], [255; 3]]);
        let map = Mapping {
            colors: graph.colors(),
            method: little_clip_ops::creative_fx::DitherMethod::Bayer4x4,
        };
        let src = RgbaImage::from_pixel(1024, 8, image::Rgba([128, 128, 128, 76]));
        let bytes = Format::Image
            .encode(&graph, &map, &src, &AtomicBool::new(false))
            .unwrap();
        let result = decode(&bytes, Some("image/png")).unwrap();
        assert_eq!(result.dimensions(), src.dimensions());
        let colors: std::collections::HashSet<_> = result.pixels().map(|p| p.0).collect();
        assert_eq!(
            colors,
            [[0, 0, 0, 76], [255, 255, 255, 76]].into_iter().collect()
        );
    }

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
