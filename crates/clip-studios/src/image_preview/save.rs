//! Save As snapshots pixels on the bounded executor before allowing further edits.
use super::*;
use little_clip_core::{
    jobs::{BackgroundJobs, JobError, JobTicket, task::Task},
    kernel_interface,
};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use std::{
    fs::{File, OpenOptions},
    io::{ErrorKind, Write},
    os::fd::AsRawFd,
};

const SAVE_TIMEOUT: Duration = Duration::from_secs(300);
const CANCELLABLE: u8 = 0;
const CANCELLED: u8 = 1;
const WRITING: u8 = 2;

type SaveCanvas = (Arc<RgbaImage>, Vec<u8>);

enum SaveSnapshot {
    Pixels(RgbaImage),
    Converted(Vec<u8>),
}

pub(super) struct ImageSaveJob {
    ticket: JobTicket,
    phase: Arc<AtomicU8>,
    snapshot_ready: Arc<AtomicBool>,
    canvas: Arc<Mutex<Option<SaveCanvas>>>,
    receiver: mpsc::Receiver<Result<Result<SaveResult, String>, JobError>>,
    stamp: ImageInputStamp,
    restored: bool,
}

pub(super) struct ImageCopyJob {
    ticket: JobTicket,
    phase: Arc<AtomicU8>,
    snapshot_ready: Arc<AtomicBool>,
    canvas: Option<Arc<Mutex<Option<Arc<RgbaImage>>>>>,
    receiver: mpsc::Receiver<Result<Result<String, String>, JobError>>,
    stamp: Option<ImageInputStamp>,
    restored: bool,
}

impl Drop for ImageCopyJob {
    fn drop(&mut self) {
        if self
            .phase
            .compare_exchange(CANCELLABLE, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.ticket.cancel();
        }
    }
}

impl Drop for ImageSaveJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct SaveResult {
    source: Option<crate::file_source::FileSource>,
    path: PathBuf,
    file_size: usize,
}

struct SaveOptions {
    source: Option<crate::file_source::FileSource>,
    path: PathBuf,
    new_destination_only: bool,
    clipboard_destination: Option<ClipboardDestination>,
    stamp: ImageInputStamp,
    converted: bool,
    quality: u8,
    lossless: bool,
    conversion_format: Option<ConvertTargetFormat>,
}

pub(super) type DestinationProbe = Task<Result<ClipboardDestination, String>>;

pub(super) struct ClipboardDestination {
    path: PathBuf,
    directory: File,
    existing: Option<crate::file_source::FileSource>,
}

impl ClipboardDestination {
    fn prepare(path: PathBuf) -> Result<Self, String> {
        let directory = destination_directory(&path)?;
        let target = descriptor_path(&directory).join(path.file_name().ok_or("Missing filename")?);
        let existing = match kernel_interface::pin(&target, true) {
            Ok(file) => Some(crate::file_source::FileSource::capture_file(&file)?),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(error.to_string()),
        };
        Ok(Self {
            path,
            directory,
            existing,
        })
    }

    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        let Some(source) = &self.existing else {
            return crate::file_source::create_ordinary_file_in(&self.path, bytes, &self.directory)
                .map(|_| ());
        };
        let target =
            descriptor_path(&self.directory).join(self.path.file_name().ok_or("Missing filename")?);
        let held = kernel_interface::pin(&target, true).map_err(|error| error.to_string())?;
        source.check_file(&held)?;
        let mut writer = OpenOptions::new()
            .write(true)
            .open(descriptor_path(&held))
            .map_err(|error| error.to_string())?;
        writer.set_len(0).map_err(|error| error.to_string())?;
        writer.write_all(bytes).map_err(|error| error.to_string())
    }
}

fn descriptor_path(handle: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", handle.as_raw_fd()))
}

fn destination_directory(path: &Path) -> Result<File, String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    kernel_interface::create_content_directory(parent)
        .map_err(|error| format!("Failed to create destination directory: {error}"))
}

fn save_path(path: &Path) -> PathBuf {
    let mut path = path.to_path_buf();
    if path.extension().is_none() {
        path.set_extension("png");
    }
    path
}

impl ImageSaveJob {
    fn cancel(&self) -> bool {
        if self
            .phase
            .compare_exchange(CANCELLABLE, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.ticket.cancel();
            true
        } else {
            false
        }
    }

    fn start(canvas: SaveCanvas, options: SaveOptions, jobs: &BackgroundJobs) -> Self {
        let stamp = options.stamp.clone();
        let canvas = Arc::new(Mutex::new(Some(canvas)));
        let worker_canvas = Arc::clone(&canvas);
        let snapshot_ready = Arc::new(AtomicBool::new(false));
        let worker_ready = Arc::clone(&snapshot_ready);
        let phase = Arc::new(AtomicU8::new(CANCELLABLE));
        let worker_phase = Arc::clone(&phase);
        // Once the write boundary is crossed, report its actual result regardless of
        // duration. The worker enforces the preparation timeout before that boundary.
        let (ticket, receiver) = jobs.submit(Duration::MAX, move || {
            // Retain the original buffers in the slot even on panic or queue rejection.
            // Only this initial copy requires exclusive ownership of the live canvas.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let started = Instant::now();
                check_cancelled(&worker_phase, started)?;
                let snapshot = {
                    let slot = worker_canvas.lock().unwrap_or_else(|e| e.into_inner());
                    let original = slot.as_ref().ok_or("Save canvas unavailable")?;
                    if options.converted {
                        SaveSnapshot::Converted(original.1.clone())
                    } else {
                        SaveSnapshot::Pixels(original.0.as_ref().clone())
                    }
                };
                worker_ready.store(true, Ordering::Release);
                write_save(snapshot, options, &worker_phase, started)
            }))
            .unwrap_or_else(|_| Err("Image save worker panicked".into()))
        });
        Self {
            ticket,
            phase,
            snapshot_ready,
            canvas,
            receiver,
            stamp,
            restored: false,
        }
    }
}

impl ImageCopyJob {
    fn start_encoded(
        bytes: Arc<Vec<u8>>,
        mime: String,
        success_message: String,
        fallback_message: String,
        jobs: &BackgroundJobs,
    ) -> Self {
        Self::start_encoded_with(
            bytes,
            mime,
            success_message,
            fallback_message,
            jobs,
            |bytes, mime, success_message, fallback_message, phase| {
                let started = Instant::now();
                phase_for_delivery(phase, started)?;
                deliver_optimized_image_copy(
                    bytes,
                    mime,
                    success_message,
                    fallback_message,
                    || phase.load(Ordering::Acquire) == CANCELLED,
                    |request| {
                        crate::send_ipc_request(request)
                            .map_err(|error| error.to_string())
                            .and_then(|response| match response {
                                little_clip_core::ipc::IpcResponse::Success { .. } => Ok(()),
                                little_clip_core::ipc::IpcResponse::Error { error } => Err(error),
                                other => Err(format!("Unexpected clipboard response: {other:?}")),
                            })
                    },
                    |bytes, mime| {
                        little_clip_core::copy_bytes_to_system_clipboard(bytes, mime)
                            .map_err(|error| error.to_string())
                    },
                )
            },
        )
    }

    fn start_encoded_with<F>(
        bytes: Arc<Vec<u8>>,
        mime: String,
        success_message: String,
        fallback_message: String,
        jobs: &BackgroundJobs,
        deliver: F,
    ) -> Self
    where
        F: FnOnce(&[u8], &str, &str, &str, &AtomicU8) -> Result<String, String> + Send + 'static,
    {
        let phase = Arc::new(AtomicU8::new(CANCELLABLE));
        let worker_phase = Arc::clone(&phase);
        let (ticket, receiver) = jobs.submit(Duration::MAX, move || {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                deliver(
                    &bytes,
                    &mime,
                    &success_message,
                    &fallback_message,
                    &worker_phase,
                )
            }))
            .unwrap_or_else(|_| Err("Image clipboard worker panicked".into()))
        });
        Self {
            ticket,
            phase,
            snapshot_ready: Arc::new(AtomicBool::new(true)),
            canvas: None,
            receiver,
            stamp: None,
            restored: true,
        }
    }
}

