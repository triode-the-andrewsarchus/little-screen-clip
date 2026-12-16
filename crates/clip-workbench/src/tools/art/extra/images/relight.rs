mod inference;
use super::*;
use crate::BackgroundJobs;
use crate::tools::view::value_slider;
use inference::Lighting;
use little_clip_core::jobs::task::Task;
use std::time::{Duration, Instant};

const DIRECTIONS: [(&str, &str); 5] = [
    ("Auto", "prompt"),
    ("Left", "left"),
    ("Right", "right"),
    ("Above", "above"),
    ("Below", "below"),
];
const QUALITY: [(&str, u32); 3] = [("Draft", 512), ("Standard", 768), ("Fine", 1024)];

#[derive(Clone, PartialEq)]
struct Settings {
    prompt: String,
    direction: usize,
    quality: usize,
    steps: u8,
    seed: u32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            prompt: String::new(),
            direction: 0,
            quality: 1,
            steps: 16,
            seed: 42,
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
struct Mix {
    preserve: bool,
    amount: u8,
}
impl Default for Mix {
    fn default() -> Self {
        Self {
            preserve: true,
            amount: 75,
        }
    }
}

struct Running {
    task: Task<Result<Lighting, String>>,
    started: Instant,
}

#[derive(Clone)]
struct Preview {
    lighting: Arc<Lighting>,
    mix: Mix,
    ctx: Context,
}
impl PartialEq for Preview {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.lighting, &other.lighting) && self.mix == other.mix
    }
}
struct Frame {
    pixels: RgbaImage,
    texture: TextureHandle,
}
fn preview(request: Preview, cancel: &AtomicBool) -> Result<Arc<Frame>, String> {
    let pixels = request
        .lighting
        .apply(&request.lighting.display, request.mix, cancel)?;
    let texture = request.ctx.load_texture(
        "relit preview",
        egui::ColorImage::from_rgba_unmultiplied(
            [pixels.width() as usize, pixels.height() as usize],
            &pixels,
        ),
        egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
    );
    Ok(Arc::new(Frame { pixels, texture }))
}

#[derive(Default)]
pub(in crate::tools::art::extra) struct Studio {
    settings: Settings,
    source: Option<std::sync::Weak<RgbaImage>>,
    running: Option<Running>,
    result: Option<Arc<Lighting>>,
    error: String,
    mix: Mix,
    preview: Cache<Preview, Arc<Frame>>,
    view: view::View,
}
impl Studio {
    pub(in crate::tools::art::extra) fn suspend(&mut self) {
        // Dropping Task signals CommandRequest and retires stale delivery.
        self.running = None;
        self.preview.cancel();
    }

    fn source_changed(&mut self, art: &Artwork) {
        let identity = Arc::downgrade(&art.full);
        if self
            .source
            .as_ref()
            .is_some_and(|old| old.ptr_eq(&identity))
        {
            return;
        }
        self.source = Some(identity);
        self.result = None;
        self.suspend();
        self.error.clear();
        self.preview = Cache::default();
        self.view = view::View::default();
    }

    fn poll(&mut self, ui: &mut Ui) {
        let Some(run) = &self.running else {
            return;
        };
        ui.ctx().request_repaint_after(Duration::from_millis(80));
        let Some(reply) = run.task.poll() else {
            return;
        };
        let stopped = run.task.token.load(Ordering::Relaxed);
        self.running = None;
        if stopped {
            return;
        }
        match reply.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(result) => {
                self.result = Some(Arc::new(result));
                self.preview = Cache::default();
            }
            Err(error) => self.error = error,
        }
    }

    fn run_button(&mut self, ui: &mut Ui, art: &Artwork) {
        if let Some(run) = &self.running {
            ui.horizontal(|ui| {
                ui.spinner();
                if run.task.token.load(Ordering::Relaxed) {
                    ui.weak("Stopping…");
                } else {
                    ui.monospace(format!(
                        "Relighting  {:.1} s",
                        run.started.elapsed().as_secs_f32()
                    ));
                    if ui.button("Cancel").clicked() {
                        run.task.token.store(true, Ordering::Relaxed);
                    }
                }
            });
            return;
        }
        let button = egui::Button::new(if self.result.is_some() {
            "Relight again"
        } else {
            "Relight photo"
        })
        .selected(true)
        .min_size(vec2(ui.available_width(), 36.));
        if ui
            .add_enabled(!self.settings.prompt.trim().is_empty(), button)
            .on_disabled_hover_text("Describe the lighting to start.")
            .clicked()
        {
            let settings = self.settings.clone();
            let source = Source(art.full.clone());
            self.error.clear();
            self.running = Some(Running {
                started: Instant::now(),
                task: Task::start_unbounded(BackgroundJobs::global(), move |stop| {
                    inference::generate(settings, source, stop)
                }),
            });
            ui.ctx().request_repaint();
        }
    }

    fn controls(&mut self, ui: &mut Ui, art: &Artwork) {
        ui.add_enabled_ui(self.running.is_none(), |ui| {
            self.settings.controls(ui);
            if let Some(prior) = &self.result
                && prior.settings != self.settings
            {
                ui.horizontal_wrapped(|ui| {
                    ui.weak("Previous result");
                    if ui.button("Restore settings").clicked() {
                        self.settings = prior.settings.clone();
                    }
                });
            }
        });
        self.run_button(ui, art);
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
    }

    fn output(&mut self, ui: &mut Ui, art: &Artwork, files: &mut Files, light: Arc<Lighting>) {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mix.preserve, true, "Preserve detail")
                .on_hover_text(
                    "Apply only the changes in light and color to the original texture.",
                );
            ui.selectable_value(&mut self.mix.preserve, false, "Model render")
                .on_hover_text("Use generated pixels. The model can change details.");
        });
        ui.horizontal(|ui| {
            ui.label("Strength");
            ui.spacing_mut().slider_width = (ui.available_width() - 70.).max(60.);
            value_slider(
                ui,
                "888%",
                egui::Slider::new(&mut self.mix.amount, 0..=100).suffix("%"),
            );
        });
        let source = art.full.clone();
        let mix = self.mix;
        files.png_export(ui, "relit.png", move |stop| light.apply(&source, mix, stop));
    }

    pub(super) fn show(&mut self, ui: &mut Ui, art: &Artwork, height: f32, files: &mut Files) {
        self.source_changed(art);
        self.poll(ui);
        crate::tools::layout::split(ui, height, 330., |settings, preview_ui| {
            self.controls(settings, art);
            let Some(result) = self.result.clone() else {
                settings.weak("The original photo stays untouched.");
                self.view.original(preview_ui, art, height);
                return;
            };
            self.output(settings, art, files, result.clone());
            self.view
                .controls(preview_ui, &["Split", "Original", "Relit", "Blink"]);
            let key = Preview {
                lighting: result,
                mix: self.mix,
                ctx: preview_ui.ctx().clone(),
            };
            let frame = self
                .preview
                .get(preview_ui, false, key, preview)
                .cloned()
                .or_else(|| self.preview.updating().map(|(_, f)| f.clone()));
            self.view.canvas(
                preview_ui,
                art,
                frame.as_ref().map(|f| &f.pixels),
                frame.as_ref().map(|f| &f.texture),
                (preview_ui.available_height() - 34.).max(140.),
                None,
            );
        });
    }
}

