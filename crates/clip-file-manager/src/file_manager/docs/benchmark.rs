//! Headless List instrumentation for scripts/strip_benchmark.py.
//! The ordinary browser owns all work, publication, and row rendering.
use super::{FileManager, PathBuf, WorkbenchColors, appearance, list_fixture};
use little_clip_core::palette::AppPalette;
use rustix::time::{ClockId, clock_gettime};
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
    #[serde(default)]
    scroll_frames: usize,
    #[serde(default)]
    directory: bool,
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
        let (mut browser, root) = if self.directory {
            let [root] = self.paths.as_slice() else {
                return Err("Expected one scroll directory".into());
            };
            if self.scroll_frames == 0 || root.is_symlink() {
                return Err("Expected a scroll run on an ordinary directory".into());
            }
            let mut browser = FileManager::new(root.clone());
            browser.directory = Some(super::fixture_directory(root)?);
            (browser, root.as_path())
        } else {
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
            (browser, self.paths[0].parent().unwrap())
        };
        browser.visible = (0..browser.directory.as_ref().unwrap().entries.len()).collect();
        browser.append_location(root.to_owned());
        browser.restore_scroll = true;
        browser.rebuild_list_offsets();
        Ok(browser)
    }

    fn measure(&self, ctx: &egui::Context, palette: &AppPalette) -> Result<Value, String> {
        let start = Instant::now();
        let mut browser = self.browser()?;
        if self.scroll_frames != 0 {
            let setup = start.elapsed();
            let mut report = self.scroll(&mut browser, ctx, palette)?;
            report["setup_us"] = json!(setup.as_micros());
            return Ok(report);
        }
        let interval = Duration::from_micros(self.interval_us.min(100_000));
        let start = Instant::now();
        let mut samples = Vec::new();
        let mut ready = None;
        let mut first = FirstPaint::new(self.paths.len());
        let mut peak = FramePeak::default();
        let mut frames = 0;
        let mut vertices = 0;
        loop {
            let before = Instant::now();
            let frame = draw(
                &mut browser,
                ctx,
                palette,
                (self.paths.len() as f32 * 520.).max(720.),
            );
            let elapsed = start.elapsed().as_micros() as u64;
            first.observe(&browser, elapsed);
            frames += 1;
            peak.observe(frames, &frame);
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
                ready = Some(elapsed);
            } else {
                samples.push(frame.wall_us);
                if samples.len() >= self.redraws.clamp(2, 500) {
                    for primitive in &frame.primitives {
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
            json!({"ready_us":ready,"first_content_us":first.content,"first_summary_us":first.summary,
            "first_timeline_us":first.timeline,"redraw_us":samples,
            "peak_us":peak.wall_us,"peak_thread_us":peak.thread_us,"peak_frame":peak.frame,
            "max_thread_us":peak.max_thread_us,"frames":frames,
            "vertices":vertices,"rows":rows}),
        )
    }

    // Drive the real virtualized viewport, including retirement on the return
    // trip. Offscreen rows intentionally never have to finish for this test.
    fn scroll(
        &self,
        browser: &mut FileManager,
        ctx: &egui::Context,
        palette: &AppPalette,
    ) -> Result<Value, String> {
        let count = browser.visible.len();
        if !(3..=7200).contains(&self.scroll_frames) || count < 2 {
            return Err("A scroll run requires 3–7200 frames and multiple files".into());
        }
        let mut exposures = vec![0_usize; count];
        let mut painted = vec![false; count];
        let mut offsets = Vec::with_capacity(self.scroll_frames);
        let mut frame_us = Vec::with_capacity(self.scroll_frames);
        let mut thread_us = Vec::with_capacity(self.scroll_frames);
        let mut coverage = Vec::with_capacity(self.scroll_frames);
        let mut started_us = Vec::with_capacity(self.scroll_frames);
        let mut visible = Vec::with_capacity(self.scroll_frames);
        for frame in 0..self.scroll_frames {
            let t = frame as f32 / (self.scroll_frames - 1) as f32;
            let travel = (browser.list_offsets.last().copied().unwrap_or_default() - 480.).max(0.);
            browser.location_mut().unwrap().scroll = travel * (1. - (2. * t - 1.).abs());
            browser.restore_scroll = true;
            // Keep the same clock as external profilers. A frame number
            // alone drifts as soon as a draw exceeds the target interval.
            let timestamp = Duration::try_from(clock_gettime(ClockId::Monotonic))
                .map_err(|error| error.to_string())?;
            started_us.push(timestamp.as_micros());
            let start = Instant::now();
            let frame = draw(browser, ctx, palette, 520.);
            frame_us.push(frame.wall_us);
            thread_us.push(frame.thread_us);
            offsets.push(frame.offset);
            let entries = &browser.directory.as_ref().unwrap().entries;
            let loaded = frame
                .onscreen
                .iter()
                .filter(|&&i| {
                    exposures[i] += 1;
                    let ready = has_summary(browser, &entries[i])
                        && browser.previews.benchmark_raster_ready(&entries[i]);
                    painted[i] |= ready;
                    ready
                })
                .count();
            coverage.push([loaded, frame.onscreen.len()]);
            visible.push(frame.onscreen);
            std::thread::sleep(Duration::from_micros(16_667).saturating_sub(start.elapsed()));
        }
        if !offsets.iter().any(|y| *y > 0.) {
            return Err("The selected fixtures fit in the scroll viewport".into());
        }
        // Report ordinals and frame counts without publishing local filenames.
        let missed = exposures
            .iter()
            .enumerate()
            .filter_map(|(i, &frames)| (frames > 0 && !painted[i]).then_some([i, frames]))
            .collect::<Vec<_>>();
        let painted = painted.iter().filter(|&&shown| shown).count();
        Ok(json!({
            "scroll_us": frame_us, "scroll_thread_us": thread_us,
            "scroll_started_us": started_us, "onscreen": visible,
            "offsets": offsets, "coverage": coverage, "entries": count,
            "visited": painted + missed.len(), "painted": painted, "missed": missed,
        }))
    }
}

/// A useful poster can arrive well before a single timeline column. Track
/// the first timeline texture separately, including progressive updates.
struct FirstPaint {
    summary: Vec<Option<u64>>,
    content: Vec<Option<u64>>,
    timeline: Vec<Option<u64>>,
}

impl FirstPaint {
    fn new(count: usize) -> Self {
        Self {
            summary: vec![None; count],
            content: vec![None; count],
            timeline: vec![None; count],
        }
    }

    fn observe(&mut self, browser: &FileManager, elapsed: u64) {
        for (i, entry) in browser
            .directory
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .enumerate()
        {
            if self.content[i].is_none() && has_summary(browser, entry) {
                self.summary[i].get_or_insert(elapsed);
                if browser.previews.benchmark_raster_ready(entry) {
                    self.content[i] = Some(elapsed);
                }
            }
            if self.timeline[i].is_none()
                && let Some(Ok(video)) = browser.video_previews.get(entry)
                && video.texture.is_some()
            {
                self.timeline[i] = Some(elapsed);
            }
        }
    }
}

struct DrawnFrame {
    primitives: Vec<egui::ClippedPrimitive>,
    offset: f32,
    onscreen: Vec<usize>,
    wall_us: u64,
    thread_us: u64,
}

/// Keep the CPU time paired with the longest wall frame. A busy worker
/// pool can also preempt the UI during a relatively cheap frame.
#[derive(Default)]
struct FramePeak {
    frame: usize,
    wall_us: u64,
    thread_us: u64,
    max_thread_us: u64,
}

impl FramePeak {
    fn observe(&mut self, frame: usize, draw: &DrawnFrame) {
        self.max_thread_us = self.max_thread_us.max(draw.thread_us);
        if draw.wall_us > self.wall_us {
            self.wall_us = draw.wall_us;
            self.thread_us = draw.thread_us;
            self.frame = frame;
        }
    }
}

fn draw(
    browser: &mut FileManager,
    ctx: &egui::Context,
    palette: &AppPalette,
    height: f32,
) -> DrawnFrame {
    let cpu = clock_gettime(ClockId::ThreadCPUTime);
    let start = Instant::now();
    let size = egui::vec2(1200., height);
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
        ..Default::default()
    };
    let colors = WorkbenchColors::from_palette(palette);
    let mut offset = 0.;
    let mut onscreen = Vec::new();
    let mut output = ctx.run_ui(raw, |root| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(colors.canvas))
            .show(root, |ui| {
                if let Some(output) = browser.draw_list(ui, colors, palette) {
                    offset = output.offset;
                    onscreen = output.onscreen;
                }
            });
    });
    let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
    let wall_us = start.elapsed().as_micros() as u64;
    let elapsed = clock_gettime(ClockId::ThreadCPUTime) - cpu;
    // This headless host measures tessellation without a GPU backend.
    output.textures_delta.clear();
    DrawnFrame {
        primitives,
        offset,
        onscreen,
        wall_us,
        thread_us: elapsed.tv_sec as u64 * 1_000_000 + elapsed.tv_nsec as u64 / 1000,
    }
}