impl ImageCopyJob {
    fn start(
        canvas: Arc<RgbaImage>,
        stamp: ImageInputStamp,
        hand: HandSide,
        jobs: &BackgroundJobs,
    ) -> Self {
        let canvas = Arc::new(Mutex::new(Some(canvas)));
        let worker_canvas = Arc::clone(&canvas);
        let snapshot_ready = Arc::new(AtomicBool::new(false));
        let worker_ready = Arc::clone(&snapshot_ready);
        let phase = Arc::new(AtomicU8::new(CANCELLABLE));
        let worker_phase = Arc::clone(&phase);
        let worker_stamp = stamp.clone();
        let (ticket, receiver) = jobs.submit(Duration::MAX, move || {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let started = Instant::now();
                check_copy_cancelled(&worker_phase, started)?;
                let snapshot = {
                    let slot = worker_canvas.lock().unwrap_or_else(|e| e.into_inner());
                    slot.as_ref()
                        .ok_or("Copy image unavailable")?
                        .as_ref()
                        .clone()
                };
                worker_ready.store(true, Ordering::Release);
                check_copy_cancelled(&worker_phase, started)?;
                let composed = compose_display_image(snapshot, &worker_stamp);
                check_copy_cancelled(&worker_phase, started)?;
                let bytes = encode_png(&composed).map_err(|error| error.to_string())?;
                check_copy_cancelled(&worker_phase, started)?;
                phase_for_delivery(&worker_phase, started)?;
                deliver_image_copy(
                    &bytes,
                    hand,
                    || worker_phase.load(Ordering::Acquire) == CANCELLED,
                    |request| {
                        crate::send_ipc_request(request)
                            .map_err(|error| error.to_string())
                            .and_then(|response| match response {
                                little_clip_core::ipc::IpcResponse::Success { .. } => Ok(()),
                                little_clip_core::ipc::IpcResponse::Error { error } => Err(error),
                                other => Err(format!("Unexpected clipboard response: {other:?}")),
                            })
                    },
                    |bytes, mime| {
                        little_clip_core::copy_bytes_to_system_clipboard(bytes, mime)
                            .map_err(|error| error.to_string())
                    },
                )
            }))
            .unwrap_or_else(|_| Err("Image clipboard worker panicked".into()))
        });
        Self {
            ticket,
            phase,
            snapshot_ready,
            canvas: Some(canvas),
            receiver,
            stamp: Some(stamp),
            restored: false,
        }
    }

    fn cancel(&self) -> bool {
        if self
            .phase
            .compare_exchange(CANCELLABLE, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.ticket.cancel();
            true
        } else {
            false
        }
    }
}

fn phase_for_delivery(phase: &AtomicU8, started: Instant) -> Result<(), String> {
    check_copy_cancelled(phase, started)?;
    phase
        .compare_exchange(CANCELLABLE, WRITING, Ordering::AcqRel, Ordering::Acquire)
        .map(|_| ())
        .map_err(|_| "Image clipboard copy cancelled".into())
}

fn check_copy_cancelled(phase: &AtomicU8, started: Instant) -> Result<(), String> {
    if phase.load(Ordering::Acquire) == CANCELLED {
        Err("Image clipboard copy cancelled".into())
    } else if started.elapsed() > SAVE_TIMEOUT {
        Err("Image clipboard copy timed out".into())
    } else {
        Ok(())
    }
}

fn deliver_image_copy<I, C>(
    bytes: &[u8],
    hand: HandSide,
    cancelled: impl Fn() -> bool,
    mut push_to_daemon: I,
    mut copy_to_system_clipboard: C,
) -> Result<String, String>
where
    I: FnMut(&IpcRequest) -> Result<(), String>,
    C: FnMut(&[u8], &str) -> Result<(), String>,
{
    let hand_updated = crate::desktop_ipc::copy_image_to_targets(
        bytes,
        "image/png",
        hand,
        cancelled,
        &mut push_to_daemon,
        &mut copy_to_system_clipboard,
    )?;
    Ok(if hand_updated {
        format!(
            "Copied image to {} Hand slot & OS Clipboard",
            hand_slot_label(hand)
        )
    } else {
        "Copied image to OS Clipboard (daemon unavailable)".into()
    })
}

fn deliver_optimized_image_copy<I, C>(
    bytes: &[u8],
    mime: &str,
    success_message: &str,
    fallback_message: &str,
    cancelled: impl Fn() -> bool,
    mut push_to_daemon: I,
    mut copy_to_system_clipboard: C,
) -> Result<String, String>
where
    I: FnMut(&IpcRequest) -> Result<(), String>,
    C: FnMut(&[u8], &str) -> Result<(), String>,
{
    let hand_updated = crate::desktop_ipc::copy_image_to_targets(
        bytes,
        mime,
        HandSide::Left,
        cancelled,
        &mut push_to_daemon,
        &mut copy_to_system_clipboard,
    )?;
    Ok(if hand_updated {
        success_message.to_owned()
    } else {
        fallback_message.to_owned()
    })
}

fn hand_slot_label(hand: HandSide) -> &'static str {
    match hand {
        HandSide::Left => "Left Hand (LH)",
        HandSide::Right => "Right Hand (RH)",
    }
}

fn check_cancelled(phase: &AtomicU8, started: Instant) -> Result<(), String> {
    if phase.load(Ordering::Acquire) == CANCELLED {
        Err("Image save cancelled".into())
    } else if started.elapsed() > SAVE_TIMEOUT {
        Err("Image save timed out".into())
    } else {
        Ok(())
    }
}

fn begin_write(phase: &AtomicU8, started: Instant) -> Result<(), String> {
    check_cancelled(phase, started)?;
    phase
        .compare_exchange(CANCELLABLE, WRITING, Ordering::AcqRel, Ordering::Acquire)
        .map(|_| ())
        .map_err(|_| "Image save cancelled".into())
}

fn encode_pixels(img: &RgbaImage, ext: &str, options: &SaveOptions) -> Result<Vec<u8>, String> {
    if ext == "pcx" {
        return encode_pcx(img);
    }
    let format = image::ImageFormat::from_extension(ext)
        .ok_or_else(|| format!("Unsupported image extension: {ext}"))?;
    Ok(match format {
        image::ImageFormat::Jpeg => encode_jpeg_with_quality(
            img,
            if options.conversion_format.is_some() {
                options.quality
            } else {
                75
            },
        )
        .map_err(|e| e.to_string())?,
        image::ImageFormat::WebP => encode_webp(img, options.lossless, options.quality)?,
        _ => {
            let mut bytes = std::io::Cursor::new(Vec::new());
            img.write_to(&mut bytes, format)
                .map_err(|e| e.to_string())?;
            bytes.into_inner()
        }
    })
}

fn write_save(
    snapshot: SaveSnapshot,
    options: SaveOptions,
    phase: &AtomicU8,
    started: Instant,
) -> Result<SaveResult, String> {
    check_cancelled(phase, started)?;
    let ext = options
        .path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_lowercase();
    let bytes = match snapshot {
        SaveSnapshot::Converted(bytes) => bytes,
        SaveSnapshot::Pixels(canvas) => {
            let img = compose_display_image(canvas, &options.stamp);
            check_cancelled(phase, started)?;
            encode_pixels(&img, &ext, &options)?
        }
    };
    check_cancelled(phase, started)?;
    let source = if options.new_destination_only || options.source.is_some() {
        let directory = destination_directory(&options.path)?;
        begin_write(phase, started)?;
        write_guarded_bytes(&options, &bytes, &directory)?
    } else {
        let destination = match options.clipboard_destination {
            Some(destination) => destination,
            None => ClipboardDestination::prepare(options.path.clone())?,
        };
        begin_write(phase, started)?;
        destination.write(&bytes)?;
        None
    };

    Ok(SaveResult {
        source,
        path: options.path,
        file_size: bytes.len(),
    })
}

fn write_guarded_bytes(
    options: &SaveOptions,
    bytes: &[u8],
    directory: &File,
) -> Result<Option<crate::file_source::FileSource>, String> {
    if !options.new_destination_only
        && let Some(source) = &options.source
    {
        let parent =
            std::fs::read_link(descriptor_path(directory)).map_err(|error| error.to_string())?;
        let path = parent.join(options.path.file_name().ok_or("Missing filename")?);
        return source.write_in(&path, bytes, directory).map(Some);
    }
    let installed = crate::file_source::create_file_in(&options.path, bytes, directory)?;
    options
        .source
        .as_ref()
        .map(|_| crate::file_source::FileSource::capture_file(&installed))
        .transpose()
}

impl ImagePreviewState {
    pub(super) fn start_copy_to_hand_slot(&mut self, hand: HandSide, jobs: &BackgroundJobs) {
        if self.text_copy_job.is_some() {
            return;
        }
        if let Some(job) = self.copy_job.as_ref() {
            if !job.cancel() {
                self.show_toast("Image clipboard delivery is already in progress");
            } else {
                self.show_toast("Cancelling previous image copy before starting another");
            }
            return;
        }
        if self.save_snapshot_pending() || self.current_rgba.is_empty() {
            self.show_toast("Image pixels are temporarily unavailable; try copying again shortly");
            return;
        }
        let stamp = self.input_stamp();
        let canvas = std::mem::take(&mut self.current_rgba);
        self.copy_job = Some(ImageCopyJob::start(canvas, stamp, hand, jobs));
        self.show_toast("Preparing image for clipboard…");
    }

