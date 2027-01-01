//! Visible image rows share gallery decoding and Image Studio analysis.
pub(in crate::file_manager) mod hash_art;
pub(in crate::file_manager) mod hilbert;
mod hover;
mod ui;
use super::media::PreviewData;
use crate::{file_source::FileSource, icons::Icon};
use clip_file_formats::character_card;
pub(super) use hover::Hover;
use little_clip_core::gallery_image::thumbnail::RawStrip;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
};
pub(super) use ui::show;

pub(super) struct Analysis {
    pub workflow: Option<Arc<clip_file_formats::workflow::Graph>>,
    pub card: Option<character_card::Summary>,
    pub dimensions: (u32, u32),
    pub orientation: u8,
    pub hilbert_strip: Arc<hilbert::HilbertStrip>,
    pub histogram: [[u32; 256]; 3],
    pub exact: Option<String>,
    pub perceptual: String,
    pub hash_art: [Option<little_clip_core::ImageThumbnail>; 2],
    pub metadata: little_clip_ops::metadata::ImageMetadataSummary,
}

/// Carries the bounded first pass to the back of the visible queue. A camera
/// without early pixels can need sensor development on the isolated queue.
pub(in crate::file_manager) struct CameraDetails {
    path: std::path::PathBuf,
    revision: u64,
    prepared: Option<RawStrip>,
    remaining: std::time::Duration,
}

fn prepare_raw(path: &Path, revision: u64, cancelled: &AtomicBool) -> Option<RawStrip> {
    if !little_clip_core::raw_image::is_raw_image_path(path) || super::eda::is_spice_raw_file(path)
    {
        return None;
    }
    RawStrip::prepare(path, revision, cancelled).ok()
}

impl CameraDetails {
    pub(in crate::file_manager) fn prepare(
        path: std::path::PathBuf,
        revision: u64,
        cancelled: &AtomicBool,
        progress: SyncSender<PreviewData>,
        budget: std::time::Duration,
    ) -> Self {
        let started = std::time::Instant::now();
        let prepared = prepare_raw(&path, revision, cancelled);
        if let Some(strip) = prepared.as_ref() {
            let status = if strip.image().is_some() {
                "Loading camera details…"
            } else {
                "Preparing RAW preview…"
            };
            let mut data = PreviewData::new(super::display_path(&path), status.into(), Icon::Image);
            data.image = strip.image().cloned();
            let _ = progress.try_send(data);
        }
        Self {
            path,
            revision,
            prepared,
            remaining: budget.saturating_sub(started.elapsed()),
        }
    }

    pub(in crate::file_manager) fn may_develop(&self) -> bool {
        self.prepared
            .as_ref()
            .is_some_and(|strip| strip.image().is_none())
    }

    pub(in crate::file_manager) fn remaining(&self) -> std::time::Duration {
        self.remaining
    }

    pub(in crate::file_manager) fn finish(self, cancelled: &AtomicBool) -> PreviewData {
        load_prepared(&self.path, self.revision, cancelled, self.prepared)
    }
}

pub(super) fn load(path: &Path, revision: u64, cancelled: &AtomicBool) -> PreviewData {
    // Checked and refresh jobs validate the entire read before publication.
    load_prepared(
        path,
        revision,
        cancelled,
        prepare_raw(path, revision, cancelled),
    )
}

fn load_prepared(
    path: &Path,
    revision: u64,
    cancelled: &AtomicBool,
    prepared: Option<RawStrip>,
) -> PreviewData {
    if matches!(
        little_clip_core::file_format::lowercase_extension(path).as_deref(),
        Some("tiff" | "tif" | "geotif" | "geotiff" | "cog")
    ) && let Some(Ok(data)) = super::reference::identified(path, cancelled, false)
    {
        return data;
    }
    if super::eda::is_spice_raw_file(path) {
        return super::eda::load_listing(path, revision, cancelled);
    }
    let mut data = PreviewData::new(
        super::display_path(path),
        "Image preview unavailable".into(),
        Icon::Image,
    );
    match analyze(path, revision, cancelled, prepared) {
        Ok((image, analysis)) => {
            data.detail = match &analysis.card {
                Some(card) => format!("{} · {} character card", card.name, card.spec),
                None => format!("{} × {}", analysis.dimensions.0, analysis.dimensions.1),
            };
            data.image = Some(image);
            data.photo = Some(Arc::new(analysis));
        }
        Err(error) => {
            data.detail = error;
            if little_clip_core::raw_image::is_raw_image_path(path)
                && !cancelled.load(Ordering::Relaxed)
                && let Ok(source) = FileSource::capture(path)
                && super::filesystem::check_revision(path, revision).is_ok()
                && let Some(meta) = photo_metadata(path, &source, 0, cancelled)
            {
                data.photo_metadata = Some(meta);
                describe_missing_preview(&mut data, path, revision, cancelled);
                if cancelled.load(Ordering::Relaxed)
                    || source.check().is_err()
                    || super::filesystem::check_revision(path, revision).is_err()
                {
                    data.detail = "Photo changed or loading cancelled".into();
                    data.photo_metadata = None;
                }
            }
        }
    }
    data
}