// Count a useful result, never a pending indicator or just a page count.
fn has_summary(browser: &FileManager, entry: &super::super::filesystem::Entry) -> bool {
    let previews = &browser.previews;
    if previews.pdf_pages.summary(&entry.path).is_some() {
        return true;
    }
    if let Some((_, views, _)) = previews.benchmark_scene(&entry.path) {
        return views > 0;
    }
    if let Some(error) = browser.containers.benchmark_outcome(entry) {
        return error.is_none();
    }
    if let Some(Ok(video)) = browser.video_previews.get(entry)
        && video.texture.is_some()
    {
        return true;
    }
    let Some(ready) = previews
        .cached(entry)
        .or_else(|| browser.music_previews.cached(entry))
    else {
        return false;
    };
    if ready.data.pdf_info().is_some() || ready.data.handwritten_info().is_some() {
        return previews
            .pdf_pages
            .benchmark_counts(&entry.path)
            .is_some_and(|[n, _]| n > 0);
    }
    !ready.data.transient_error
        && (ready.texture.is_some()
            || ready.data.document.is_some()
            || ready.data.midi_document.is_some()
            || !ready.data.waveform.is_empty()
            || ready.data.music.is_some()
            || ready.data.payload.benchmark_label() != "Empty")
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
                    .is_some_and(|(complete, _, _)| !complete)
            })
}

