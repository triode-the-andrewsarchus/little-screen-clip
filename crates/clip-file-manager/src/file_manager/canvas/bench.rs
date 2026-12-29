//! Opt-in, read-only benchmark. Set LITTLE_CLIP_CANVAS_BOARD to a local .canvas
//! and run cargo test --release -p clip-file-manager --lib profile_local_canvas
//! -- --ignored --nocapture --test-threads=1. Set LITTLE_CLIP_CANVAS_4K=1 for
//! 3840x2160 instead of 1920x1080. No path or media content is logged.
use super::*;
use egui::{Event, PointerButton};
use std::time::{Duration, Instant};

fn memory() -> (u64, u64) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let kib = |key: &str| {
        status
            .lines()
            .find_map(|l| l.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()
    };
    (
        kib("VmRSS:").unwrap_or_default(),
        kib("VmHWM:").unwrap_or_default(),
    )
}

struct Run {
    ctx: egui::Context,
    palette: AppPalette,
    viewer: Viewer,
    size: Vec2,
}

const CENTER: Pos2 = pos2(760., 540.);

fn button(pressed: bool) -> Event {
    Event::PointerButton {
        pos: CENTER,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

fn drag(i: usize) -> Vec<Event> {
    let t = i as f32 * std::f32::consts::TAU / 120.;
    let pos = CENTER + vec2(260. * t.sin(), 155. * (2. * t).sin());
    vec![Event::PointerMoved(pos)]
}

impl Run {
    fn frame(&mut self, events: Vec<Event>) -> (f64, f64, usize) {
        let start = Instant::now();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            max_texture_side: Some(4096),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_pass(input, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    self.viewer
                        .ui(ui, &mut false, &self.palette, &mut Default::default());
                })
            });
        });
        let built = ms(start);
        let shapes = self
            .ctx
            .tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        let tessellated = ms(start);
        let textures = self
            .viewer
            .assets
            .textures
            .values()
            .chain(self.viewer.assets.upgrades())
            .map(TextureHandle::id)
            .collect::<std::collections::HashSet<_>>();
        let drawn = shapes
            .iter()
            .filter_map(|s| match &s.primitive {
                egui::epaint::Primitive::Mesh(m) if textures.contains(&m.texture_id) => {
                    Some(m.texture_id)
                }
                _ => None,
            })
            .collect::<std::collections::HashSet<_>>()
            .len();
        output.textures_delta.clear();
        (tessellated, built, drawn)
    }

    fn settle(&mut self, label: &str) -> usize {
        let start = Instant::now();
        let mut drawn = self.frame(vec![]).2;
        while self.viewer.assets.details_pending() {
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(16));
            drawn = self.frame(vec![]).2;
        }
        let upgrades = self.viewer.assets.upgrades();
        let bytes: usize = self
            .viewer
            .assets
            .upgrades()
            .map(TextureHandle::byte_size)
            .sum();
        println!(
            "{label} detail_ms={:.1} upgraded={} detail_mib={:.2} rss_mib={:.1}",
            ms(start),
            upgrades.len(),
            bytes as f64 / 1048576.,
            memory().0 as f64 / 1024.
        );
        drawn
    }

    fn pan(&mut self, label: &str) {
        self.frame(vec![Event::PointerMoved(CENTER), button(true)]);
        let mut times = vec![];
        let mut build = 0.;
        let mut drawn = 0;
        let mut last = self.viewer.center;
        let mut moved = 0;
        for i in 0..370 {
            let (frame, ui, images) = self.frame(drag(i));
            if self.viewer.center != last {
                moved += 1;
            }
            last = self.viewer.center;
            if i >= 10 {
                times.push(frame);
                build += ui;
                drawn += images;
            }
        }
        self.frame(vec![button(false)]);
        assert!(moved > 355, "Pan input did not move the view");
        report(label, times, build, drawn);
    }
}