pub(super) fn photo_metadata(
    path: &Path,
    source: &FileSource,
    header_limit: usize,
    cancelled: &AtomicBool,
) -> Option<little_clip_ops::metadata::ImageMetadataSummary> {
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    if little_clip_core::raw_image::is_raw_image_path(path) {
        let mut summary = little_clip_ops::metadata::ImageMetadataSummary::default();
        little_clip_ops::metadata::enrich_raw_metadata(path, source, Some(cancelled), &mut summary)
            .ok()?;
        return Some(summary);
    }
    crate::file_source::read_file_bytes(path, header_limit, false, true)
        .ok()
        .map(|bytes| little_clip_ops::metadata::extract_image_metadata(&bytes))
}

pub(super) fn describe_missing_preview(
    data: &mut PreviewData,
    path: &Path,
    revision: u64,
    cancelled: &AtomicBool,
) {
    if !little_clip_core::raw_image::is_raw_image_path(path) {
        return;
    }
    let Some(meta) = &data.photo_metadata else {
        return;
    };
    let mut detail = String::from("RAW · No embedded preview available");
    if let Ok(size) = super::gallery::metadata::probe_cancellable(path, revision, cancelled) {
        detail.push_str(&format!(" · {} × {}", size.width, size.height));
    }
    if let Some(camera) = meta.model.as_ref().or(meta.make.as_ref()) {
        detail.push_str(" · ");
        detail.push_str(camera);
    }
    data.detail = detail;
}

fn color_histogram(rgba: &image::RgbaImage) -> [[u32; 256]; 3] {
    let mut histogram = [[0; 256]; 3];
    for pixel in rgba.pixels().filter(|pixel| pixel[3] >= 64) {
        for channel in 0..3 {
            histogram[channel][usize::from(pixel[channel])] += 1;
        }
    }
    histogram
}

fn analyze(
    path: &Path,
    revision: u64,
    cancelled: &AtomicBool,
    prepared: Option<RawStrip>,
) -> Result<(little_clip_core::ImageThumbnail, Analysis), String> {
    let source = FileSource::capture(path)?;
    super::filesystem::check_revision(path, revision)?;
    // This query also populates the independent gallery header cache.
    let metadata = photo_metadata(path, &source, 2 * 1024 * 1024, cancelled).unwrap_or_default();
    let (dimensions, thumbnail) = match prepared {
        Some(strip) => strip.finish(cancelled)?,
        None => thumbnail(path, revision, cancelled)?,
    };
    let rgba = straight_pixels(&thumbnail).ok_or("Invalid image thumbnail")?;
    let hilbert_strip = Arc::new(
        hilbert::HilbertStrip::read(&rgba, hilbert::STRIP_SEGMENTS, cancelled)
            .ok_or("Image preview unavailable")?,
    );
    let histogram = color_histogram(&rgba);
    let perceptual = difference_hash(&rgba);
    if cancelled.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let (exact, character_card::ImageMetadata { card, workflow }) =
        source_metadata(path, &source, cancelled)?;
    source.check()?;
    super::filesystem::check_revision(path, revision)?;
    if cancelled.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let hash_art = [
        exact.as_deref().and_then(hash_art::exact),
        hash_art::perceptual(&perceptual),
    ];
    let size = if (5..=8).contains(&dimensions.orientation) {
        (dimensions.height, dimensions.width)
    } else {
        (dimensions.width, dimensions.height)
    };
    Ok((
        thumbnail,
        Analysis {
            workflow,
            card,
            dimensions: size,
            orientation: dimensions.orientation,
            hilbert_strip,
            histogram,
            exact,
            perceptual,
            metadata,
            hash_art,
        },
    ))
}

