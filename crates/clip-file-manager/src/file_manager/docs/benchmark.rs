//! Headless List instrumentation for scripts/strip_benchmark.py.
//! The ordinary browser owns all work, publication, and row rendering.
use super::{FileManager, PathBuf, WorkbenchColors, appearance, list_fixture};
use little_clip_core::palette::AppPalette;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    time::{Duration, Instant},
};

#[derive(serde::Deserialize)]
struct Case {
    paths: Vec<PathBuf>,
    interval_us: u64,
    redraws: usize,
}

pub(super) fn run() -> Result<(), Box<dyn std::error::Error>> {
    let (ctx, palette) = appearance();
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let case: Case = serde_json::from_str(&line?)?;
        let result = case
            .measure(&ctx, &palette)
            .unwrap_or_else(|error| json!({"error": error}));
        writeln!(out, "{result}")?;
        out.flush()?;
    }
    Ok(())
}

impl Case {
    fn browser(&self) -> Result<FileManager, String> {
        if !(1..=16).contains(&self.paths.len()) {
            return Err("Expected one to sixteen fixtures".into());
        }
        let mut browser = list_fixture(self.paths[0].clone())?;
        let directory = browser.directory.as_mut().unwrap();
        for path in &self.paths[1..] {
            let mut other = list_fixture(path.clone())?;
            directory
                .entries
                .append(&mut other.directory.as_mut().unwrap().entries);
        }
        browser.visible = (0..directory.entries.len()).collect();
        browser.rebuild_list_offsets();
        Ok(browser)
    }

    fn measure(&self, ctx: &egui::Context, palette: &AppPalette) -> Result<Value, String> {
        let mut browser = self.browser()?;
        let interval = Duration::from_micros(self.interval_us.min(100_000));
        let start = Instant::now();
        let mut samples = Vec::new();
        let mut ready = None;
        let mut peak = 0;
        let mut frames = 0;
        let mut vertices = 0;
        loop {
            let before = Instant::now();
            let frame = draw(&mut browser, ctx, palette, self.paths.len());
            let cpu = before.elapsed().as_micros() as u64;
            frames += 1;
            peak = peak.max(cpu);
            if start.elapsed() > Duration::from_secs(60) {
                return Err("Timed out waiting for list workers".into());
            }
            if busy(&browser) {
                ready = None;
                samples.clear();
                let wait = if interval.is_zero() {
                    Duration::from_micros(if start.elapsed().as_millis() < 50 {
                        200
                    } else {
                        2000
                    })
                } else {
                    interval.saturating_sub(before.elapsed())
                };
                std::thread::sleep(wait);
            } else if ready.is_none() {
                ready = Some(start.elapsed().as_micros() as u64);
            } else {
                samples.push(cpu);
                if samples.len() >= self.redraws.clamp(2, 500) {
                    for primitive in &frame {
                        if let egui::epaint::Primitive::Mesh(mesh) = &primitive.primitive {
                            vertices += mesh.vertices.len();
                        }
                    }
                    break;
                }
            }
        }
        let rows = browser
            .directory
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .map(|entry| outcome(&browser, entry))
            .collect::<Vec<_>>();
        Ok(
            json!({"ready_us":ready,"redraw_us":samples,"peak_us":peak,"frames":frames,
            "vertices":vertices,"rows":rows}),
        )
    }
}

fn draw(
    browser: &mut FileManager,
    ctx: &egui::Context,
    palette: &AppPalette,
    count: usize,
) -> Vec<egui::ClippedPrimitive> {
    let size = egui::vec2(1200., (count as f32 * 520.).max(720.));
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        ..Default::default()
    };
    let colors = WorkbenchColors::from_palette(palette);
    let output = ctx.run_ui(raw, |root| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(colors.canvas))
            .show(root, |ui| {
                let _ = browser.draw_list(ui, colors, palette);
            });
    });
    ctx.tessellate(output.shapes, output.pixels_per_point)
}

fn busy(browser: &FileManager) -> bool {
    browser.previews.benchmark_busy()
        || browser.music_previews.has_pending()
        || browser.video_previews.benchmark_busy()
        || browser.containers.benchmark_busy()
        || browser
            .directory
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|entry| {
                browser
                    .previews
                    .benchmark_scene(&entry.path)
                    .is_some_and(|(complete, _)| !complete)
            })
}

fn outcome(browser: &FileManager, entry: &super::super::filesystem::Entry) -> Value {
    if entry.system.is_some() && browser.previews.system_example.is_some() {
        return json!({"kind":"SystemFixture"});
    }
    if let Some((_, err)) = browser.previews.benchmark_scene(&entry.path) {
        return json!({"kind":"Scene","error":err});
    }
    if let Some(result) = browser.video_previews.get(entry) {
        let error = match result {
            Ok(ready) => ready
                .error
                .as_deref()
                .or_else(|| ready.texture.is_none().then_some("Missing timeline")),
            Err(e) => Some(e.as_str()),
        };
        return json!({"kind":"Video","error":error});
    }
    if let Some(error) = browser.containers.benchmark_outcome(entry) {
        return json!({"kind":"Container","error":error});
    }
    let Some(ready) = browser
        .previews
        .cached(entry)
        .or_else(|| browser.music_previews.cached(entry))
    else {
        return json!({"kind":"Unclassified"});
    };
    ready_outcome(
        ready,
        browser.previews.pdf_pages.benchmark_counts(&entry.path),
    )
}

fn ready_outcome(ready: &super::super::shelf::preview::Ready, pages: Option<[usize; 2]>) -> Value {
    let data = &ready.data;
    let kind = if data.photo.is_some() {
        "Photo"
    } else if data.music.is_some() || !data.waveform.is_empty() {
        "Audio"
    } else if data.midi_document.is_some() {
        "MIDI"
    } else if data.rendered_diagram {
        "Diagram"
    } else if data.document.is_some() {
        "Text"
    } else if data.detail == "Raw binary" {
        "Binary"
    } else if ready.texture.is_some() {
        "Image"
    } else {
        data.payload.benchmark_label()
    };
    let summary = match data.reference().map(AsRef::as_ref) {
        Some(clip_file_formats::reference::Content::Inspection(report)) => {
            Some(report.summary.chars().take(200).collect::<String>())
        }
        _ => None,
    };
    json!({"kind":kind,"pages":pages,"summary":summary,"detail":data.detail.chars().take(200).collect::<String>(),"failed":data.transient_error})
}
