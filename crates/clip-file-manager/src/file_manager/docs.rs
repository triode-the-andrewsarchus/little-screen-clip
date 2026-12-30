//! One headless Files view per owned documentation fixture. The fixture
//! is fixed at startup. Only UI input crosses the web boundary.
mod benchmark;
use super::{BrowserView, Navigation, gallery::PhotoMode, viewers::Viewers};
use super::{FileManager, read_directory};
use crate::{
    ui_appearance::{self, WorkbenchColors},
    ui_ext,
};
use little_clip_core::{config::WorkbenchAppearance, palette::AppPalette};
use std::{io::Write, path::PathBuf, sync::atomic::AtomicBool};

pub fn run(
    flag: &str,
    mut args: impl Iterator<Item = std::ffi::OsString>,
) -> Result<(), Box<dyn std::error::Error>> {
    match (flag, args.next(), args.next(), args.next()) {
        ("--internal-strip-benchmark", None, None, None) => benchmark::run(),
        ("--internal-doc-strip", Some(path), None, None) => strip(path.into()),
        ("--internal-doc-screen", Some(id), Some(path), None) => {
            screen(&id.to_string_lossy(), path.into())
        }
        _ => Err("Expected a strip path or a screen ID and fixture path".into()),
    }
}

fn list_fixture(path: PathBuf) -> Result<FileManager, String> {
    let root = path.parent().ok_or("Missing sample folder")?;
    let mut directory = read_directory(root, &AtomicBool::new(false))?;
    directory.entries.retain(|entry| {
        entry.path == path
            && !entry.symlink
            && (entry.regular_file || entry.directory)
            && entry.system.is_none()
    });
    if directory.entries.len() != 1 {
        return Err(format!("Not an ordinary fixture: {}", path.display()));
    }
    let mut browser = FileManager::new(root.to_owned());
    if path.file_name().is_some_and(|name| name == "null") {
        browser.previews.system_example = Some(system_example(&mut directory.entries[0]));
    }
    browser.directory = Some(directory);
    browser.visible = vec![0];
    browser.rebuild_list_offsets();
    Ok(browser)
}

fn appearance() -> (egui::Context, AppPalette) {
    let ctx = egui::Context::default();
    let palette = ui_appearance::palette(WorkbenchAppearance::Dark);
    ui_ext::configure_workbench_style(&ctx);
    ui_appearance::apply_visuals(&ctx, &palette);
    (ctx, palette)
}

/// Open just the named example inside the documentation host's private mount.
fn screen(id: &str, path: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let (ctx, palette) = appearance();
    if id == "files-drive-jobs" {
        let mut demo = super::drives::Drives::default();
        demo.reset_example();
        return serve_screen(&ctx, id, |root| {
            egui::CentralPanel::default().show(root, |ui| {
                demo.example_ui(ui, &path, &palette);
            });
        });
    }
    let example = match id {
        "viewer-system" => Some(clip_system::examples::null_device()),
        "viewer-system-memory" => Some(clip_system::examples::memory()),
        "viewer-system-sensors" => Some(clip_system::examples::sensors()),
        _ => None,
    };
    if let Some(document) = example {
        let mut inspector = super::system::Inspector::new(document);
        return serve_screen(&ctx, id, |root| {
            egui::CentralPanel::default().show(root, |ui| {
                inspector.example_ui(ui, &palette);
            });
        });
    }
    if id.starts_with("viewer-") {
        let mut viewer = Viewers::default();
        let mut copies = super::preview_copy::Copies::default();
        match id {
            "viewer-kernel-compare" | "viewer-initramfs-compare" => {
                let revised = if id == "viewer-kernel-compare" {
                    "vmlinux-new"
                } else {
                    "initramfs-new.img"
                };
                viewer.open_engineering(
                    vec![path.clone(), path.with_file_name(revised)],
                    super::EngineeringAction::Compare,
                )
            }
            "viewer-profile-compare" => viewer.open_engineering(
                vec![path.clone(), path.with_file_name("revised.pprof")],
                super::EngineeringAction::Compare,
            ),
            "viewer-firmware-compare" => viewer.open_engineering(
                vec![
                    path.clone(),
                    path.with_file_name("Revised.uf2"),
                    path.with_file_name("Same data.uf2"),
                ],
                super::EngineeringAction::Compare,
            ),
            "viewer-compare" => viewer.open_engineering(
                vec![path.with_file_name("revised.ger"), path],
                super::EngineeringAction::Compare,
            ),
            "viewer-rf" => viewer.open_engineering(
                vec![path.with_file_name("revised.s1p"), path],
                super::EngineeringAction::CompareRf,
            ),
            "viewer-optical" => {
                use clip_optics::{
                    archive,
                    field::{Field, Grid},
                };
                let grid = Grid::new(128, 0.025, 550.)?;
                let wave = Field::generate(grid, |x, y| (-3. * (x * x + y * y)).exp().into());
                let beam = std::env::temp_dir().join("beam.lscfield");
                std::fs::File::create_new(&beam)?
                    .write_all(&archive::encode_field(&wave, None, "Beam")?)?;
                viewer.open(beam);
            }
            _ => viewer.open(path),
        }
        return serve_screen(&ctx, id, |root| {
            viewer.tick(&ctx);
            egui::CentralPanel::default().show(root, |ui| {
                viewer.ui(ui, &palette, &mut copies);
            });
        });
    }
    let mut browser = browser_fixture(id, path)?;
    let mut populate = id == "files-rack";
    serve_screen(&ctx, id, |ui| {
        browser.tick(little_clip_core::BackgroundJobs::global());
        let rack = &mut browser.constellation;
        if populate && rack.samples.len() >= 4 {
            for slot in 0..4 {
                rack.add_sample_to_slot(slot, &rack.samples[slot].clone());
            }
            populate = false;
        }
        browser
            .photo_globe
            .poll_background(&ctx, browser.is_photo_globe());
        browser.ui(ui, &palette);
    })
}