    pub(super) fn start_optimized_copy_to_slot(
        &mut self,
        bytes: Arc<Vec<u8>>,
        mime: &str,
        achieved_bytes: usize,
        format_label: &str,
        jobs: &BackgroundJobs,
    ) {
        if self.copy_delivery_pending() {
            self.show_toast("Image clipboard delivery is already in progress");
            return;
        }
        let description = format!("{} ({})", format_bytes_size(achieved_bytes), format_label);
        self.copy_job = Some(ImageCopyJob::start_encoded(
            bytes,
            mime.to_owned(),
            format!("Copied optimized {description} to Clipboard Slot (LH)"),
            format!("Copied optimized {description} to OS Clipboard"),
            jobs,
        ));
        self.show_toast("Copying optimized image to clipboard…");
    }

    pub(super) fn copy_snapshot_pending(&self) -> bool {
        self.copy_job
            .as_ref()
            .is_some_and(|job| job.canvas.is_some() && !job.restored)
    }

    pub(super) fn copy_delivery_pending(&self) -> bool {
        self.copy_job.is_some() || self.text_copy_job.is_some()
    }

    pub(super) fn poll_copy_job(&mut self) {
        let Some(job) = self.copy_job.as_mut() else {
            return;
        };
        let mut restored_now = false;
        let completion = match job.receiver.try_recv() {
            Ok(result) => Some(
                result
                    .map_err(|error| error.to_string())
                    .and_then(|result| result),
            ),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("Image clipboard worker disconnected".into()))
            }
        };
        if let Some(canvas) = job.canvas.as_ref()
            && !job.restored
            && (job.snapshot_ready.load(Ordering::Acquire) || completion.is_some())
        {
            let mut slot = match canvas.try_lock() {
                Ok(slot) => slot,
                Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => return,
            };
            if let Some(canvas) = slot.take() {
                self.current_rgba = canvas;
                job.restored = true;
                restored_now = true;
            }
        }
        if let Some(completion) = completion {
            self.copy_job = None;
            match completion {
                Ok(message) => self.show_toast(crate::ui_ext::StatusMessage::new(
                    crate::icons::Icon::Copy,
                    message,
                )),
                Err(error)
                    if error == "job was cancelled"
                        || error == "Image clipboard copy cancelled" =>
                {
                    self.show_toast("Image clipboard copy cancelled")
                }
                Err(error) => self.show_toast(crate::ui_ext::StatusMessage::error(format!(
                    "Failed to copy image: {error}"
                ))),
            }
        }
        if restored_now && self.copy_job.is_some() {
            self.show_toast("Copying image to clipboard…");
        }
    }

    pub(super) fn render_copy_progress(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        let Some(job) = self.copy_job.as_ref() else {
            return;
        };
        let blocked = !job.restored;
        let restored = job.restored;
        let show_overlay = !blocked
            || crate::ui_ext::debounced_busy(
                ctx,
                ui.scope_id().with("image_copy_snapshot_busy"),
                true,
                crate::ui_ext::LOADING_SHOW_DELAY_SECS,
            );
        let mut cancel_clicked = false;
        if show_overlay {
            let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
            let offset_y = if blocked {
                crate::ui_ext::SPACE_MD
            } else {
                56.0
            };
            egui::Area::new(ui.scope_id().with("image_copy_progress_overlay"))
                .order(egui::Order::Foreground)
                .fade_in(false)
                .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, offset_y))
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(colors.panel)
                        .stroke(Stroke::new(1.0_f32, colors.border_subtle))
                        .corner_radius(CornerRadius::from(crate::ui_ext::CONTROL_CORNER_RADIUS))
                        .inner_margin(egui::Margin::from(egui::vec2(
                            crate::ui_ext::BUTTON_PADDING_X,
                            crate::ui_ext::SPACE_XS,
                        )))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Spinner::new()
                                        .size(crate::ui_ext::CONTROL_ICON_SIZE)
                                        .color(colors.accent),
                                );
                                ui.label(if blocked {
                                    "Preparing clipboard image snapshot…"
                                } else {
                                    "Copying image to clipboard…"
                                });
                                if ui
                                    .add_enabled(
                                        !restored,
                                        clip_ui::buttons::ButtonRole::Secondary
                                            .button("Cancel copy", palette),
                                    )
                                    .clicked()
                                {
                                    cancel_clicked = true;
                                }
                            });
                        });
                });
        }
        if cancel_clicked {
            job.cancel();
        }
        if blocked && let Some(texture) = &self.texture {
            let size = texture.size_vec2();
            let available = ui.available_size();
            let scale = (available.x / size.x).min(available.y / size.y).min(1.0);
            ui.centered_and_justified(|ui| {
                let response = ui.image((texture.id(), size * scale));
                let image_rect = Rect::from_center_size(response.rect.center(), size * scale);
                for redaction in &job.stamp.as_ref().unwrap().redactions {
                    let norm = redaction.normalized_rect;
                    let to_screen = |point: Pos2| {
                        image_rect.min
                            + Vec2::new(point.x * image_rect.width(), point.y * image_rect.height())
                    };
                    let fill = match redaction.style {
                        RedactionStyle::Black => Color32::BLACK,
                        RedactionStyle::AverageColor => {
                            compute_box_average_color(&self.current_rgba, norm)
                        }
                    };
                    ui.painter().rect_filled(
                        Rect::from_min_max(to_screen(norm.min), to_screen(norm.max)),
                        0.0,
                        fill,
                    );
                }
            });
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    pub(super) fn save_snapshot_pending(&self) -> bool {
        self.save_job.as_ref().is_some_and(|job| !job.restored)
    }

    pub fn save_image_to_path(&mut self, path: &Path) {
        self.start_save_to(path, None, BackgroundJobs::global());
    }

    #[cfg(test)]
    fn start_save(&mut self, path: &Path, jobs: &BackgroundJobs) {
        self.start_save_to(path, None, jobs);
    }

    pub(super) fn request_save_as(&mut self) {
        self.fallback_save_error = None;
        let path = save_path(Path::new(&self.fallback_save_path));
        if self.file_source.is_some() || self.save_requires_unused_destination() {
            self.save_image_to_path(&path);
            self.dismiss_save_as();
        } else if let Some(destination) = self.fallback_save_destination.take()
            && destination.path == path
        {
            self.start_save_to(&path, Some(destination), BackgroundJobs::global());
            self.dismiss_save_as();
        } else {
            self.fallback_save_probe = Some(Task::start(
                BackgroundJobs::global(),
                SAVE_TIMEOUT,
                move |_| ClipboardDestination::prepare(path),
            ));
        }
    }

    pub(super) fn poll_save_destination(&mut self, ctx: &egui::Context) {
        let Some(probe) = self.fallback_save_probe.as_ref() else {
            return;
        };
        let Some(result) = probe.poll() else {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        };
        self.fallback_save_probe = None;
        match result
            .map_err(|error| error.to_string())
            .and_then(|result| result)
        {
            Ok(destination)
                if destination.path != save_path(Path::new(&self.fallback_save_path)) => {}
            Ok(destination) if destination.existing.is_some() => {
                self.fallback_save_destination = Some(destination);
            }
            Ok(destination) => {
                let path = destination.path.clone();
                self.start_save_to(&path, Some(destination), BackgroundJobs::global());
                self.dismiss_save_as();
            }
            Err(error) => self.fallback_save_error = Some(error),
        }
    }

    pub(super) fn reset_save_destination(&mut self) {
        self.fallback_save_probe = None;
        self.fallback_save_destination = None;
        self.fallback_save_error = None;
    }

    pub(super) fn dismiss_save_as(&mut self) {
        self.reset_save_destination();
        self.show_fallback_save_modal = false;
        self.fallback_save_needs_focus = false;
    }

    fn start_save_to(
        &mut self,
        path: &Path,
        clipboard_destination: Option<ClipboardDestination>,
        jobs: &BackgroundJobs,
    ) {
        if self.save_job.is_some() {
            self.show_toast("An image save is already in progress");
            return;
        }
        let path = save_path(path);
        let stamp = self.input_stamp();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("png");
        let conversion_format = (self.active_mode == ImageToolMode::Convert
            && (ext.eq_ignore_ascii_case(self.convert_state.target_format.extension())
                || (self.convert_state.target_format == ConvertTargetFormat::Jpeg
                    && image::ImageFormat::from_extension(ext) == Some(image::ImageFormat::Jpeg))))
        .then_some(self.convert_state.target_format);
        let converted = conversion_format.is_some()
            && !self.convert_state.encoded_bytes.is_empty()
            && self.convert_state.output_matches(&stamp);
        let encoded_bytes = if converted {
            std::mem::take(&mut self.convert_state.encoded_bytes)
        } else {
            Vec::new()
        };
        let canvas = std::mem::take(&mut self.current_rgba);
        self.save_job = Some(ImageSaveJob::start(
            (canvas, encoded_bytes),
            SaveOptions {
                path,
                source: self.file_source.clone(),
                new_destination_only: self.save_requires_unused_destination(),
                clipboard_destination,
                stamp,
                converted,
                quality: self.convert_state.quality,
                lossless: self.convert_state.lossless,
                conversion_format,
            },
            jobs,
        ));
    }

    pub(super) fn poll_save_job(&mut self) {
        let Some(job) = self.save_job.as_mut() else {
            return;
        };
        let completion = match job.receiver.try_recv() {
            Ok(result) => Some(result.map_err(|e| e.to_string()).and_then(|result| result)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("Image save worker disconnected".into()))
            }
        };
        if !job.restored && (job.snapshot_ready.load(Ordering::Acquire) || completion.is_some()) {
            // Never wait on the UI thread; a poisoned slot still contains the original.
            let mut slot = match job.canvas.try_lock() {
                Ok(slot) => slot,
                Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => return,
            };
            if let Some((canvas, encoded_bytes)) = slot.take() {
                self.current_rgba = canvas;
                if !encoded_bytes.is_empty() {
                    self.convert_state.encoded_bytes = encoded_bytes;
                }
                job.restored = true;
            }
        }
        if let Some(completion) = completion {
            let stamp = job.stamp.clone();
            self.save_job = None;
            match completion {
                Ok(result) => self.apply_saved_snapshot(result, stamp),
                Err(error) if error == "job was cancelled" || error == "Image save cancelled" => {
                    self.show_toast("Image save cancelled");
                }
                Err(error) => self.show_toast(crate::ui_ext::StatusMessage::error(format!(
                    "Failed to save: {error}"
                ))),
            }
        }
    }

    fn apply_saved_snapshot(&mut self, result: SaveResult, stamp: ImageInputStamp) {
        if self.keep_source_on_save_as
            && self
                .file_source
                .as_ref()
                .zip(result.source.as_ref())
                .is_none_or(|(current, saved)| current.path() != saved.path())
        {
            // The new file is a copy. The collection source and its
            // saved revision still refer to the original photo.
            self.status_toast = None;
            return;
        }
        let current = self.input_stamp() == stamp;
        let file_backed = result.source.is_some();
        if let Some(source) = result.source {
            self.file_source = Some(source);
            self.saved_stamp = Some(stamp);
        }
        let name = result
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if file_backed || current {
            if !self.keep_source_on_save_as {
                self.path = Some(result.path.clone());
                self.title = name.clone();
            }
            self.file_size_bytes = result.file_size;
            self.mime = little_clip_core::item::guess_image_mime(&result.path);
        }
        if current {
            self.status_toast = None;
        } else {
            self.show_toast(crate::ui_ext::StatusMessage::new(
                crate::icons::Icon::Save,
                format!("Saved earlier image snapshot to {name}; current edits are unsaved"),
            ));
        }
    }

    /// Returns true while live pixels are owned exclusively by the snapshot worker.
    pub(super) fn render_save_progress(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &little_clip_core::palette::AppPalette,
    ) -> bool {
        let Some(job) = self.save_job.as_ref() else {
            return false;
        };
        let blocked = !job.restored;
        let phase = job.phase.load(Ordering::Acquire);
        let cancelled = phase == CANCELLED;
        let writing = phase == WRITING;
        let show_overlay = !blocked
            || crate::ui_ext::debounced_busy(
                ctx,
                ui.scope_id().with("image_save_snapshot_busy"),
                true,
                crate::ui_ext::LOADING_SHOW_DELAY_SECS,
            );
        let mut cancel_clicked = false;
        if show_overlay {
            let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
            let offset_y = if blocked {
                crate::ui_ext::SPACE_MD
            } else {
                56.0
            };
            egui::Area::new(ui.scope_id().with("image_save_progress_overlay"))
                .order(egui::Order::Foreground)
                .fade_in(false)
                .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, offset_y))
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(colors.panel)
                        .stroke(Stroke::new(1.0_f32, colors.border_subtle))
                        .corner_radius(CornerRadius::from(crate::ui_ext::CONTROL_CORNER_RADIUS))
                        .inner_margin(egui::Margin::from(egui::vec2(
                            crate::ui_ext::BUTTON_PADDING_X,
                            crate::ui_ext::SPACE_XS,
                        )))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Spinner::new()
                                        .size(crate::ui_ext::CONTROL_ICON_SIZE)
                                        .color(colors.accent),
                                );
                                ui.label(if writing {
                                    "Finishing save…"
                                } else if cancelled {
                                    "Cancelling image save…"
                                } else if blocked {
                                    "Preparing image snapshot…"
                                } else {
                                    "Saving image…"
                                });
                                if ui
                                    .add_enabled(
                                        !cancelled && !writing,
                                        clip_ui::buttons::ButtonRole::Secondary
                                            .button("Cancel save", palette),
                                    )
                                    .clicked()
                                {
                                    cancel_clicked = true;
                                }
                            });
                        });
                });
        }
        if cancel_clicked {
            job.cancel();
        }
        if blocked && let Some(texture) = &self.texture {
            let size = texture.size_vec2();
            let available = ui.available_size();
            let scale = (available.x / size.x).min(available.y / size.y).min(1.0);
            ui.centered_and_justified(|ui| {
                let response = ui.image((texture.id(), size * scale));
                // Justified layout expands Response::rect to the container; the
                // image itself remains centered at its requested texture size.
                let image_rect = Rect::from_center_size(response.rect.center(), size * scale);
                // The retained texture contains raw pixels; keep pending redactions
                // visible while the normal interactive overlay is suspended.
                for redaction in &job.stamp.redactions {
                    let norm = redaction.normalized_rect;
                    let to_screen = |p: Pos2| {
                        image_rect.min
                            + Vec2::new(p.x * image_rect.width(), p.y * image_rect.height())
                    };
                    let fill = match redaction.style {
                        RedactionStyle::Black => Color32::BLACK,
                        RedactionStyle::AverageColor => {
                            compute_box_average_color(&self.current_rgba, norm)
                        }
                    };
                    ui.painter().rect_filled(
                        Rect::from_min_max(to_screen(norm.min), to_screen(norm.max)),
                        0.0,
                        fill,
                    );
                }
            });
        }
        ctx.request_repaint_after(Duration::from_millis(16));
        blocked
    }
}

