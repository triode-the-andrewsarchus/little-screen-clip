//! A private editor connection belongs to one bounded background job. Only
//! one request and one frame can be in flight. Never wait on X11 from egui.
use super::input::Input;
use crate::arrangement::bridge::{Authorized, Frame, Gesture};
use clip_timeline::Slot;
use egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions, Ui, vec2};
use little_clip_core::{BackgroundJobs, jobs::task::Task};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, LazyLock,
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};

static EDITORS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::new_named(6, 6, "device-editor"));

struct Request {
    width: u32,
    events: Vec<[u32; 3]>,
    snapshot: bool,
}
struct Update {
    image: Option<ColorImage>,
    values: Vec<(u32, f64)>,
    state: Option<Arc<str>>,
}

impl Update {
    fn from_frame(frame: Frame, previous: &mut (u32, Vec<u8>)) -> Self {
        let image = if previous.0 == frame.width && previous.1 == frame.bgrx {
            None
        } else {
            let pixels = frame
                .bgrx
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| Color32::from_rgb(b[2], b[1], b[0]))
                .collect();
            *previous = (frame.width, frame.bgrx);
            Some(ColorImage::new(
                [frame.width as usize, frame.height as usize],
                pixels,
            ))
        };
        Self {
            image,
            values: frame.parameters,
            state: frame.state,
        }
    }
}

#[derive(Clone)]
pub(super) struct Settings {
    pub state: Option<Arc<str>>,
    pub values: BTreeMap<u32, f64>,
}
impl Settings {
    pub fn matches(&self, s: &Slot) -> bool {
        self.state == s.state && self.values == s.values
    }
}

pub(super) struct Editor {
    fingerprint: String,
    known: Settings,
    worker: Task<Result<(), String>>,
    send: SyncSender<Request>,
    receive: Receiver<Update>,
    image: Option<TextureHandle>,
    input: Input,
    gesture: Gesture,
    touching: bool,
    busy: bool,
    committing: bool,
    pub visible: bool,
    last: Instant,
    width: u32,
}

impl Editor {
    pub fn start(ctx: &Context, auth: Authorized, s: &Slot, rate: u32) -> Self {
        let (send, stream) = mpsc::sync_channel::<Request>(1);
        let (result, receive) = mpsc::sync_channel(1);
        let slot = s.clone();
        let gesture = auth.gesture(s.id);
        let ctx = ctx.clone();
        let worker = Task::start_unbounded(&EDITORS, move |cancel| {
            let mut editor = auth.editor(&slot, rate, cancel)?;
            let mut previous = (0, Vec::new());
            while let Ok(request) = stream.recv() {
                let frame = editor.poll(
                    request.width,
                    &request.events,
                    true,
                    request.snapshot,
                    cancel,
                )?;
                if result
                    .send(Update::from_frame(frame, &mut previous))
                    .is_err()
                {
                    break;
                }
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
            editor.finish(cancel)
        });
        Self {
            fingerprint: s.fingerprint.clone(),
            known: Settings {
                state: s.state.clone(),
                values: s.values.clone(),
            },
            worker,
            send,
            receive,
            image: None,
            input: Input::default(),
            gesture,
            touching: false,
            busy: false,
            visible: false,
            committing: false,
            last: Instant::now(),
            width: 0,
        }
    }
    pub fn synced(&self, s: &Slot) -> bool {
        self.fingerprint == s.fingerprint && self.known.matches(s)
    }
    pub fn pending(&self) -> bool {
        self.committing || self.input.edited
    }
    pub fn poll(&mut self, ctx: &Context) -> Result<Option<Settings>, String> {
        if let Some(done) = self.worker.poll() {
            done.map_err(|e| e.to_string())??;
            return Err("Editor closed".into());
        }
        let mut settings = None;
        if let Ok(update) = self.receive.try_recv() {
            self.busy = false;
            self.gesture.sample(&update.values, self.touching);
            if let Some(image) = update.image {
                match &mut self.image {
                    Some(handle) => handle.set(image, TextureOptions::LINEAR),
                    None => {
                        self.image =
                            Some(ctx.load_texture("device-editor", image, TextureOptions::LINEAR))
                    }
                }
            }
            if self.committing {
                self.committing = false;
                self.known.values.extend(update.values);
                if update.state.is_some() {
                    self.known.state = update.state;
                }
                settings = Some(self.known.clone());
            }
        }
        if !std::mem::take(&mut self.visible) {
            self.input.release();
        }
        if self.pending() || self.busy || !self.input.events.is_empty() {
            self.submit(false);
            ctx.request_repaint_after(Duration::from_millis(24));
        }
        Ok(settings)
    }
    fn submit(&mut self, capture: bool) {
        let snapshot = self.input.edited && !self.input.held();
        if self.busy || (!capture && !snapshot && self.input.events.is_empty()) {
            return;
        }
        let req = Request {
            width: self.width,
            events: std::mem::take(&mut self.input.events),
            snapshot,
        };
        if self.send.try_send(req).is_ok() {
            self.last = Instant::now();
            self.busy = true;
            self.committing = snapshot;
            self.touching = !snapshot && self.input.edited;
            if snapshot {
                self.input.edited = false;
            }
        }
    }
    pub fn draw(&mut self, ui: &mut Ui, floating: bool) {
        let width = ui.available_width().max(1.);
        let px = (width * ui.ctx().pixels_per_point())
            .round()
            .clamp(64., 3072.) as u32;
        let size = self
            .image
            .as_ref()
            .map_or([2, 1], TextureHandle::resolution);
        let height = width * size[1] as f32 / size[0] as f32;
        let (rect, r) = ui.allocate_exact_size(vec2(width, height), egui::Sense::click_and_drag());
        if !ui.is_rect_visible(rect) && !self.input.held() {
            return;
        }
        self.visible = true;
        if let Some(image) = &self.image {
            ui.painter().image(
                image.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
            self.input.read(&r, size, floating);
        } else {
            egui::Spinner::new().paint_at(
                ui,
                egui::Rect::from_center_size(rect.center(), vec2(24., 24.)),
            );
        }
        let delay = Duration::from_millis(if r.hovered() || self.input.held() {
            24
        } else {
            125
        });
        let refresh = self.last.elapsed() >= delay || self.width != px;
        self.width = px;
        self.submit(refresh);
        ui.ctx().request_repaint_after(delay);
    }
}