impl Settings {
    fn controls(&mut self, ui: &mut Ui) {
        ui.add(
            egui::TextEdit::multiline(&mut self.prompt)
                .desired_width(ui.available_width())
                .desired_rows(3)
                .hint_text("Describe the lighting…\nWarm sunlight through a window\nBlue neon with soft pink shadows")
                .char_limit(400),
        )
        .on_hover_text("Write your own lighting prompt. Short descriptions work best.");
        ui.strong("Direction");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.spacing_mut().button_padding.x = 6.;
            choices(ui, &mut self.direction, &DIRECTIONS.map(|(label, _)| label));
        })
        .response
        .on_hover_text("Auto follows the prompt without a directional light source.");
        let label = |ui: &mut Ui, text: &str| {
            crate::tools::view::aligned(ui, 52., crate::CONTROL_HEIGHT, egui::Label::new(text));
        };
        ui.horizontal(|ui| {
            label(ui, "Quality");
            egui::ComboBox::from_id_salt("ic_quality")
                .selected_text(format!(
                    "{} · {} px",
                    QUALITY[self.quality].0, QUALITY[self.quality].1
                ))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (i, (label, edge)) in QUALITY.iter().enumerate() {
                        ui.selectable_value(&mut self.quality, i, format!("{label} · {edge} px"));
                    }
                })
                .response
                .on_hover_text(
                    "Longest edge processed by IC-Light. Export keeps the original dimensions.",
                );
        });
        ui.horizontal(|ui| {
            label(ui, "Steps");
            ui.spacing_mut().slider_width =
                (ui.available_width() - ui.spacing().interact_size.x - ui.spacing().item_spacing.x)
                    .max(65.);
            ui.add(egui::Slider::new(&mut self.steps, 6..=40))
                .on_hover_text("More steps take longer and can refine the lighting.");
        });
        let compact = ui.available_width() < 313.;
        if compact {
            ui.label("Seed");
        }
        ui.horizontal(|ui| {
            if !compact {
                label(ui, "Seed");
            }
            let dice =
                crate::Icon::Dice.image_tinted(crate::CONTROL_ICON_SIZE, ui.visuals().text_color());
            let gap = ui.spacing().item_spacing.x;
            let width = (ui.available_width() - crate::CONTROL_HEIGHT - gap).max(190.);
            ui.allocate_ui(vec2(width, crate::CONTROL_HEIGHT), |ui| {
                // Reserve ten digits, so changing the seed never moves the dice.
                ui.spacing_mut().interact_size.x = 116.;
                ui.spacing_mut().slider_width =
                    (width - ui.spacing().interact_size.x - gap).max(60.);
                ui.add(
                    egui::Slider::new(&mut self.seed, 0..=u32::MAX)
                        .smart_aim(false)
                        .drag_value_speed(1.),
                )
                .on_hover_text(
                    "Change the seed for a variation. Click the number to enter an exact seed.",
                );
            });
            if ui
                .add_sized([crate::CONTROL_HEIGHT; 2], egui::Button::image(dice))
                .on_hover_text("Choose a random seed")
                .clicked()
            {
                self.seed = rand::random();
            }
        });
    }
}