fn report(label: &str, mut times: Vec<f64>, build: f64, drawn: usize) {
    times.sort_by(f64::total_cmp);
    let n = times.len();
    let mean = times.iter().sum::<f64>() / n as f64;
    let ui = build / n as f64;
    let slow = times.iter().filter(|&&t| t > 1000. / 60.).count();
    println!(
        "{label} frames={n} ui_ms={ui:.3} tess_ms={:.3} median_ms={:.3} p95_ms={:.3} p99_ms={:.3} worst_ms={:.3} over_16.67={slow} mean_drawn={:.1}",
        mean - ui,
        times[n / 2],
        times[n * 95 / 100],
        times[n * 99 / 100],
        times[n - 1],
        drawn as f64 / n as f64
    );
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

#[test]
#[ignore = "requires LITTLE_CLIP_CANVAS_BOARD and an optimized build"]
fn profile_local_canvas() {
    let path = std::path::PathBuf::from(std::env::var_os("LITTLE_CLIP_CANVAS_BOARD").unwrap());
    let ctx = egui::Context::default();
    let palette = AppPalette::default();
    crate::ui_ext::configure_workbench_style(&ctx);
    crate::ui_appearance::apply_visuals(&ctx, &palette);
    let size = if std::env::var("LITTLE_CLIP_CANVAS_4K").is_ok_and(|v| v == "1") {
        vec2(3840., 2160.)
    } else {
        vec2(1920., 1080.)
    };
    println!("viewport={size:?}");
    let rss = memory().0;
    let start = Instant::now();
    let viewer = Viewer::load(&path, &AtomicBool::new(false), CompanionScope::Local).unwrap();
    let open = ms(start);
    let mut run = Run {
        ctx,
        palette,
        viewer,
        size,
    };
    let (_, _, first_drawn) = run.frame(vec![Event::PointerMoved(CENTER), button(true)]);
    let first = ms(start);
    let mut first_media = (first_drawn > 0).then_some(first);
    let mut times = Vec::new();
    let mut build = 0.;
    let mut count = 0;
    while run.viewer.assets.loading() {
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "media did not settle"
        );
        let tick = Instant::now();
        let (frame, ui, images) = run.frame(drag(times.len() + 1));
        if images > 0 {
            first_media.get_or_insert_with(|| ms(start));
        }
        build += ui;
        times.push(frame);
        count += images;
        if run.viewer.assets.loading() {
            std::thread::sleep(Duration::from_millis(16).saturating_sub(tick.elapsed()));
        }
    }
    let ready = ms(start);
    if !times.is_empty() {
        report("streaming", times, build, count);
    }
    run.frame(vec![button(false)]);
    run.viewer.center = None;
    let drawn = run.settle("overview");
    let assets = &run.viewer.assets;
    println!("cards={} {}", assets.cards.len(), assets.status());
    for tile in &run.viewer.scene.tiles {
        if let Some(name) = &tile.resource
            && assets.texture(name).is_none()
            && !assets.notes.contains_key(name)
            && !assets.cards.contains_key(name)
        {
            println!("missing tile type {:?}", Path::new(name).extension());
        }
    }
    let previews = assets.textures.len();
    let bytes: usize = assets.textures.values().map(TextureHandle::byte_size).sum();
    println!(
        "nodes={} edges={} textures={} drawn={} notes={} textures_mib={:.2} load_ms={open:.2} first_frame_ms={first:.2} first_image_ms={first_media:.2?} settled_ms={ready:.2}",
        run.viewer.doc.nodes.len(),
        run.viewer.doc.edges.len(),
        assets.textures.len(),
        drawn,
        assets.notes.len(),
        bytes as f64 / 1048576.
    );
    run.pan("fit");
    run.viewer.scale = Some(1.);
    run.viewer.center = None;
    run.settle("zoom");
    run.pan("one_to_one");
    run.viewer.scale = None;
    run.viewer.center = None;
    run.settle("return_to_fit");
    run.viewer.scale = Some(1.);
    run.settle("return_to_zoom");
    run.viewer
        .assets
        .simulate_capacity(assets::Capacity::Pressured);
    run.settle("simulated_pressure");
    assert_eq!(run.viewer.assets.upgrades().len(), 0);
    assert_eq!(run.viewer.assets.textures.len(), previews);
    let (end, peak) = memory();
    println!(
        "rss_before_mib={:.2} rss_after_mib={:.2} peak_rss_mib={:.2}",
        rss as f64 / 1024.,
        end as f64 / 1024.,
        peak as f64 / 1024.
    );
}
