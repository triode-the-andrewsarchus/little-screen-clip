//! One opt-in live web tile per viewer. No page load on hover or selection.
mod browser;
use super::*;
use little_clip_core::{BackgroundJobs, jobs::task::Task};
use std::{
    sync::{LazyLock, mpsc},
    time::Duration,
};

static PAGES: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(1, 1));

enum Destination {
    Web(url::Url),
    Offline(Arc<str>),
}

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
    fn start(ctx: egui::Context, index: usize, destination: Destination, ratio: f32) -> Self {
        let (input, actions) = mpsc::sync_channel(16);
        let (frames, rx) = mpsc::sync_channel(1);
        let size = if ratio >= 1. {
            [1024, (1024. / ratio).max(120.) as u32]
        } else {
            [(1024. * ratio).max(120.) as u32, 1024]
        };
        let task = Task::start_unbounded(&PAGES, move |token| {
            let result = browser::run(destination, size, actions, frames, ctx.clone(), token);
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
        self.send_input(area, pointer, wheel, click, tex)
    }
    pub(super) fn send_input(
        &self,
        area: Rect,
        pointer: Pos2,
        wheel: f32,
        click: bool,
        tex: &TextureHandle,
    ) -> bool {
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

pub(super) enum Active {
    Embedded {
        index: usize,
        url: url::Url,
        id: egui::Id,
    },
    Chromium(Page),
}

impl Active {
    pub fn index(&self) -> usize {
        match self {
            Self::Embedded { index, .. } => *index,
            Self::Chromium(page) => page.index,
        }
    }

    pub fn chromium(&self) -> Option<&Page> {
        match self {
            Self::Chromium(page) => Some(page),
            _ => None,
        }
    }

    pub(super) fn focused(&mut self, ui: &mut Ui) {
        let rect = ui.available_rect_before_wrap();
        if let Self::Chromium(page) = self {
            page.poll(ui.ctx());
            let response = ui.allocate_rect(rect, egui::Sense::click());
            if let Some(tex) = &page.texture {
                ui.painter_at(rect).image(
                    tex.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    egui::Color32::WHITE,
                );
                if let Some((pointer, wheel)) =
                    hover_wheel(ui.ctx(), rect, &response, Wheel::Vertical)
                {
                    page.send_input(rect, pointer, wheel.y, response.clicked(), tex);
                }
            }
        } else {
            self.show(
                ui,
                rect,
                CanvasTransform {
                    world: rect.center(),
                    screen: rect.center(),
                    scale: 1.,
                },
            );
        }
    }

    pub fn show(&self, board: &mut Ui, tile: Rect, view: CanvasTransform) {
        let Self::Embedded { id, url, .. } = self else {
            return;
        };
        // Limit the offscreen browser surface even when a node has enormous
        // world coordinates. Keep the page alive while panning off screen.
        let bounds = Rect::from_min_max(view.point(tile.min), view.point(tile.max));
        let area = bounds.intersect(board.clip_rect());
        if area.width() < 32. || area.height() < 32. {
            let _ = egui_webview::WebView::keep_alive(board.ctx(), *id);
            return;
        }
        let size = area
            .size()
            .min(vec2(2048., 1536.) / board.ctx().pixels_per_point());
        let rect = Rect::from_center_size(area.center(), size);
        let mut ui = board.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        ui.set_clip_rect(rect);
        egui_webview::WebView::new(*id)
            .url(url)
            .size(size)
            .show(&mut ui);
    }
}

/// A local page never enters the online address or CEF navigation paths.
#[derive(Default)]
pub(in crate::file_manager) struct Offline(Option<Active>);

impl Offline {
    pub(in crate::file_manager) fn show(&mut self, ui: &mut Ui, source: &Arc<str>) -> bool {
        let ratio = ui
            .available_rect_before_wrap()
            .aspect_ratio()
            .clamp(0.5, 3.);
        ui.horizontal(|ui| {
            if let Some(Active::Chromium(page)) = &self.0 {
                if ui.button("Reader view").clicked() {
                    self.0 = None;
                } else {
                    ui.add(egui::Label::new(&page.status).truncate());
                }
            } else if ui.button("Show offline layout")
                .on_hover_text("Use installed Chromium with inline styles. Scroll only, no scripts or external resources.")
                .clicked() {
                self.0 = Some(Active::Chromium(Page::start(ui.ctx().clone(), 0,
                    Destination::Offline(source.clone()), ratio)));
            }
        });
        if let Some(page) = &mut self.0 {
            page.focused(ui);
            return true;
        }
        false
    }
}

#[derive(Default)]
pub(in crate::file_manager) struct Shortcut(Option<Active>);

impl Shortcut {
    pub(in crate::file_manager) fn show(&mut self, ui: &mut Ui, url: &str) {
        ui.hyperlink(url);
        controls(ui, &mut self.0, 0, url, ui.available_rect_before_wrap());
        if let Some(page) = &mut self.0 {
            page.focused(ui);
        }
    }
}

pub(super) fn controls(
    ui: &mut Ui,
    page: &mut Option<Active>,
    index: usize,
    raw: &str,
    tile: Rect,
) {
    let Some(url) = address(raw) else {
        ui.weak("Only HTTP and HTTPS pages can be embedded.");
        return;
    };
    if let Some(current) = page.as_ref().filter(|p| p.index() == index) {
        match current {
            Active::Chromium(page) => {
                ui.small(&page.status);
                ui.weak("Click or scroll inside the page. Zoom from outside the tile.");
            }
            Active::Embedded { id, .. } => {
                ui.horizontal(|ui| {
                    if ui.button("Back").clicked() {
                        egui_webview::WebView::back(ui.ctx(), *id);
                    }
                    if ui.button("Forward").clicked() {
                        egui_webview::WebView::forward(ui.ctx(), *id);
                    }
                    if ui.button("Reload").clicked() {
                        egui_webview::WebView::reload(ui.ctx(), *id);
                    }
                });
                ui.weak("Click inside the page to type. Zoom from outside the tile.");
            }
        }
        if ui.button("Close page").clicked() {
            *page = None;
        }
        return;
    }
    ui.weak(
        "Loading connects to this site. Embedded pages share a temporary profile for this run.",
    );
    let installed = matches!(
        egui_webview::cef_status(),
        egui_webview::CefInstallStatus::Installed
    );
    if !installed {
        ui.collapsing("Enable keyboard input with embedded Chromium", |ui| {
            egui_webview::cef_install_ui(ui);
        });
    }
    if installed && ui.button("Load web page").clicked() {
        *page = Some(Active::Embedded {
            index,
            id: ui.make_persistent_id(("canvas-page", index, url.as_str())),
            url,
        });
    } else if ui
        .button(if installed {
            "Use system Chromium"
        } else {
            "Load web page"
        })
        .on_hover_text("Use installed Chromium or Chrome with mouse input only")
        .clicked()
    {
        *page = Some(Active::Chromium(Page::start(
            ui.ctx().clone(),
            index,
            Destination::Web(url),
            tile.aspect_ratio(),
        )));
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