pub(super) use little_clip_core::gallery_image::hash::{
    difference_hash, parse_dhash, straight_pixels, thumbnail,
};

// Reuse the hash input for card chunks, including chunks after the pixels.
fn source_metadata(
    path: &Path,
    source: &FileSource,
    cancelled: &AtomicBool,
) -> Result<(Option<String>, character_card::ImageMetadata), String> {
    let Ok(input) = little_clip_core::kernel_interface::open_content(path, true) else {
        return Ok((None, Default::default()));
    };
    source.check_file(&input)?;
    let embedded = if path.extension().is_some_and(|ext| {
        ext.eq_ignore_ascii_case("png")
            || ext.eq_ignore_ascii_case("apng")
            || ext.eq_ignore_ascii_case("webp")
    }) {
        character_card::ImageMetadata::read(&mut std::io::BufReader::new(&input), cancelled)
    } else {
        Default::default()
    };
    let exact =
        little_clip_core::gallery_image::hash::exact_for_preview(source, &input, cancelled).ok();
    Ok((exact, embedded))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_manager::shelf::preview::{Data, Ready};
    use crate::file_manager::{filesystem::Entry, tests::fixture_entry};
    use crate::ui_appearance::WorkbenchColors;
    use egui::{Pos2, Rect, Vec2, pos2, vec2};

    fn stage_raw(entry: &Entry, cancelled: &AtomicBool) -> (CameraDetails, PreviewData) {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let details = CameraDetails::prepare(
            entry.path.clone(),
            entry.revision,
            cancelled,
            tx,
            std::time::Duration::MAX,
        );
        (details, rx.try_recv().unwrap())
    }

    #[test]
    fn raw_without_an_embedded_image_still_reports_camera_details() {
        // Header only: two dimensions, inline model and DNGVersion. No sensor strip or thumbnail.
        let mut bytes = b"II\x2a\0\x08\0\0\0\x04\0".to_vec();
        for (tag, kind, count, value) in [
            (256u16, 4u16, 1u32, 2400u32),
            (257, 4, 1, 1800),
            (272, 2, 4, u32::from_le_bytes(*b"ABC\0")),
            (50706, 1, 4, 0x0401),
        ] {
            bytes.extend(tag.to_le_bytes());
            bytes.extend(kind.to_le_bytes());
            bytes.extend(count.to_le_bytes());
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([0; 4]);
        let (_dir, entry) = fixture_entry("camera.dng", bytes);
        let cancelled = AtomicBool::new(false);
        let (details, interim) = stage_raw(&entry, &cancelled);
        assert!(details.may_develop());
        assert!(interim.image.is_none());
        assert!(interim.detail.contains("Preparing RAW"));
        let data = details.finish(&cancelled);
        assert!(data.image.is_none() && data.photo.is_none());
        assert!(data.detail.contains("No embedded preview"));
        let metadata = data.photo_metadata.unwrap();
        if metadata.has_exif {
            assert_eq!(metadata.model.as_deref(), Some("ABC"));
            assert!(data.detail.contains("2400 × 1800 · ABC"));
        }
        assert!(
            load(&entry.path, entry.revision.wrapping_add(1), &cancelled)
                .photo_metadata
                .is_none()
        );
    }

    #[test]
    fn camera_progress_publishes_only_verified_pixels_before_analysis() {
        let (_dir, entry) = fixture_entry(
            "camera.dng",
            include_bytes!("../../../../little-clip-core/tests/fixtures/raw/oriented-preview.dng"),
        );
        let cancel = AtomicBool::new(false);
        let (details, preview) = stage_raw(&entry, &cancel);
        assert!(!details.may_develop());
        assert!(preview.photo.is_none());
        assert!(preview.photo_metadata.is_none());
        let data = details.finish(&cancel);
        assert!(data.photo.is_some());
        assert_eq!(
            preview.image.unwrap().premultiplied_rgba,
            data.image.unwrap().premultiplied_rgba
        );
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let _ = CameraDetails::prepare(
            entry.path,
            entry.revision.wrapping_add(1),
            &cancel,
            tx,
            std::time::Duration::MAX,
        );
        assert!(rx.try_recv().is_err());
    }

    fn test_analysis() -> Analysis {
        let mut img = image::RgbaImage::new(4, 4);
        for pixel in img.pixels_mut() {
            *pixel = image::Rgba([128, 64, 32, 255]);
        }
        let cancelled = AtomicBool::new(false);
        let strip = Arc::new(hilbert::HilbertStrip::read(&img, 8, &cancelled).unwrap());
        Analysis {
            workflow: None,
            card: None,
            dimensions: (100, 100),
            orientation: 1,
            hilbert_strip: strip,
            histogram: [[0; 256]; 3],
            exact: None,
            perceptual: "10000000000000000".into(),
            hash_art: [None, None],
            metadata: Default::default(),
        }
    }

    fn test_entry() -> Entry {
        Entry {
            path: std::path::PathBuf::from("/tmp/test.png"),
            name: "test.png".into(),
            directory: false,
            regular_file: true,
            minecraft_world: None,
            system: None,
            typescript: false,
            recognized_format: None,
            symlink: false,
            hidden: false,
            size: "100 B".into(),
            size_bytes: 100,
            modified: "".into(),
            modified_time: None,
            created_time: None,
            warning: None,
            catalog_status: None,
            revision: 1,
            identity: None,
        }
    }

    #[test]
    fn hilbert_strip_hover_and_click_interaction() {
        let ctx = egui::Context::default();
        let analysis = test_analysis();
        let ready = Ready::new(Data {
            photo: Some(Arc::new(analysis)),
            ..Data::new("test.png".into(), "detail".into(), Icon::Image)
        });
        let entry = test_entry();
        let identity = uuid::Uuid::new_v4();
        let mut hover = Hover::default();
        let colors =
            WorkbenchColors::from_palette(&little_clip_core::palette::AppPalette::default());

        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0));
        let row = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 108.0));
        let body = Rect::from_min_max(row.min + vec2(6.0, 32.0), row.max - vec2(6.0, 10.0));
        let thumb = Rect::from_min_size(body.min, vec2(body.height() * 16.0 / 9.0, body.height()));
        let palette = ui::palette_rect(body, thumb);

        // Hover over the palette rect
        let strip_center = palette.center();
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events: vec![egui::Event::PointerMoved(strip_center)],
            ..Default::default()
        };

        let _ = clip_ui::test_support::run_frame(&ctx, input, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.set_clip_rect(screen);
                    show(
                        ui,
                        row,
                        &entry,
                        None,
                        identity,
                        Some(&ready),
                        &mut hover,
                        colors,
                    );
                })
            });
        });

        // Hover veil should be active!
        assert!(
            hover.is_veil_active(),
            "Veil texture should be active when hovering hilbert strip"
        );

        // Now simulate click on the palette strip to copy color
        let click_input = egui::RawInput {
            screen_rect: Some(screen),
            events: vec![
                egui::Event::PointerMoved(strip_center),
                egui::Event::PointerButton {
                    pos: strip_center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
                egui::Event::PointerButton {
                    pos: strip_center,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                },
            ],
            ..Default::default()
        };

        let click_output = clip_ui::test_support::run_frame(&ctx, click_input, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.set_clip_rect(screen);
                    show(
                        ui,
                        row,
                        &entry,
                        None,
                        identity,
                        Some(&ready),
                        &mut hover,
                        colors,
                    );
                })
            });
        });

        assert!(
            clip_ui::test_support::copied_text(&click_output.platform_output).starts_with('#'),
            "Clicking hilbert strip should copy hex color, got {:?}",
            clip_ui::test_support::copied_text(&click_output.platform_output)
        );

        // Now hover over thumb: veil should NOT be active
        let thumb_input = egui::RawInput {
            screen_rect: Some(screen),
            events: vec![egui::Event::PointerMoved(thumb.center())],
            ..Default::default()
        };
        let _ = clip_ui::test_support::run_frame(&ctx, thumb_input, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.set_clip_rect(screen);
                    show(
                        ui,
                        row,
                        &entry,
                        None,
                        identity,
                        Some(&ready),
                        &mut hover,
                        colors,
                    );
                })
            });
        });

        assert!(
            !hover.is_veil_active(),
            "Veil texture should NOT be active when hovering thumbnail"
        );
    }

    #[test]
    fn veil_tint_transitions_across_frames_when_switching_segment_lightness() {
        let ctx = egui::Context::default();
        let mut img = image::RgbaImage::new(10, 2);
        // Left half (segment 0) is white (OKLab L >= 0.6 -> INK: [24, 20, 15])
        for x in 0..5 {
            for y in 0..2 {
                img.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
        }
        // Right half (segment 1) is black (OKLab L < 0.6 -> PAPER: [247, 241, 230])
        for x in 5..10 {
            for y in 0..2 {
                img.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
        let cancelled = AtomicBool::new(false);
        let strip = Arc::new(hilbert::HilbertStrip::read(&img, 2, &cancelled).unwrap());
        let analysis = Analysis {
            workflow: None,
            card: None,
            dimensions: (10, 2),
            orientation: 1,
            hilbert_strip: strip,
            histogram: [[0; 256]; 3],
            exact: None,
            perceptual: "10000000000000000".into(),
            hash_art: [None, None],
            metadata: Default::default(),
        };
        let ready = Ready::new(Data {
            photo: Some(Arc::new(analysis)),
            ..Data::new("test.png".into(), "detail".into(), Icon::Image)
        });
        let entry = test_entry();
        let identity = uuid::Uuid::new_v4();
        let mut hover = Hover::default();
        let colors =
            WorkbenchColors::from_palette(&little_clip_core::palette::AppPalette::default());

        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0));
        let row = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 108.0));
        let body = Rect::from_min_max(row.min + vec2(6.0, 32.0), row.max - vec2(6.0, 10.0));
        let thumb = Rect::from_min_size(body.min, vec2(body.height() * 16.0 / 9.0, body.height()));
        let palette = ui::palette_rect(body, thumb);

        // Frame 1: Hover over left segment (INK: [24, 20, 15])
        let left_pos = pos2(palette.left() + palette.width() * 0.25, palette.center().y);
        let input1 = egui::RawInput {
            screen_rect: Some(screen),
            events: vec![egui::Event::PointerMoved(left_pos)],
            ..Default::default()
        };
        let _ = clip_ui::test_support::run_frame(&ctx, input1, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.set_clip_rect(screen);
                    show(
                        ui,
                        row,
                        &entry,
                        None,
                        identity,
                        Some(&ready),
                        &mut hover,
                        colors,
                    );
                })
            });
        });

        let c1 = hover.current_veil_tint().expect("veil active");
        assert_eq!(c1, [24.0, 20.0, 15.0, 128.0]);

        // Frame 2: Switch preview to right segment (PAPER: [247, 241, 230])
        let right_pos = pos2(palette.left() + palette.width() * 0.75, palette.center().y);
        let input2 = egui::RawInput {
            screen_rect: Some(screen),
            events: vec![egui::Event::PointerMoved(right_pos)],
            ..Default::default()
        };
        let _ = clip_ui::test_support::run_frame(&ctx, input2, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.set_clip_rect(screen);
                    show(
                        ui,
                        row,
                        &entry,
                        None,
                        identity,
                        Some(&ready),
                        &mut hover,
                        colors,
                    );
                })
            });
        });

        let c2 = hover.current_veil_tint().expect("veil active");
        // Must NOT snap immediately to 247! Should transition smoothly over ~5-6 frames.
        assert!(
            c2[0] > 30.0 && c2[0] < 120.0,
            "Frame 2 should make moderate progress, got {:?}",
            c2
        );
        assert!((77.0..128.0).contains(&c2[3]));

        let mut prev_c = c2;
        // Verify progressive smoothing across frames 3 through 6
        for frame in 3..=6 {
            let _ = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::PointerMoved(right_pos)],
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            ui.set_clip_rect(screen);
                            show(
                                ui,
                                row,
                                &entry,
                                None,
                                identity,
                                Some(&ready),
                                &mut hover,
                                colors,
                            );
                        })
                    });
                },
            );
            let curr_c = hover.current_veil_tint().expect("veil active");
            assert!(
                curr_c[0] > prev_c[0],
                "Frame {frame} should increase towards target: prev {:?}, curr {:?}",
                prev_c,
                curr_c
            );
            assert!(curr_c[3] < prev_c[3]);
            prev_c = curr_c;
        }
        // At frame 6, color is well into the transition towards 247
        assert!(
            prev_c[0] > 150.0 && prev_c[0] < 240.0,
            "By frame 6 color should be smoothly approaching 247, got {:?}",
            prev_c
        );
    }
}

#[test]
fn geotiff_image_strip_retains_map_controls() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../clip-file-formats/tests/fixtures/ridge.tif");
    let data = load(&path, 0, &false.into());
    assert!(data.image.is_some());
    assert!(data.reference().is_some());
}
