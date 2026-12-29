//! One opt-in live web tile per viewer. No page load on hover or selection.
mod browser;
use super::*;
use little_clip_core::{BackgroundJobs, jobs::task::Task};
use std::{
    sync::{LazyLock, mpsc},
    time::Duration,
};

static PAGES: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(1, 1));

struct Action {
    x: f32,
    y: f32,
    wheel: f32,
}
struct Frame {
    pixels: ColorImage,
    address: String,
}

pub(super) struct Page {
    pub index: usize,
    task: Option<Task<std::io::Result<()>>>,
    input: mpsc::SyncSender<Action>,
    frames: mpsc::Receiver<Frame>,
    pub texture: Option<TextureHandle>,
    status: String,
}

fn address(raw: &str) -> Option<url::Url> {
    let url = url::Url::parse(raw).ok()?;
    (matches!(url.scheme(), "https" | "http")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.as_str().len() <= 2048)
        .then_some(url)
}

impl Page {
    fn start(ctx: egui::Context, index: usize, url: url::Url, ratio: f32) -> Self {
        let (input, actions) = mpsc::sync_channel(16);
        let (frames, rx) = mpsc::sync_channel(1);
        let size = if ratio >= 1. {
            [1024, (1024. / ratio).max(120.) as u32]
        } else {
            [(1024. * ratio).max(120.) as u32, 1024]
        };
        let task = Task::start_unbounded(&PAGES, move |token| {
            let result = browser::run(url, size, actions, frames, ctx.clone(), token);
            ctx.request_repaint();
            result
        });
        Self {
            index,
            task: Some(task),
            input,
            frames: rx,
            texture: None,
            status: "Connecting…".into(),
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Ok(frame) = self.frames.try_recv() {
            self.status = frame.address;
            if let Some(texture) = &mut self.texture {
                texture.set(frame.pixels, egui::TextureOptions::LINEAR);
            } else {
                self.texture = Some(ctx.load_texture(
                    "canvas-web",
                    frame.pixels,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        if let Some(result) = self.task.as_ref().and_then(Task::poll) {
            self.task = None;
            self.status = match result {
                Err(error) => error.to_string(),
                Ok(Err(error)) => error.to_string(),
                Ok(Ok(())) => "Page closed".into(),
            };
        } else if self.task.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    pub fn interact(
        &self,
        scene: &paint::Scene,
        view: CanvasTransform,
        pointer: Pos2,
        wheel: f32,
        click: bool,
    ) -> bool {
        let Some(tex) = &self.texture else {
            return false;
        };
        if scene.at(view, pointer) != Some(self.index) {
            return false;
        }
        let tile = scene.tiles[self.index].rect;
        let area = Rect::from_min_max(view.point(tile.min), view.point(tile.max));
        let pt = (pointer - area.min) / area.size() * tex.resolution_vec2();
        if click || wheel != 0. {
            let _ = self.input.try_send(Action {
                x: pt.x,
                y: pt.y,
                wheel: -wheel,
            });
        }
        true
    }
}

pub(super) fn controls(ui: &mut Ui, page: &mut Option<Page>, index: usize, raw: &str, tile: Rect) {
    let Some(url) = address(raw) else {
        ui.weak("Only HTTP and HTTPS pages can be embedded.");
        return;
    };
    if let Some(current) = page.as_ref().filter(|p| p.index == index) {
        ui.small(&current.status);
        ui.weak("Click or scroll inside the page. Zoom from outside the tile.");
        if ui.button("Close page").clicked() {
            *page = None;
        }
    } else {
        ui.weak("Loading this page connects to the site in a temporary Chromium profile.");
        if ui.button("Load web page").clicked() {
            *page = Some(Page::start(
                ui.ctx().clone(),
                index,
                url,
                tile.aspect_ratio(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_web_addresses_without_credentials() {
        for bad in [
            "file:///etc/passwd",
            "about:blank",
            "data:text/plain,hi",
            "https://guest:pass@example.org",
            "javascript:alert(1)",
            "chrome://settings",
            "//example.org",
        ] {
            assert!(address(bad).is_none());
        }
        assert!(address("https://example.org/path?name=hello#part").is_some());
    }
}
