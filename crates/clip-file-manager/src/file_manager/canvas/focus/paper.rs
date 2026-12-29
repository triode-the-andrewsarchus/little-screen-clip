use super::*;
use little_clip_core::ImageThumbnail;

pub(in crate::file_manager) struct Paper {
    file: Arc<File>,
    // Notebook readers select their decoder by suffix. Keep the isolated,
    // named source alive for page changes and high-resolution redraws.
    notebook: Option<Arc<TempDir>>,
    source: FileSource,
    pub(in crate::file_manager) count: usize,
    page: usize,
    texture: Option<TextureHandle>,
    job: Option<Task<Option<ImageThumbnail>>>,
    requested: u32,
    failure: bool,
}
impl Paper {
    pub fn new(file: &File, sub: &str, token: &AtomicBool) -> Result<Self, String> {
        let count = little_clip_core::pdf::get_pdf_info_cancellable(&held(file), token)?.page_count;
        Self::pages(file, sub, count, None)
    }

    pub fn notebook(
        path: &Path,
        dir: TempDir,
        sub: &str,
        token: &AtomicBool,
    ) -> Result<Self, String> {
        let count = little_clip_core::notebook::inspect(path, token)?
            .pages
            .len();
        let file = little_clip_core::kernel_interface::open_content(path, true)
            .map_err(|e| e.to_string())?;
        Self::pages(&file, sub, count, Some(Arc::new(dir)))
    }

    fn pages(
        file: &File,
        sub: &str,
        count: usize,
        notebook: Option<Arc<TempDir>>,
    ) -> Result<Self, String> {
        let source = FileSource::capture_file(file)?;
        let count = count.max(1);
        let page = sub
            .trim_start_matches('#')
            .split('&')
            .find_map(|part| part.strip_prefix("page=")?.parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, count);
        Ok(Self {
            notebook,
            file: Arc::new(file.try_clone().map_err(|e| e.to_string())?),
            source,
            count,
            page,
            texture: None,
            job: None,
            requested: 0,
            failure: false,
        })
    }
    pub fn show(&mut self, ui: &mut Ui, plane: &mut Plane) {
        let before = self.page;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.page > 1, egui::Button::new("Previous"))
                .clicked()
            {
                self.page -= 1;
            }
            ui.add(egui::DragValue::new(&mut self.page).range(1..=self.count));
            ui.label(format!("of {}", self.count));
            if ui
                .add_enabled(self.page < self.count, egui::Button::new("Next"))
                .clicked()
            {
                self.page += 1;
            }
            if self.job.is_some() {
                ui.spinner();
            }
            if self.failure && ui.button("Retry page").clicked() {
                self.requested = 0;
            }
        });
        if self.page != before {
            self.job = None;
            self.texture = None;
            self.requested = 0;
            *plane = Plane::default();
        }
        self.poll(ui.ctx());
        let base = ui.available_size().max_elem() * ui.ctx().pixels_per_point();
        let want = (base * plane.factor.unwrap_or(1.)).clamp(512., 4096.) as u32;
        if self.requested == 0 || (self.job.is_none() && want > self.requested) {
            self.request(want.next_power_of_two());
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        if let Some(tex) = &self.texture {
            let (clip, rect) = plane.region(ui, tex.resolution_vec2());
            display(ui, tex, clip, rect);
        } else if self.failure {
            ui.weak("Page unavailable");
        }
    }
    fn request(&mut self, edge: u32) {
        let file = self.file.clone();
        let source = self.source.clone();
        let notebook = self.notebook.clone();
        let page = self.page;
        self.requested = edge;
        self.failure = false;
        self.job = Some(Task::start(&JOBS, Duration::from_secs(20), move |token| {
            source.check_file(&file).ok()?;
            let path = held(&file);
            let input = if notebook.is_some() {
                source.path()
            } else {
                &path
            };
            let pixels = files::pdf_strip::load_page(input, page, edge, token).image?;
            source.check_file(&file).ok()?;
            Some(pixels)
        }));
    }
    fn poll(&mut self, ctx: &egui::Context) {
        let Some(task) = &self.job else { return };
        let Some(result) = task.poll() else {
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        };
        self.job = None;
        if let Ok(Some(image)) = result {
            self.texture = Some(files::shelf::preview::upload_texture(
                ctx,
                "canvas-page",
                &image,
                egui::TextureOptions::LINEAR,
            ))
        } else {
            self.failure = true
        }
    }
}
