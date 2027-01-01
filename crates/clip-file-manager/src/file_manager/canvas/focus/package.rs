//! An archive remains browsable even if the matching reader rejects its payload.
use super::*;
use little_clip_core::{file_source::open_regular_file, zip_content};

pub(in crate::file_manager) struct PackageViewer {
    view: View,
    plane: Plane,
    image: Option<little_clip_core::ImageThumbnail>,
    texture: Option<TextureHandle>,
}

impl PackageViewer {
    pub(in crate::file_manager) fn load(
        source: &FileSource,
        label: &str,
        token: &AtomicBool,
    ) -> Option<Self> {
        let mut file = open_regular_file(source.path(), true).ok()?;
        source.check_file(&file).ok()?;
        let mut image = None;
        let view = match label {
            "Krita image" | "OpenRaster image" => {
                let mut archive =
                    zip_content::archive_file(file.try_clone().ok()?, 256 << 20).ok()?;
                let png = zip_content::entry(&mut archive, "mergedimage.png", 32 << 20).ok()?;
                image = Some(files::shelf::preview::sized_thumbnail(
                    &png,
                    Some("image/png"),
                    3072,
                    3072,
                )?);
                View::Preview
            }
            _ => {
                let ext = extension(label, &file)?;
                let path = PathBuf::from(format!("Document.{ext}"));
                let view = if file_format::inspection_extension(&path).is_some() {
                    let data = files::reference::inspect(&mut file, ext, token, None).ok()?;
                    View::Reference(Box::new(files::reference::Viewer::from_inspection(data)))
                } else {
                    studio(&mut file, &path, "", token).ok()?
                };
                if !matches!(
                    view,
                    View::Session(..)
                        | View::Reference(_)
                        | View::Book(..)
                        | View::Paper(_)
                        | View::Office(_)
                ) {
                    return None;
                }
                view
            }
        };
        source.check_file(&file).ok()?;
        Some(Self {
            view,
            plane: Default::default(),
            image,
            texture: None,
        })
    }
    pub(in crate::file_manager) fn needs_close_button(&self) -> bool {
        matches!(self.view, View::Preview | View::Office(_) | View::Paper(_))
    }
    pub(in crate::file_manager) fn show(
        &mut self,
        ui: &mut Ui,
        close: &mut bool,
        palette: &AppPalette,
    ) {
        match &mut self.view {
            View::Session(session, _) => {
                session.tick(ui.ctx());
                session.render(ui, palette, close);
            }
            View::Reference(reader) => reader.ui(ui, close, palette),
            View::Book(reader, _) => {
                reader.poll(ui.ctx());
                reader.ui(ui, close, palette);
            }
            View::Paper(reader) => reader.show(ui, &mut self.plane),
            View::Office(text) => {
                text.resize(ui.available_size().max(Vec2::splat(1.)));
                text.show(ui, palette);
            }
            _ => {
                if let Some(pixels) = self.image.take() {
                    self.texture = Some(files::shelf::preview::upload_texture(
                        ui.ctx(),
                        "composite",
                        &pixels,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                if let Some(texture) = &self.texture {
                    let (clip, rect) = self.plane.region(ui, texture.resolution_vec2());
                    display(ui, texture, clip, rect);
                }
            }
        }
    }
}

fn extension(label: &str, file: &File) -> Option<&'static str> {
    Some(match label {
        "Java archive" => "jar",
        "Android package" => "apk",
        "Windows Cabinet" => "cab",
        "AppX application" => "appx",
        "MSIX application" => "msix",
        "Sketch package" => "sketch",
        "InDesign package" => "idml",
        "EPUB package" => "epub",
        "Comic package" => "cbz",
        "Word package" => "docx",
        "Excel package" => "xlsx",
        "PowerPoint package" => "pptx",
        "3MF package" => "3mf",
        "XMind package" => "xmind",
        "MuseScore package" => "mscz",
        "DAWproject package" => "dawproject",
        "FreeCAD package" => "fcstd",
        "dotLottie package" => "lottie",
        "OpenDocument package" => {
            use std::io::Seek;
            let mut archive = zip_content::archive_file(file.try_clone().ok()?, 256 << 20).ok()?;
            let mime = zip_content::entry(&mut archive, "mimetype", 200).ok()?;
            (&*file).rewind().ok()?;
            match mime.strip_prefix(b"application/vnd.oasis.opendocument.")? {
                b"spreadsheet" => "ods",
                b"presentation" => "odp",
                b"text" => "odt",
                _ => return None,
            }
        }
        _ => return None,
    })
}

#[test]
fn renamed_epub_opens_a_real_book() {
    let source = FileSource::capture(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/ebooks/journey.epub")
            .as_path(),
    )
    .unwrap();
    let native = PackageViewer::load(&source, "EPUB package", &AtomicBool::new(false)).unwrap();
    assert!(matches!(native.view, View::Book(..)));
}