#[cfg(test)]
pub(super) fn wait_for_save(state: &mut ImagePreviewState) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while state.save_job.is_some() {
        state.poll_save_job();
        assert!(Instant::now() < deadline, "image save did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(test)]
fn wait_for_copy(state: &mut ImagePreviewState) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while state.copy_job.is_some() {
        state.poll_copy_job();
        assert!(
            Instant::now() < deadline,
            "image clipboard copy did not finish"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;

    fn edited_file_state(path: &Path, bytes: &[u8]) -> ImagePreviewState {
        std::fs::write(path, bytes).unwrap();
        let mut state = ImagePreviewState::from_path(path.to_path_buf(), &AppConfig::default())
            .unwrap()
            .with_file_source(crate::file_source::FileSource::capture(path).unwrap());
        Arc::make_mut(&mut state.current_rgba).put_pixel(0, 0, image::Rgba([255, 0, 0, 128]));
        state.mark_pixels_changed();
        state
    }

    #[test]
    fn native_pcx_save_flattens_alpha_and_retains_file_identity_guards() {
        let jobs = BackgroundJobs::new(1, 4);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.PCX");
        let original = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../little-clip-core/tests/fixtures/panels.pcx"
        ));
        let mut state = edited_file_state(&path, original);
        state.open_save_dialog();
        assert!(state.fallback_save_path.ends_with("source.PCX"));
        state.start_save(&path, &jobs);
        wait_for_save(&mut state);
        assert!(!state.has_unsaved_changes());
        assert!(state.status_toast.is_none());
        let saved = std::fs::read(&path).unwrap();
        assert_ne!(saved.as_slice(), original);
        let rgb = little_clip_core::item::image_reader(&saved, None)
            .unwrap()
            .decode()
            .unwrap()
            .to_rgb8();
        assert_eq!(rgb.get_pixel(0, 0).0, [255, 127, 127]);
        assert_eq!(rgb.get_pixel(63, 31).0, [180, 60, 40]);
        assert_eq!(state.current_rgba.get_pixel(0, 0).0, [255, 0, 0, 128]);
        let collision = dir.path().join("existing.pcx");
        for (destination, contents) in [
            (&collision, b"existing destination".as_slice()),
            (&path, b"changed outside editor".as_slice()),
        ] {
            std::fs::write(destination, contents).unwrap();
            state.mark_pixels_changed();
            state.start_save(destination, &jobs);
            wait_for_save(&mut state);
            assert_eq!(std::fs::read(destination).unwrap(), contents);
            assert!(state.has_unsaved_changes());
            assert!(state.status_toast.is_some());
        }
    }

    #[test]
    fn decode_only_formats_export_to_png_without_changing_original_or_existing_siblings() {
        let jobs = BackgroundJobs::new(1, 4);
        for (extension, original) in [
            (
                "jxl",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/panels-alpha16.jxl"
                ))
                .as_slice(),
            ),
            (
                "jp2",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/panels-alpha.jp2"
                ))
                .as_slice(),
            ),
            (
                "jpf",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/panels.jpf"
                ))
                .as_slice(),
            ),
            (
                "j2k",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/panels.j2k"
                ))
                .as_slice(),
            ),
            (
                "xcf",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/layered.xcf"
                ))
                .as_slice(),
            ),
            (
                "psd",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/layers.psd"
                ))
                .as_slice(),
            ),
            (
                "kra",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../little-clip-core/tests/fixtures/layered.kra"
                ))
                .as_slice(),
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(format!("source.{extension}"));
            let mut state = edited_file_state(&path, original);
            state.open_save_dialog();
            assert!(state.fallback_save_path.ends_with("source.png"));
            state.start_save(&path, &jobs);
            wait_for_save(&mut state);
            assert!(state.has_unsaved_changes());
            assert_eq!(std::fs::read(&path).unwrap(), original);
            let exported = dir.path().join("edited.png");
            state.start_save(&exported, &jobs);
            wait_for_save(&mut state);
            assert!(!state.has_unsaved_changes());
            assert_eq!(
                image::open(&exported).unwrap().to_rgba8().get_pixel(0, 0).0,
                [255, 0, 0, 128]
            );
            let bytes = std::fs::read(&exported).unwrap();
            state.mark_pixels_changed();
            // Save As must not replace an unrelated existing file.
            let collision = dir.path().join("existing.png");
            std::fs::write(&collision, &bytes).unwrap();
            state.start_save(&collision, &jobs);
            wait_for_save(&mut state);
            assert!(state.has_unsaved_changes());
            assert_eq!(std::fs::read(collision).unwrap(), bytes);
            assert_eq!(std::fs::read(path).unwrap(), original);
        }
    }

    #[test]
    fn raw_save_requires_an_unused_destination_even_with_a_writable_extension() {
        let jobs = BackgroundJobs::new(1, 4);
        let original = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../little-clip-core/tests/fixtures/raw/oriented-preview.dng"
        ));
        for file_backed in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("camera.tiff");
            let symlink = directory.path().join("symlink.tiff");
            let hardlink = directory.path().join("hardlink.tiff");
            std::fs::write(&path, original).unwrap();
            std::os::unix::fs::symlink(&path, &symlink).unwrap();
            std::fs::hard_link(&path, &hardlink).unwrap();
            let mut state =
                ImagePreviewState::from_path(path.clone(), &AppConfig::default()).unwrap();
            if file_backed {
                state =
                    state.with_file_source(crate::file_source::FileSource::capture(&path).unwrap());
            }
            state.open_save_dialog();
            assert_eq!(
                Path::new(&state.fallback_save_path),
                directory.path().join("camera_edit.png")
            );
            for destination in [&path, &symlink, &hardlink] {
                state.start_save(destination, &jobs);
                wait_for_save(&mut state);
                assert!(state.status_toast.is_some());
                assert_eq!(std::fs::read(destination).unwrap(), original);
            }

            let export = directory.path().join("output").join("copy.png");
            state.start_save(&export, &jobs);
            wait_for_save(&mut state);
            assert_eq!(image::open(&export).unwrap().dimensions(), (20, 32));
            assert_eq!(state.mime, "image/png");

            state.start_save(&path, &jobs);
            wait_for_save(&mut state);
            assert!(state.status_toast.is_some());
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }

    #[test]
    fn file_backed_save_tracks_revision_and_refuses_external_changes_and_collisions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.png");
        let mut state = state();
        state.current_rgba.save(&path).unwrap();
        state.path = Some(path.clone());
        state = state.with_file_source(crate::file_source::FileSource::capture(&path).unwrap());
        state.mark_pixels_changed();
        assert!(state.has_unsaved_changes());
        state.save_image_to_path(&path);
        wait_for_save(&mut state);
        assert!(!state.has_unsaved_changes());
        assert_eq!(state.path.as_ref(), Some(&path));
        std::fs::write(&path, b"external contents").unwrap();
        state.mark_pixels_changed();
        state.save_image_to_path(&path);
        wait_for_save(&mut state);
        assert_eq!(std::fs::read(&path).unwrap(), b"external contents");
        assert!(state.has_unsaved_changes());
        let sibling = dir.path().join("new.png");
        state.save_image_to_path(&sibling);
        wait_for_save(&mut state);
        assert!(!state.has_unsaved_changes());
        assert_eq!(state.path.as_ref(), Some(&sibling));
        let collision = dir.path().join("existing.png");
        std::fs::write(&collision, b"existing contents").unwrap();
        state.mark_pixels_changed();
        state.save_image_to_path(&collision);
        wait_for_save(&mut state);
        assert_eq!(std::fs::read(collision).unwrap(), b"existing contents");
        assert!(state.has_unsaved_changes());
    }

    #[test]
    fn clipboard_delivery_preserves_png_mime_bytes_and_right_slot() {
        let image = RgbaImage::from_pixel(7, 5, image::Rgba([12, 34, 56, 78]));
        let bytes = encode_png(&image).unwrap();
        let mut pushed = None;
        let mut clipboard = None;
        let status = deliver_image_copy(
            &bytes,
            HandSide::Right,
            || false,
            |request| {
                pushed = Some(request.clone());
                Ok(())
            },
            |payload, mime| {
                clipboard = Some((payload.to_vec(), mime.to_owned()));
                Ok(())
            },
        )
        .unwrap();
        match pushed.unwrap() {
            IpcRequest::PushImage {
                bytes: pushed,
                mime,
                hand,
            } => {
                assert_eq!(pushed, bytes);
                assert_eq!(mime, "image/png");
                assert_eq!(hand, HandSide::Right);
                assert_eq!(
                    image::load_from_memory(&pushed).unwrap().dimensions(),
                    (7, 5)
                );
            }
            other => panic!("unexpected request: {other:?}"),
        }
        assert_eq!(clipboard, Some((bytes, "image/png".into())));
        assert!(status.contains("Right Hand (RH)"));
    }

    #[test]
    fn clipboard_delivery_falls_back_to_os_when_daemon_fails() {
        let image = RgbaImage::from_pixel(2, 3, image::Rgba([1, 2, 3, 255]));
        let bytes = encode_png(&image).unwrap();
        let mut copied = false;
        let status = deliver_image_copy(
            &bytes,
            HandSide::Left,
            || false,
            |_| Err("daemon unavailable".into()),
            |payload, mime| {
                copied = payload == bytes && mime == "image/png";
                Ok(())
            },
        )
        .unwrap();
        assert!(copied);
        assert!(status.contains("OS Clipboard"));
    }

    #[test]
    fn optimized_copy_preserves_captured_bytes_mime_and_left_slot() {
        let bytes = vec![0xff, 0xd8, 0x31, 0x32, 0xff, 0xd9];
        let mut pushed = None;
        let mut clipboard = None;
        let status = deliver_optimized_image_copy(
            &bytes,
            "image/jpeg",
            "optimized success",
            "optimized fallback",
            || false,
            |request| {
                pushed = Some(request.clone());
                Ok(())
            },
            |payload, mime| {
                clipboard = Some((payload.to_vec(), mime.to_owned()));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(status, "optimized success");
        assert!(
            matches!(pushed, Some(IpcRequest::PushImage { bytes: pushed, mime, hand: HandSide::Left }) if pushed == bytes && mime == "image/jpeg")
        );
        assert_eq!(clipboard, Some((bytes, "image/jpeg".into())));
    }

    #[test]
    fn optimized_copy_falls_back_to_os_and_reports_total_failure() {
        let fallback = deliver_optimized_image_copy(
            b"optimized bytes",
            "image/png",
            "success",
            "optimized OS fallback",
            || false,
            |_| Err("daemon unavailable".into()),
            |bytes, mime| {
                assert_eq!(bytes, b"optimized bytes");
                assert_eq!(mime, "image/png");
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(fallback, "optimized OS fallback");

        let failed = deliver_optimized_image_copy(
            b"optimized bytes",
            "image/png",
            "success",
            "fallback",
            || false,
            |_| Err("daemon unavailable".into()),
            |_, _| Err("clipboard unavailable".into()),
        )
        .unwrap_err();
        assert!(failed.contains("daemon unavailable"));
        assert!(failed.contains("clipboard unavailable"));
    }

    #[test]
    fn image_copies_report_desktop_failure_despite_successful_hand_delivery() {
        let ordinary = deliver_image_copy(
            b"png",
            HandSide::Left,
            || false,
            |_| Ok(()),
            |_, _| Err("writer rejected PNG".into()),
        )
        .unwrap_err();
        assert!(ordinary.contains("writer rejected PNG"));
        let optimized = deliver_optimized_image_copy(
            b"jpeg",
            "image/jpeg",
            "success",
            "fallback",
            || false,
            |_| Ok(()),
            |_, _| Err("writer rejected JPEG".into()),
        )
        .unwrap_err();
        assert!(optimized.contains("writer rejected JPEG"));
    }

    #[test]
    fn optimized_copy_rejects_duplicates_and_queue_full_is_visible() {
        let jobs = BackgroundJobs::new(1, 1);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (_blocker_ticket, _blocker_rx) = jobs.submit(SAVE_TIMEOUT, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        started_rx.recv().unwrap();
        let (_queued_ticket, _queued_rx) = jobs.submit(SAVE_TIMEOUT, || ());
        let mut state = state();
        state.start_optimized_copy_to_slot(
            Arc::new(b"captured".to_vec()),
            "image/png",
            8,
            "PNG",
            &jobs,
        );
        let revision = state.copy_job.as_ref().unwrap().ticket.revision();
        state.start_optimized_copy_to_slot(
            Arc::new(b"replacement".to_vec()),
            "image/jpeg",
            11,
            "JPEG",
            &jobs,
        );
        assert_eq!(state.copy_job.as_ref().unwrap().ticket.revision(), revision);
        assert!(
            state
                .status_toast
                .as_ref()
                .unwrap()
                .0
                .contains("already in progress")
        );

        state.poll_copy_job();
        assert!(state.copy_job.is_none());
        assert!(
            state
                .status_toast
                .as_ref()
                .unwrap()
                .0
                .contains("queue is full")
        );
        release_tx.send(()).unwrap();
    }

    #[test]
    fn dropping_viewer_cancels_queued_optimized_delivery() {
        let jobs = BackgroundJobs::new(1, 1);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (_blocker_ticket, _blocker_rx) = jobs.submit(SAVE_TIMEOUT, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        started_rx.recv().unwrap();

        let invoked = Arc::new(AtomicBool::new(false));
        let worker_invoked = Arc::clone(&invoked);
        let mut state = state();
        state.copy_job = Some(ImageCopyJob::start_encoded_with(
            Arc::new(b"captured".to_vec()),
            "image/png".into(),
            "success".into(),
            "fallback".into(),
            &jobs,
            move |_, _, _, _, _| {
                worker_invoked.store(true, Ordering::Release);
                Ok("copied".into())
            },
        ));
        drop(state);
        release_tx.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !invoked.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!invoked.load(Ordering::Acquire));
    }

    #[test]
    fn pending_save_defers_session_cache_until_canvas_is_restored() {
        let jobs = BackgroundJobs::new(1, 2);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (_blocker_ticket, _blocker_rx) = jobs.submit(SAVE_TIMEOUT, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        started_rx.recv().unwrap();

        let invoked = Arc::new(AtomicBool::new(false));
        let worker_invoked = Arc::clone(&invoked);
        let mut state = state();
        Arc::make_mut(&mut state.current_rgba).put_pixel(0, 0, image::Rgba([1, 2, 3, 255]));
        state.undo_stack.push(Arc::clone(&state.original_rgba));
        let pixels = Arc::clone(&state.current_rgba);
        let temp_dir = tempfile::tempdir().unwrap();
        let save_path = temp_dir.path().join("retained.png");

        state.start_save(&save_path, &jobs);
        state.copy_job = Some(ImageCopyJob::start_encoded_with(
            Arc::new(b"captured".to_vec()),
            "image/png".into(),
            "success".into(),
            "fallback".into(),
            &jobs,
            move |_, _, _, _, _| {
                worker_invoked.store(true, Ordering::Release);
                Ok("copied".into())
            },
        ));

        assert!(!state.session_snapshots_ready());
        assert!(state.current_rgba.is_empty());
        assert!(state.save_job.is_some());
        assert!(state.copy_job.is_some());

        release_tx.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !state.session_snapshots_ready() && Instant::now() < deadline {
            state.poll_cached_jobs();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(state.session_snapshots_ready());
        assert!(Arc::ptr_eq(&state.current_rgba, &pixels));
        assert_eq!(
            state.current_rgba.get_pixel(0, 0),
            &image::Rgba([1, 2, 3, 255])
        );

        let deadline = Instant::now() + Duration::from_secs(2);
        while (state.save_job.is_some() || state.copy_job.is_some()) && Instant::now() < deadline {
            state.poll_cached_jobs();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(state.save_job.is_none());
        assert!(state.copy_job.is_none());
        assert!(save_path.exists());
        assert!(invoked.load(Ordering::Acquire));
    }

    #[test]
    fn stale_clipboard_delivery_does_not_publish() {
        let mut pushed = false;
        let mut copied = false;
        let result = deliver_image_copy(
            b"png",
            HandSide::Left,
            || true,
            |_| {
                pushed = true;
                Ok(())
            },
            |_, _| {
                copied = true;
                Ok(())
            },
        );
        assert!(result.unwrap_err().contains("cancelled"));
        assert!(!pushed && !copied);
    }

    #[test]
    fn cancelled_queued_copy_restores_canvas_and_reports_cancellation() {
        let jobs = BackgroundJobs::new(1, 1);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (_ticket, _rx) = jobs.submit(SAVE_TIMEOUT, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        started_rx.recv().unwrap();

        let mut state = state();
        let original = state.current_rgba.clone();
        state.start_copy_to_hand_slot(HandSide::Right, &jobs);
        assert!(state.copy_job.as_ref().unwrap().cancel());
        release_tx.send(()).unwrap();
        wait_for_copy(&mut state);
        assert_eq!(state.current_rgba, original);
        assert!(state.status_toast.as_ref().unwrap().0.contains("cancelled"));
    }

    #[test]
    fn restored_copy_snapshot_reports_clipboard_delivery_phase() {
        let jobs = BackgroundJobs::new(1, 1);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (_ticket, _rx) = jobs.submit(SAVE_TIMEOUT, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        started_rx.recv().unwrap();

        let mut state = state();
        let original = state.current_rgba.clone();
        state.start_copy_to_hand_slot(HandSide::Right, &jobs);
        state
            .copy_job
            .as_ref()
            .unwrap()
            .snapshot_ready
            .store(true, Ordering::Release);

        state.poll_copy_job();
        assert_eq!(state.current_rgba, original);
        assert_eq!(
            state.status_toast.as_ref().unwrap().0,
            "Copying image to clipboard…"
        );

        state.copy_job.as_ref().unwrap().cancel();
        release_tx.send(()).unwrap();
        wait_for_copy(&mut state);
    }

    fn state() -> ImagePreviewState {
        let image = RgbaImage::from_pixel(24, 16, image::Rgba([120, 180, 240, 200]));
        ImagePreviewState::from_bytes_with_meta(
            encode_png(&image).unwrap(),
            "image/png".into(),
            None,
            "original".into(),
            &AppConfig::default(),
        )
        .unwrap()
    }

    #[test]
    fn clipboard_save_as_checks_the_destination_again_after_confirmation() {
        let mut state = state();
        let ctx = egui::Context::default();
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("destination.png");
        std::fs::write(&target, b"original").unwrap();
        state.show_fallback_save_modal = true;
        state.fallback_save_path = target.to_string_lossy().into_owned();
        state.request_save_as();
        let deadline = Instant::now() + Duration::from_secs(5);
        while state.fallback_save_probe.is_some() {
            state.poll_save_destination(&ctx);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(state.fallback_save_destination.is_some());
        assert!(state.show_fallback_save_modal);
        assert!(!state.file_write_pending());
        assert_eq!(std::fs::read(&target).unwrap(), b"original");

        std::fs::rename(&target, folder.path().join("retired.png")).unwrap();
        std::fs::write(&target, b"replacement").unwrap();
        state.request_save_as();
        wait_for_save(&mut state);
        assert_eq!(std::fs::read(&target).unwrap(), b"replacement");
        assert!(
            state
                .status_toast
                .as_ref()
                .unwrap()
                .0
                .contains("Failed to save")
        );
    }

    #[test]
    fn file_backed_save_as_rejects_an_occupied_sibling_without_overwrite_confirmation() {
        let folder = tempfile::tempdir().unwrap();
        let original = folder.path().join("original.png");
        let target = folder.path().join("destination.png");
        std::fs::write(&original, b"source").unwrap();
        std::fs::write(&target, b"existing file").unwrap();
        let source = crate::file_source::FileSource::capture(&original).unwrap();
        let mut state = state().with_file_source(source);
        state.show_fallback_save_modal = true;
        state.fallback_save_path = target.to_string_lossy().into_owned();
        state.request_save_as();
        assert!(state.fallback_save_probe.is_none());
        assert!(state.fallback_save_destination.is_none());
        wait_for_save(&mut state);
        assert_eq!(std::fs::read(&target).unwrap(), b"existing file");
        assert!(
            state
                .status_toast
                .as_ref()
                .unwrap()
                .0
                .contains("Choose an unused filename")
        );
    }

    #[test]
    fn pending_image_writes_cancel_window_close_and_discard_the_escape_request() {
        let jobs = BackgroundJobs::new(1, 1);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (_ticket, _rx) = jobs.submit(SAVE_TIMEOUT, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        started_rx.recv().unwrap();

        let mut state = state();
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("blocked.png");
        std::fs::create_dir(&destination).unwrap();
        state.start_save(&destination, &jobs);
        let ctx = egui::Context::default();
        let mut close = false;
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        state.render_ui(
                            ui,
                            ctx,
                            &little_clip_core::palette::AppPalette::default(),
                            &mut close,
                        );
                    });
                });
            },
        );
        assert!(!close);
        assert!(output.viewport_output.values().any(|output| {
            output
                .commands
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::CancelClose))
        }));
        release_tx.send(()).unwrap();
        wait_for_save(&mut state);
        assert!(
            state
                .status_toast
                .as_ref()
                .unwrap()
                .0
                .contains("Failed to save")
        );
        assert!(!state.current_rgba.is_empty());
    }

    #[test]
    fn rendered_background_removal_copy_left_targets_current_cutout_payload() {
        let cutout = RgbaImage::from_fn(3, 2, |x, y| {
            image::Rgba([
                20 + x as u8,
                80 + y as u8,
                140,
                if x == 0 { 0 } else { 200 },
            ])
        });
        let mut state = state();
        state.current_rgba = Arc::new(cutout.clone());
        state.active_mode = ImageToolMode::RemoveBg;
        state.rendering_frame = true;
        let palette = AppPalette::default();
        let ctx = egui::Context::default();
        let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(900.0, 900.0));

        let initial = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(screen_rect),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        state.render_remove_bg_toolbar(ui, ctx, &palette);
                    })
                });
            },
        );
        let left_button = initial
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "Left hand" => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("rendered Background Removal Left hand action");
        let click = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [
            vec![egui::Event::PointerMoved(left_button)],
            vec![
                egui::Event::PointerMoved(left_button),
                click(left_button, true),
            ],
            vec![
                egui::Event::PointerMoved(left_button),
                click(left_button, false),
            ],
        ] {
            let _ = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen_rect),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            state.render_remove_bg_toolbar(ui, ctx, &palette);
                        })
                    });
                },
            );
        }
        state.rendering_frame = false;
        let hand = state
            .copy_requested
            .take()
            .expect("rendered Copy Left should request a hand-slot copy");
        assert_eq!(hand, HandSide::Left);

        let stamp = state.input_stamp();
        let composed = compose_display_image(state.current_rgba.as_ref().clone(), &stamp);
        let encoded = encode_png(&composed).unwrap();
        let mut pushed = None;
        deliver_image_copy(
            &encoded,
            hand,
            || false,
            |request| {
                pushed = Some(request.clone());
                Ok(())
            },
            |_, _| Ok(()),
        )
        .unwrap();
        let Some(IpcRequest::PushImage { bytes, mime, hand }) = pushed else {
            panic!("Background Removal should route an image to Left Hand");
        };
        assert_eq!(hand, HandSide::Left);
        assert_eq!(mime, "image/png");
        assert_eq!(image::load_from_memory(&bytes).unwrap().to_rgba8(), cutout);
    }

    #[test]
    fn pending_redaction_and_crop_are_burned_into_export_without_changing_canvas() {
        let mut state = state();
        state.redaction_state.boxes.push(RedactionBox {
            normalized_rect: Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(0.5, 1.0)),
            style: RedactionStyle::Black,
        });
        state.active_mode = ImageToolMode::Crop;
        state.crop_state.normalized_rect =
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(0.75, 1.0));
        let original = state.current_rgba.clone();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/export");
        state.save_image_to_path(&path);
        wait_for_save(&mut state);
        let saved = image::open(path.with_extension("png")).unwrap().to_rgba8();
        assert_eq!(saved.dimensions(), (18, 16));
        assert_eq!(saved.get_pixel(0, 0), &image::Rgba([0, 0, 0, 255]));
        assert_eq!(saved.get_pixel(17, 0), original.get_pixel(17, 0));
        assert_eq!(state.current_rgba, original);
    }

    #[test]
    fn queue_rejection_restores_exact_canvas_without_copying_or_losing_edits() {
        let jobs = BackgroundJobs::new(1, 1);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (_ticket, _rx) = jobs.submit(SAVE_TIMEOUT, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        started_rx.recv().unwrap();
        let (_ticket, _rx) = jobs.submit(SAVE_TIMEOUT, || ());
        let mut state = state();
        let pointer = state.current_rgba.as_raw().as_ptr();
        let dir = tempfile::tempdir().unwrap();
        state.start_save(&dir.path().join("rejected.png"), &jobs);
        state.poll_save_job();
        assert!(state.save_job.is_none());
        assert_eq!(state.current_rgba.as_raw().as_ptr(), pointer);
        assert!(
            state
                .status_toast
                .as_ref()
                .unwrap()
                .0
                .contains("queue is full")
        );
        release_tx.send(()).unwrap();
    }

    #[test]
    fn cancelled_queued_save_restores_canvas_and_preserves_destination() {
        let jobs = BackgroundJobs::new(1, 2);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (_ticket, _rx) = jobs.submit(SAVE_TIMEOUT, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        started_rx.recv().unwrap();
        let mut state = state();
        let pointer = state.current_rgba.as_raw().as_ptr();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("existing.png");
        std::fs::write(&path, b"existing data").unwrap();
        state.start_save(&path, &jobs);
        let job = state.save_job.as_ref().unwrap();
        assert!(job.cancel());
        release_tx.send(()).unwrap();
        wait_for_save(&mut state);
        assert_eq!(state.current_rgba.as_raw().as_ptr(), pointer);
        assert_eq!(std::fs::read(path).unwrap(), b"existing data");
    }

    #[test]
    fn failed_write_restores_canvas_and_leaves_current_identity_unchanged() {
        let mut state = state();
        let original = state.current_rgba.clone();
        let dir = tempfile::tempdir().unwrap();
        let invalid_parent = dir.path().join("file");
        std::fs::write(&invalid_parent, b"not a directory").unwrap();
        state.save_image_to_path(&invalid_parent.join("export.png"));
        wait_for_save(&mut state);
        assert_eq!(state.current_rgba, original);
        assert_eq!(state.title, "original");
        assert!(state.path.is_none());
        assert!(
            state
                .status_toast
                .as_ref()
                .unwrap()
                .0
                .contains("Failed to save")
        );
    }

    #[test]
    fn stale_conversion_bytes_do_not_bypass_new_redactions() {
        let mut state = state();
        state.active_mode = ImageToolMode::Convert;
        state.convert_state.target_format = ConvertTargetFormat::Png;
        state.update_conversion();
        state.redaction_state.boxes.push(RedactionBox {
            normalized_rect: Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            style: RedactionStyle::Black,
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("redacted.png");
        state.save_image_to_path(&path);
        wait_for_save(&mut state);
        let saved = image::open(path).unwrap().to_rgba8();
        assert!(saved.pixels().all(|p| *p == image::Rgba([0, 0, 0, 255])));
    }

    #[test]
    fn save_completion_keeps_new_edits_and_updates_adopted_file_metadata() {
        for backed in [true, false] {
            let mut state = state();
            let stamp = state.input_stamp();
            let jobs = BackgroundJobs::new(1, 1);
            let (ticket, ignored_rx) = jobs.submit(SAVE_TIMEOUT, || ());
            drop(ignored_rx);
            let (tx, rx) = mpsc::channel();
            state.save_job = Some(ImageSaveJob {
                ticket,
                phase: Arc::new(AtomicU8::new(CANCELLABLE)),
                snapshot_ready: Arc::new(AtomicBool::new(true)),
                canvas: Arc::new(Mutex::new(Some((
                    std::mem::take(&mut state.current_rgba),
                    Vec::new(),
                )))),
                receiver: rx,
                stamp,
                restored: false,
            });
            state.poll_save_job();
            assert!(!state.save_snapshot_pending());
            assert!(state.save_job.is_some());
            Arc::make_mut(&mut state.current_rgba).put_pixel(0, 0, image::Rgba([1, 2, 3, 255]));
            state.mark_pixels_changed();
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("old_snapshot.jpg");
            let source = backed.then(|| {
                std::fs::write(&path, b"saved copy").unwrap();
                crate::file_source::FileSource::capture(&path).unwrap()
            });
            tx.send(Ok(Ok(SaveResult {
                source,
                path: path.clone(),
                file_size: 10,
            })))
            .unwrap();
            state.poll_save_job();
            if backed {
                assert_eq!(state.path.as_deref(), Some(path.as_path()));
                assert_eq!(state.title, "old_snapshot.jpg");
                assert_eq!(state.mime, "image/jpeg");
                assert_eq!(state.file_size_bytes, 10);
            } else {
                assert!(state.path.is_none());
                assert_eq!(state.title, "original");
            }
            assert_eq!(
                state.current_rgba.get_pixel(0, 0),
                &image::Rgba([1, 2, 3, 255])
            );
            assert!(
                state
                    .status_toast
                    .as_ref()
                    .unwrap()
                    .0
                    .contains("current edits are unsaved")
            );
        }
    }
    #[test]
    fn current_conversion_bytes_and_live_buffers_survive_save() {
        for (format, extension) in [
            (ConvertTargetFormat::Webp, "webp"),
            (ConvertTargetFormat::Jpeg, "JFIF"),
        ] {
            let mut state = state();
            state.active_mode = ImageToolMode::Convert;
            state.convert_state.target_format = format;
            state.convert_state.quality = 37;
            state.update_conversion();
            let expected = state.convert_state.encoded_bytes.clone();
            let canvas_pointer = state.current_rgba.as_raw().as_ptr();
            let bytes_pointer = state.convert_state.encoded_bytes.as_ptr();
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(format!("converted.{extension}"));
            state.save_image_to_path(&path);
            wait_for_save(&mut state);
            assert_eq!(std::fs::read(path).unwrap(), expected);
            assert_eq!(state.current_rgba.as_raw().as_ptr(), canvas_pointer);
            assert_eq!(state.convert_state.encoded_bytes.as_ptr(), bytes_pointer);
        }
    }

    #[test]
    fn stale_jpeg_conversion_uses_selected_quality_and_current_composition() {
        for extension in ["jpeg", "JFIF"] {
            let mut state = state();
            state.active_mode = ImageToolMode::Convert;
            state.convert_state.target_format = ConvertTargetFormat::Jpeg;
            state.convert_state.quality = 21;
            state.update_conversion();
            state.markup_state.items.push(MarkupShape::Rectangle {
                rect: Rect::from_min_max(Pos2::ZERO, Pos2::new(0.5, 1.0)),
                color: Color32::RED,
                width: 1.0,
                filled: true,
                rounding: 0.0,
            });
            let expected = encode_jpeg_with_quality(&state.current_display_image(), 21).unwrap();
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(format!("current.{extension}"));
            state.save_image_to_path(&path);
            wait_for_save(&mut state);
            assert_eq!(std::fs::read(path).unwrap(), expected);
        }
    }

    #[cfg(unix)]
    #[test]
    fn saving_through_existing_symlink_preserves_link_and_updates_target() {
        let mut state = state();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.png");
        std::fs::write(&target, b"old").unwrap();
        let link = dir.path().join("link.png");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        state.save_image_to_path(&link);
        wait_for_save(&mut state);
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            image::open(target).unwrap().to_rgba8().dimensions(),
            (24, 16)
        );
    }
    #[cfg(unix)]
    #[test]
    fn saving_preserves_hardlink_identity_and_normal_create_permissions() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let mut state = state();
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.png");
        let alias = dir.path().join("alias.png");
        std::fs::write(&target, b"old").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::fs::hard_link(&target, &alias).unwrap();
        let inode = std::fs::metadata(&target).unwrap().ino();
        state.save_image_to_path(&target);
        wait_for_save(&mut state);
        assert_eq!(std::fs::metadata(&target).unwrap().ino(), inode);
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(
            std::fs::read(&alias).unwrap(),
            std::fs::read(&target).unwrap()
        );
        let control = dir.path().join("ordinary.png");
        let new_file = dir.path().join("new.png");
        std::fs::write(&control, b"ordinary").unwrap();
        state.save_image_to_path(&new_file);
        wait_for_save(&mut state);
        assert_eq!(
            std::fs::metadata(control).unwrap().permissions().mode() & 0o777,
            std::fs::metadata(new_file).unwrap().permissions().mode() & 0o777
        );
    }
    #[test]
    fn write_boundary_cannot_cancel_a_successful_result() {
        let jobs = BackgroundJobs::new(1, 1);
        let phase = Arc::new(AtomicU8::new(CANCELLABLE));
        let worker_phase = Arc::clone(&phase);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (ticket, receiver) = jobs.submit(Duration::MAX, move || {
            begin_write(&worker_phase, Instant::now()).unwrap();
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            Ok(SaveResult {
                source: None,
                path: PathBuf::from("written.png"),
                file_size: 42,
            })
        });
        let job = ImageSaveJob {
            ticket,
            phase,
            snapshot_ready: Arc::new(AtomicBool::new(true)),
            canvas: Arc::new(Mutex::new(None)),
            receiver,
            stamp: state().input_stamp(),
            restored: true,
        };
        started_rx.recv().unwrap();
        assert!(!job.cancel(), "writing must win over late cancellation");
        assert_eq!(job.phase.load(Ordering::Acquire), WRITING);
        release_tx.send(()).unwrap();
        assert!(matches!(
            job.receiver.recv().unwrap(),
            Ok(Ok(SaveResult { file_size: 42, .. }))
        ));
    }

    #[test]
    fn cancellation_and_write_boundary_have_exactly_one_winner() {
        for _ in 0..32 {
            let phase = Arc::new(AtomicU8::new(CANCELLABLE));
            let worker_phase = Arc::clone(&phase);
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let worker_barrier = Arc::clone(&barrier);
            let worker = std::thread::spawn(move || {
                worker_barrier.wait();
                begin_write(&worker_phase, Instant::now()).is_ok()
            });
            barrier.wait();
            let cancelled = phase
                .compare_exchange(CANCELLABLE, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
                .is_ok();
            let writing = worker.join().unwrap();
            assert_ne!(cancelled, writing);
            assert_eq!(
                phase.load(Ordering::Acquire),
                if writing { WRITING } else { CANCELLED }
            );
        }
    }

    #[test]
    fn preparation_timeout_prevents_crossing_write_boundary() {
        let phase = AtomicU8::new(CANCELLABLE);
        let expired = Instant::now() - SAVE_TIMEOUT - Duration::from_secs(1);
        assert_eq!(
            begin_write(&phase, expired).unwrap_err(),
            "Image save timed out"
        );
        assert_eq!(phase.load(Ordering::Acquire), CANCELLABLE);
    }

    #[test]
    fn snapshot_pending_preview_paints_opaque_redactions_over_texture() {
        let mut state = state();
        state.redaction_state.boxes.push(RedactionBox {
            normalized_rect: Rect::from_min_max(Pos2::new(0.6, 0.0), Pos2::new(1.0, 1.0)),
            style: RedactionStyle::Black,
        });
        let ctx = egui::Context::default();
        state.texture = Some(ctx.load_texture(
            "pending-preview",
            egui::ColorImage::filled([24, 16], Color32::WHITE),
            egui::TextureOptions::LINEAR,
        ));
        let texture_id = state.texture.as_ref().unwrap().id();
        let jobs = BackgroundJobs::new(1, 1);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (_ticket, _rx) = jobs.submit(SAVE_TIMEOUT, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });
        started_rx.recv().unwrap();
        let dir = tempfile::tempdir().unwrap();
        state.start_save(&dir.path().join("pending.png"), &jobs);
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 400.0))),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        assert!(state.render_save_progress(
                            ui,
                            ctx,
                            &little_clip_core::palette::AppPalette::default()
                        ));
                    })
                });
            },
        );
        let (texture_index, image_rect) = output
            .shapes
            .iter()
            .enumerate()
            .find_map(|(i, shape)| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill_texture_id() == texture_id => {
                    Some((i, rect.rect))
                }
                egui::Shape::Mesh(mesh) if mesh.texture_id == texture_id => Some((
                    i,
                    mesh.vertices
                        .iter()
                        .fold(Rect::NOTHING, |mut bounds, vertex| {
                            bounds.extend_with(vertex.pos);
                            bounds
                        }),
                )),
                _ => None,
            })
            .expect("retained preview texture was not painted");
        let expected = Rect::from_min_max(
            Pos2::new(
                image_rect.min.x + image_rect.width() * 0.6,
                image_rect.min.y,
            ),
            image_rect.max,
        );
        assert!(output.shapes.iter().skip(texture_index + 1).any(|shape| matches!(&shape.shape, egui::Shape::Rect(rect) if rect.fill == Color32::BLACK && rect.rect == expected)), "opaque redaction must cover the corresponding retained pixels");
        assert!(state.save_job.as_ref().unwrap().cancel());
        release_tx.send(()).unwrap();
        wait_for_save(&mut state);
    }
}

/// Controlled job fixtures used by desktop hosts' session-lifetime tests.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support {
    use super::*;
    pub fn palette_job_pending(state: &ImagePreviewState) -> bool {
        state.palette_ticket.is_some()
    }

    pub fn install_pending_encoded_copy(
        state: &mut ImagePreviewState,
        jobs: &BackgroundJobs,
        complete: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) {
        state.copy_job = Some(ImageCopyJob::start_encoded_with(
            Arc::new(b"encoded".to_vec()),
            "image/png".into(),
            "success".into(),
            "fallback".into(),
            jobs,
            move |_, _, _, _, _| complete(),
        ));
    }
}