fn browser_fixture(id: &str, path: PathBuf) -> Result<FileManager, String> {
    let mut browser = FileManager::new(path.clone());
    browser.commit(
        read_directory(&path, &AtomicBool::new(false))?,
        Navigation::New,
    );
    browser.address = browser.location_label();
    browser.shelf.open = id == "files-shelf";
    let view = match id {
        "files-list" | "files-shelf" | "files-search" | "files-index" | "files-rename"
        | "files-trash" => BrowserView::List,
        "files-columns" => BrowserView::Columns,
        "files-masonry" | "files-similarity" | "files-globe" => {
            browser.set_photo_mode(PhotoMode::from_str(&id[6..]));
            BrowserView::Photos
        }
        "files-constellation" | "files-rack" => {
            browser.constellation.pack_shelf_open = id == "files-rack";
            browser.constellation.start_indexing(&path);
            BrowserView::Constellation
        }
        _ => return Err("Unknown Files screen".into()),
    };
    browser.set_view(view);
    if let Some(first) = browser.directory.as_ref().and_then(|d| d.entries.first()) {
        browser.select(first.path.clone());
    }
    match id {
        "files-search" => browser.search.open("Harbor".into()),
        "files-index" => browser.open_search_settings(),
        "files-rename" => browser.begin_rename(),
        "files-trash" => browser.confirm_delete(false),
        _ => {}
    }
    Ok(browser)
}

// Never publish host inventory or start observation helpers for the example.
fn system_example(entry: &mut super::filesystem::Entry) -> super::shelf::preview::Ready {
    let document = clip_system::examples::null_device();
    entry.system = Some(document.kind);
    entry.regular_file = false;
    entry.size = "—".into();
    let mut data = super::media::PreviewData::new(
        String::new(),
        document.title.clone(),
        crate::icons::Icon::Settings,
    );
    data.system = Some(std::sync::Arc::new(document));
    super::shelf::preview::Ready::new(data)
}

/// Serve length-prefixed egui frames over a private child process pipe.
fn strip(path: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    if path.extension().is_some_and(|ext| ext == "clip-analysis") && !path.exists() {
        let bytes = super::signal_view::session::example_recipe(&path.with_extension("vcd"))?;
        std::fs::File::create_new(&path)?.write_all(&bytes)?;
    }
    let mut browser = list_fixture(path)?;
    let (ctx, palette) = appearance();
    let colors = WorkbenchColors::from_palette(&palette);
    let row = browser.list_offsets.last().copied().unwrap_or_default();
    clip_docs::serve(
        &ctx,
        clip_docs::Viewport::Strip((row + 44.).clamp(152., 520.)),
        |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(colors.canvas))
                .show(ui, |ui| {
                    let _ = browser.draw_list(ui, colors, &palette);
                });
        },
    )
}

fn serve_screen(
    ctx: &egui::Context,
    id: &str,
    paint: impl FnMut(&mut egui::Ui),
) -> Result<(), Box<dyn std::error::Error>> {
    if matches!(
        id,
        "files-globe"
            | "viewer-maps"
            | "viewer-orbits"
            | "viewer-embroidery"
            | "viewer-editors"
            | "viewer-wiring"
    ) {
        clip_studios::geography::serve(
            ctx,
            paint,
            |gl| super::embroidery::gpu::Runtime::install(ctx, gl),
            // SAFETY: serve keeps the installing EGL context current until cleanup.
            |mut runtime, gl| unsafe { runtime.destroy(gl) },
        )
    } else {
        clip_docs::serve(ctx, clip_docs::Viewport::Screen, paint)
    }
}