fn outcome(browser: &FileManager, entry: &super::super::filesystem::Entry) -> Value {
    if entry.system.is_some() && browser.previews.system_example.is_some() {
        return json!({"kind":"SystemFixture"});
    }
    if let Some((_, views, err)) = browser.previews.benchmark_scene(&entry.path) {
        return json!({"kind":"Scene","views":views,"error":err});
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_scroll_includes_dotfiles_and_packages_but_skips_links_and_descendants() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path();
        for i in 0..17 {
            std::fs::write(folder.join(format!("entry-{i}.txt")), b"test").unwrap();
        }
        std::fs::write(folder.join(".env"), b"PORT=8000").unwrap();
        let package = folder.join("data.zarr");
        std::fs::create_dir(&package).unwrap();
        std::fs::write(package.join(".zgroup"), br#"{"zarr_format":2}"#).unwrap();
        std::os::unix::fs::symlink(folder.join("entry-0.txt"), folder.join("alias")).unwrap();
        let mut case = Case {
            paths: vec![folder.to_owned()],
            interval_us: 0,
            redraws: 2,
            scroll_frames: 10,
            directory: true,
        };
        let browser = case.browser().unwrap();
        assert_eq!(browser.visible.len(), 19);
        let entries = &browser.directory.as_ref().unwrap().entries;
        assert!(
            entries
                .iter()
                .all(|entry| !entry.symlink && entry.path.parent() == Some(folder))
        );
        assert!(entries.iter().any(|entry| entry.path == package));
        let (ctx, palette) = appearance();
        let report = case.measure(&ctx, &palette).unwrap();
        let starts = report["scroll_started_us"].as_array().unwrap();
        let rows = report["onscreen"].as_array().unwrap();
        assert_eq!(starts.len(), case.scroll_frames);
        assert!(starts.windows(2).all(|ab| ab[0].as_u64() < ab[1].as_u64()));
        assert_eq!(rows.len(), case.scroll_frames);
        for (i, frame) in rows.iter().enumerate() {
            let indices = frame.as_array().unwrap();
            assert_eq!(
                indices.len() as u64,
                report["coverage"][i][1].as_u64().unwrap()
            );
            assert!(
                indices
                    .iter()
                    .all(|n| n.as_u64().unwrap() < entries.len() as u64)
            );
        }
        assert!(!report.to_string().contains(folder.to_str().unwrap()));
        case.scroll_frames = 0;
        assert!(case.browser().is_err());
        case.directory = false;
        case.paths = entries.iter().map(|entry| entry.path.clone()).collect();
        assert!(case.browser().is_err());
    }
}
