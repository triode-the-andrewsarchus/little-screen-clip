//! The parent board retains its camera while a single attachment owns input.
mod documents;
mod package;
pub(in crate::file_manager) use package::PackageViewer;
mod paper;
use super::*;
use crate::file_manager as files;
use clip_studios::StudioSession;
use little_clip_core::{
    BackgroundJobs,
    file_format::{self, Format},
    file_source::FileSource,
    jobs::task::Task,
};
pub(in crate::file_manager) use paper::Paper;
use std::{fs::File, os::fd::AsRawFd, path::PathBuf, sync::LazyLock, time::Duration};
use tempfile::TempDir;
static JOBS: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(2, 5));

enum View {
    Opening(Task<Result<Box<View>, String>>),
    Session(Box<StudioSession>, Option<TempDir>),
    Midi(Box<crate::midi_view::MidiViewerState>),
    Reference(Box<files::reference::Viewer>),
    Mail(Box<files::mail::Viewer>),
    Font(Box<files::font_strip::viewer::Viewer>),
    Book(Box<files::ebook::Viewer>, TempDir),
    Archive(Box<files::container_preview::archive::Viewer>, TempDir),
    Analysis(Box<files::signal_view::Viewer>),
    Brushes(Box<files::brush_strip::Viewer>),
    Base(Box<files::bases::Viewer>),
    Eda(Box<files::eda::Viewer>, TempDir),
    Embroidery(Box<files::embroidery::Viewer>),
    Rack(Box<files::vcv_strip::Viewer>),
    Office(Box<clip_studios::text_preview::InlineTextPreview>),
    Map(Box<files::geography::Viewer>),
    Toolpath(Box<files::gcode::Viewer>),
    Subtitles(Box<clip_studios::text_preview::TextPreviewState>),
    Raster(
        Option<little_clip_core::ImageThumbnail>,
        Option<TextureHandle>,
    ),
    Board(Box<Viewer>),
    Paper(paper::Paper),
    Vector(Arc<clip_ui::vectors::svg::Scene>),
    Audio(
        Option<little_clip_core::ImageThumbnail>,
        Option<little_clip_core::audio::TrackerPreview>,
    ),
    Fragment(clip_studios::text_preview::MarkdownExcerptView),
    Preview,
    Error(String),
}
pub(super) struct Interaction {
    name: String,
    index: usize,
    view: View,
    plane: Plane,
    spectrum: Option<TextureHandle>,
    show_spectrum: bool,
    offline: Offline,
    sprite: files::reference::AnimationControls,
    inspector: files::reference::Inspector,
}
use files::navigation::Plane;
fn held(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

impl Interaction {
    pub(super) fn new(parent: &Viewer, index: usize, name: String) -> Self {
        let sub = match &parent.doc.nodes[index].body {
            Body::File { subpath, .. } => subpath.clone(),
            _ => String::new(),
        };
        let ancestors = parent.ancestors.clone();
        let request = name.clone();
        let view = if let Some(root) = parent.assets.resources() {
            View::Opening(Task::start(&JOBS, Duration::from_secs(45), move |token| {
                open(root, &request, &sub, ancestors, token).map(Box::new)
            }))
        } else {
            View::Preview
        };
        Self {
            name,
            index,
            view,
            plane: Default::default(),
            spectrum: None,
            show_spectrum: false,
            offline: Offline::default(),
            sprite: Default::default(),
            inspector: Default::default(),
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        if let View::Opening(task) = &self.view {
            if let Some(done) = task.poll() {
                self.view = match done {
                    Ok(Ok(v)) => *v,
                    Ok(Err(e)) => View::Error(e),
                    Err(e) => View::Error(e.to_string()),
                };
            } else {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        }
    }
    pub(super) fn show(
        &mut self,
        parent: &mut Viewer,
        ui: &mut Ui,
        palette: &AppPalette,
        copies: &mut files::preview_copy::Copies,
    ) -> bool {
        self.poll(ui.ctx());
        parent.assets.tick_player(ui.ctx(), Some(&self.name));
        let mut back = false;
        ui.horizontal(|ui| {
            back = ui.button("‹  Back to board").clicked();
            ui.weak("Esc");
            ui.separator();
            ui.add(egui::Label::new(&self.name).truncate());
            let uses_plane = match &self.view {
                View::Paper(_) | View::Vector(_) | View::Raster(..) => true,
                View::Preview => {
                    parent.assets.texture(&self.name).is_some()
                        || match parent.assets.cards.get(&self.name) {
                            Some(cards::Card::Record(record)) => record.reference().is_none(),
                            Some(_) => true,
                            None => false,
                        }
                }
                _ => false,
            };
            if uses_plane && ui.button("Fit").clicked() {
                self.plane = Plane::default()
            }
        });
        ui.separator();
        ui.push_id(("canvas-interaction", self.index), |ui| {
            match &mut self.view {
                View::Opening(_) => {
                    ui.spinner();
                }
                View::Error(e) => {
                    ui.weak(e.as_str());
                    self.inline(parent, ui, palette);
                }
                View::Session(session, _workspace) => {
                    session.tick(ui.ctx());
                    session.render(ui, palette, &mut back);
                }
                View::Midi(score) => {
                    score.tick(ui.ctx());
                    score.render_playback(ui, palette, &mut back);
                }
                View::Font(view) => {
                    view.poll(ui.ctx());
                    view.ui(ui, &mut back, palette);
                }
                View::Mail(view) => view.ui(ui, &mut back, palette),
                View::Reference(view) => view.ui(ui, &mut back, palette),
                View::Book(view, _dir) => {
                    view.poll(ui.ctx());
                    view.ui(ui, &mut back, palette);
                }
                View::Archive(view, _dir) => {
                    view.tick(ui.ctx());
                    view.ui(ui, &mut back, palette);
                }
                View::Analysis(view) => view.ui(ui, &mut back, palette, copies),
                View::Brushes(view) => view.ui(ui, &mut back, palette),
                View::Base(view) => view.ui(ui, &mut back, palette),
                View::Eda(view, _dir) => view.ui(ui, &mut back, palette),
                View::Embroidery(view) => view.ui(ui, &mut back, palette),
                View::Rack(view) => view.ui(ui, &mut back, palette),
                View::Office(text) => {
                    ui.weak("Text view · page rendering unavailable");
                    text.resize(ui.available_size().max(Vec2::splat(1.)));
                    text.show(ui, palette);
                }
                View::Toolpath(view) => view.ui(ui, &mut back, palette),
                View::Subtitles(view) => {
                    let ctx = ui.ctx().clone();
                    view.tick(&ctx);
                    view.render_ui(ui, &ctx, palette, &mut back);
                }
                View::Raster(image, texture) => {
                    if let Some(pixels) = image.take() {
                        *texture = Some(files::shelf::preview::upload_texture(
                            ui.ctx(),
                            "canvas-diagram",
                            &pixels,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                    if let Some(tex) = texture {
                        let (clip, rect) = self.plane.region(ui, tex.resolution_vec2());
                        display(ui, tex, clip, rect);
                    }
                }
                View::Map(map) => {
                    map.poll_background(ui.ctx());
                    map.ui(ui, &mut back, palette);
                }
                View::Board(child) => child.ui(ui, &mut back, palette, copies),
                View::Paper(paper) => paper.show(ui, &mut self.plane),
                View::Vector(scene) => {
                    let (clip, rect) = self.plane.region(ui, scene.size());
                    ui.painter_at(clip)
                        .rect_filled(rect, 0., egui::Color32::WHITE);
                    if scene.paint(ui, clip, rect, Default::default()).is_err() {
                        // Headless hosts have no native vector surface. Keep the
                        // board preview and the same pan and zoom transform.
                        if let Some(tex) = parent.assets.texture(&self.name) {
                            display(ui, tex, clip, rect);
                        } else if parent.assets.is_pending(&self.name) {
                            parent.assets.schedule(
                                ui.ctx(),
                                &parent.scene,
                                parent.scene.fit(clip),
                                clip,
                                Some(self.index),
                            );
                        } else {
                            ui.painter_at(clip).text(
                                clip.center(),
                                egui::Align2::CENTER_CENTER,
                                "Drawing unavailable",
                                egui::FontId::proportional(14.),
                                egui::Color32::DARK_GRAY,
                            );
                        }
                    }
                }
                View::Fragment(md) => {
                    md.tick(ui.ctx());
                    md.show(ui, ui.available_height(), palette);
                }
                View::Audio(image, tracker) => {
                    if let Some(pixels) = image.take() {
                        self.spectrum = Some(files::shelf::preview::upload_texture(
                            ui.ctx(),
                            "canvas-spectrum",
                            &pixels,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                    if let Some(tracker) = tracker {
                        crate::audio_preview::show_tracker_preview(ui, tracker);
                    }
                    self.audio(parent, ui, palette);
                }
                View::Preview => self.inline(parent, ui, palette),
            }
        });
        back || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    }
    fn schedule(&self, parent: &mut Viewer, ui: &Ui) {
        let rect = ui.available_rect_before_wrap();
        let mut view = parent.scene.fit(rect);
        let tile = parent.scene.tiles[self.index].rect;
        view.world = tile.center();
        view.scale = (rect.size() / tile.size().max(Vec2::splat(1.))).min_elem();
        parent
            .assets
            .schedule(ui.ctx(), &parent.scene, view, rect, Some(self.index));
    }
    fn audio(&mut self, parent: &mut Viewer, ui: &mut Ui, palette: &AppPalette) {
        self.schedule(parent, ui);
        ui.horizontal(|ui| {
            parent.assets.play_button(ui, &self.name, None);
            if self.spectrum.is_some() {
                ui.toggle_value(&mut self.show_spectrum, "Spectrogram");
            }
        });
        let (body, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        if self.show_spectrum
            && let Some(tex) = &self.spectrum
        {
            display(ui, tex, body, body);
        } else if let Some(card) = parent.assets.cards.get(&self.name) {
            card.paint(ui, body, palette, &mut parent.maps);
        }
        if let Some(player) = parent.assets.player() {
            player.scrub(ui, body);
        }
    }
    fn inline(&mut self, parent: &mut Viewer, ui: &mut Ui, palette: &AppPalette) {
        self.schedule(parent, ui);
        if let Some(md) = parent.assets.markdown.get(&self.name) {
            md.show(ui, palette, ui.available_height());
            return;
        }
        if let Some(cards::Card::Record(r)) = parent.assets.cards.get(&self.name) {
            use clip_file_formats::reference::Content;
            match r.reference() {
                Some(Content::Inspection(report)) => {
                    self.inspector.show(ui, &r.ready, report, palette);
                    return;
                }
                Some(content @ (Content::Score(_) | Content::Lines(_) | Content::Html(_, _))) => {
                    files::reference::reader(ui, &r.ready, content, &mut self.offline);
                    return;
                }
                Some(content @ Content::Sprite(_)) => {
                    self.sprite.show(ui, &r.ready, content);
                    return;
                }
                Some(Content::Playlist(t)) => {
                    parent.playlist.select(self.index);
                    parent.playlist.show(
                        ui,
                        t,
                        Path::new(&self.name).parent().unwrap_or(Path::new("")),
                        parent.assets.resources(),
                    );
                    return;
                }
                Some(Content::Link(link)) => {
                    web::controls(
                        ui,
                        &mut parent.web,
                        self.index,
                        link,
                        parent.scene.tiles[self.index].rect,
                    );
                    if let Some(page) = &mut parent.web {
                        page.focused(ui);
                        return;
                    }
                }
                _ => {}
            }
        }
        ui.horizontal(|ui| {
            parent.assets.play_button(ui, &self.name, None);
            parent.assets.animation_controls(ui, &self.name);
        });
        if let Some(tex) = parent.assets.texture(&self.name) {
            let (clip, rect) = self.plane.region(ui, tex.resolution_vec2());
            display(ui, tex, clip, rect);
        } else if let Some(card) = parent.assets.cards.get(&self.name) {
            let (_, rect) = self.plane.region(ui, ui.available_size());
            card.paint(ui, rect, palette, &mut parent.maps);
        } else if parent.assets.is_pending(&self.name) {
            ui.spinner();
        } else {
            ui.weak("No local preview available.");
        }
    }
}
fn display(ui: &Ui, tex: &TextureHandle, clip: Rect, rect: Rect) {
    ui.painter_at(clip).image(
        tex.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        egui::Color32::WHITE,
    );
}

// A focused folder can expose the bounded ROS recording reader. It does
// not acquire the local Files viewer's authority to inspect other packages.
fn open_folder(root: &DocumentResources, name: &str, token: &AtomicBool) -> Result<View, String> {
    let Ok(directory) = root.directory_reference(name) else {
        return Ok(View::Preview);
    };
    let Some(data) = files::reference::recording_directory(&directory.into(), false, token) else {
        return Ok(View::Preview);
    };
    Ok(View::Reference(Box::new(
        files::reference::Viewer::from_inspection(data?),
    )))
}

fn open(
    root: Arc<DocumentResources>,
    name: &str,
    sub: &str,
    ancestors: Vec<PathBuf>,
    token: &AtomicBool,
) -> Result<View, String> {
    // Magnify the confined card. Never reopen project metadata as a
    // general-purpose attachment or follow a newly substituted symlink.
    let Some(kind) = assets::Kind::of(name) else {
        return Ok(View::Preview);
    };
    let path = Path::new(name);
    let ext = path.extension().unwrap_or_default().to_ascii_lowercase();
    let Ok(mut file) = root.open_reference(name) else {
        return open_folder(&root, name, token);
    };
    let source = FileSource::capture_file(&file)?;
    let result = match ext.as_encoded_bytes() {
        b"canvas" => nested(&file, root, source.path(), ancestors, token)?,
        b"pdf" => View::Paper(paper::Paper::new(&file, sub, token)?),
        _ if !sub.is_empty() && kind == assets::Kind::Note => fragment(&file, sub, token)?,
        b"svg" | b"svgz" => drawing(&file)?,
        b"clip-analysis" => View::Analysis(Box::new(files::signal_view::Viewer::restore(
            &held(&file),
            Some((&root, path.parent().unwrap_or(Path::new("")))),
            token,
        )?)),
        b"base" => documents::base(&file, path, &root, token)?,
        _ => media(&mut file, name, sub, token, &root)?,
    };
    source.check_file(&file)?;
    if token.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    Ok(result)
}

fn map_view(
    path: &Path,
    file: &mut File,
    token: &AtomicBool,
    root: &DocumentResources,
) -> Result<Option<Box<files::geography::Viewer>>, String> {
    use little_clip_core::geography::trajectory::Trajectory;
    if Trajectory::is_candidate(path) {
        use std::io::Seek;
        if let Some(trajectory) = Trajectory::read_open_file(path, file, token)? {
            return Ok(Some(Box::new(files::geography::Viewer::from_trajectory(
                trajectory,
            )?)));
        }
        // A plain spreadsheet or drawing still needs its original header.
        file.rewind().map_err(|e| e.to_string())?;
    }
    if Format::for_path(path) == Some(Format::Geography) {
        let document = little_clip_core::geography::Document::from_map_source(
            path,
            file,
            token,
            |relative| root.open_reference(relative.to_str()?).ok(),
        )?;
        return Ok(Some(Box::new(
            files::geography::Viewer::from_named_document(path, document),
        )));
    }
    Ok(None)
}

fn media(
    file: &mut File,
    name: &str,
    sub: &str,
    token: &AtomicBool,
    root: &DocumentResources,
) -> Result<View, String> {
    let path = Path::new(name);
    if let Some(ext) = file_format::inspection_extension(path)
        && files::reference::needs_full_inspection(&ext)
    {
        let data = files::reference::inspect_viewer(file, &ext, token, None)?;
        return Ok(View::Reference(Box::new(
            files::reference::Viewer::from_inspection(data),
        )));
    }
    if let Some(viewer) = map_view(path, file, token, root)? {
        return Ok(View::Map(viewer));
    }
    if assets::spatial_asset(path, file) {
        let model = assets::spatial_model(path, file, false, token, |name| {
            root.open_reference(name).ok()
        })?;
        let mut viewer =
            crate::model3d_view::Model3dViewerState::from_shared_model(Arc::new(model), None);
        viewer.title = name.to_owned();
        return Ok(View::Session(Box::new(StudioSession::Model(viewer)), None));
    }
    if file_format::is_midi(path) {
        let score = little_clip_core::presentation::midi::MidiData::parse_file(held(file))?;
        return Ok(View::Midi(Box::new(
            crate::midi_view::MidiViewerState::from_shared(Arc::new(score), None, name.to_owned()),
        )));
    }
    if little_clip_core::audio::is_audio_input(path, file) {
        let tracker = little_clip_core::audio::is_tracker_path(path)
            .then(|| little_clip_core::audio::read_tracker_preview(file, token))
            .flatten();
        return Ok(View::Audio(
            files::music::preview::load(&held(file), true, token).spectrum,
            tracker,
        ));
    }
    studio(file, path, sub, token)
}

fn drawing(file: &File) -> Result<View, String> {
    let bytes = crate::file_source::read_file_snapshot(&held(file), 8 << 20)?;
    let markup = little_clip_core::svg_image::document(&bytes)?;
    let text = std::str::from_utf8(&markup).map_err(|_| "Unsupported SVG encoding")?;
    let outlined = clip_studios::retained::outline_document(text)?;
    Ok(View::Vector(files::diagram_strip::vector_scene(&outlined)?))
}

fn studio(file: &mut File, name: &Path, sub: &str, token: &AtomicBool) -> Result<View, String> {
    let format = Format::for_path(name);
    let model = little_clip_core::presentation::model3d::is_3d_model_file(name)
        || little_clip_core::model3d::nx_input(name, file);
    let splat = file_format::is_splat_file(name);
    let local = documents::candidate(name, format)
        || little_clip_core::eda::identify_file(name, file, token);
    if !local && !model && !splat {
        return diagram(file, name, token);
    }
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let path = dir.path().join(name.file_name().ok_or("Missing filename")?);
    cards::copy_source(file, &path, token).ok_or("Document exceeds the viewer budget")?;
    let session = match format {
        Some(Format::Spreadsheet) => {
            let data = little_clip_core::spreadsheet::load_spreadsheet(&path)?;
            StudioSession::Sheet(crate::spreadsheet_view::SpreadsheetViewerState::new(
                data, None,
            ))
        }
        _ if local => return documents::open_named(&path, dir, sub, token),
        _ if splat => StudioSession::Scene(Box::new(
            crate::splat_view::SplatViewerState::from_file(path),
        )),
        _ if model => {
            StudioSession::Model(crate::model3d_view::Model3dViewerState::from_file(path))
        }
        _ => return Ok(View::Preview),
    };
    Ok(View::Session(Box::new(session), Some(dir)))
}
fn diagram(file: &mut File, name: &Path, token: &AtomicBool) -> Result<View, String> {
    let source = FileSource::capture_file(file)?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    // Classify ambiguous extensions with the same bounded source probe as Files.
    let Some(doc) = files::diagram_strip::Document::read(
        name,
        file,
        size,
        token,
        &source,
        false,
        &mut String::new(),
    )?
    else {
        return Ok(View::Preview);
    };
    let mut data = PreviewData::new(String::new(), String::new(), Icon::Text);
    doc.render(&mut data, token);
    Ok(match (data.diagram_vector, data.image) {
        (Some(scene), _) => View::Vector(scene),
        (None, Some(pixels)) => View::Raster(Some(pixels), None),
        _ => View::Preview,
    })
}

fn nested(
    file: &File,
    root: Arc<DocumentResources>,
    path: &Path,
    mut ancestors: Vec<PathBuf>,
    token: &AtomicBool,
) -> Result<View, String> {
    if ancestors.iter().any(|p| p == path) {
        return Err("This board is already open.".into());
    }
    if ancestors.len() >= 4 {
        return Err("Nested canvas depth limit reached.".into());
    }
    ancestors.push(path.to_owned());
    let doc = read(&held(file), token)?;
    let assets = Assets::confined(root, &doc);
    Ok(View::Board(Box::new(Viewer::from_document(
        doc, assets, ancestors,
    ))))
}
fn fragment(file: &File, sub: &str, token: &AtomicBool) -> Result<View, String> {
    let bytes = crate::file_source::read_file_snapshot(&held(file), 65536)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "Invalid note")?;
    let excerpt = section(text, sub).ok_or("Section not found. Showing the note preview.")?;
    let data = clip_studios::text_preview::MarkdownExcerptData::prepare(&excerpt, 1, token)?;
    Ok(View::Fragment(
        clip_studios::text_preview::MarkdownExcerptView::new(data),
    ))
}
fn paragraph(text: &str, block: &str) -> Option<String> {
    let suffix = format!("^{block}");
    let mut lines = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            lines.clear();
            continue;
        }
        if fenced {
            continue;
        }
        if let Some(body) = line.trim_end().strip_suffix(&suffix)
            && (body.is_empty() || body.ends_with(char::is_whitespace))
        {
            lines.push(body);
            return Some(lines.join("\n"));
        }
        if trimmed.is_empty() || trimmed.starts_with('#') {
            lines.clear();
        } else {
            lines.push(line);
        }
    }
    None
}

fn section(text: &str, sub: &str) -> Option<String> {
    let target = sub.trim_start_matches('#').trim();
    if let Some(block) = target.strip_prefix('^') {
        return paragraph(text, block);
    }
    let mut depth = None;
    let mut out = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("\x60\x60\x60") || trimmed.starts_with("~~~") {
            fenced = !fenced;
        }
        let title = trimmed.trim_start_matches('#');
        let level = trimmed.len() - title.len();
        if !fenced && (1..=6).contains(&level) && title.starts_with(' ') {
            if depth.is_some_and(|d| level <= d) {
                break;
            }
            if title
                .trim()
                .trim_end_matches('#')
                .trim()
                .eq_ignore_ascii_case(target)
            {
                depth = Some(level)
            }
        }
        if depth.is_some() {
            out.push(line)
        }
    }
    depth.map(|_| out.join("\n"))
}

#[cfg(test)]
mod tests;
