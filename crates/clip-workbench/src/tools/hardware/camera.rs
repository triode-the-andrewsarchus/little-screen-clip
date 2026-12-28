use super::stream::Feed;
use crate::{BackgroundJobs, tools::art::ToolExport};
use egui::{ColorImage, ComboBox, TextureHandle, Ui};
use little_clip_core::{jobs::task::Task, process::CommandRequest};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

struct Device {
    name: String,
    path: String,
    sizes: Vec<[usize; 2]>,
}

fn sizes(output: &str) -> Vec<[usize; 2]> {
    let mut result = output
        .lines()
        .filter_map(|line| {
            let size = line.trim().strip_prefix("Size: Discrete ")?;
            let (w, h) = size.split_once('x')?;
            let [w, h] = [w.parse().ok()?, h.parse().ok()?];
            ((1..=4096).contains(&w) && (1..=4096).contains(&h) && w * h <= 4096 * 2160)
                .then_some([w, h])
        })
        .collect::<Vec<_>>();
    result.sort_unstable();
    result.dedup();
    result
}

fn discover(cancel: &AtomicBool) -> Result<Vec<Device>, String> {
    let query = |args: &[&str]| {
        CommandRequest::new("v4l2-ctl")
            .args(args)
            .timeout(Duration::from_secs(3))
            .max_output_bytes(256 * 1024)
            .run_cancellable(cancel)
            .map(|o| o.stdout_lossy())
            .map_err(|e| format!("Camera discovery failed (v4l2-ctl) · {e}"))
    };
    let inventory = query(&["--list-devices"])?;
    let mut name = "Camera";
    let mut devices = Vec::new();
    for line in inventory.lines().map(str::trim) {
        if line.ends_with(':') {
            name = line
                .split(" (")
                .next()
                .unwrap_or(line)
                .trim_end_matches(':');
        }
        let Some(number) = line
            .strip_prefix("/dev/video")
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(formats) = query(&["-d", line, "--list-formats-ext"]) else {
            continue;
        };
        let sizes = sizes(&formats);
        if !sizes.is_empty() {
            devices.push(Device {
                name: format!("{name} · video{number}"),
                path: line.into(),
                sizes,
            });
        }
    }
    Ok(devices)
}

#[derive(Default)]
pub(in crate::tools) struct Camera {
    pub export: ToolExport,
    scan: Option<Task<Result<Vec<Device>, String>>>,
    devices: Vec<Device>,
    index: usize,
    size: [usize; 2],
    device: Arc<std::sync::Mutex<()>>,
    feed: Option<Feed<Arc<ColorImage>>>,
    frame: Option<Arc<ColorImage>>,
    texture: Option<TextureHandle>,
    error: String,
    rate: Option<(Instant, u32, f32)>,
}

impl Camera {
    pub fn stop(&mut self) {
        self.feed = None;
        self.scan = None;
        self.frame = None;
        self.texture = None;
        self.rate = None;
    }
    pub fn discover(&mut self) {
        self.stop();
        self.error.clear();
        self.scan = Some(Task::start_unbounded(BackgroundJobs::global(), discover));
    }
    fn start(&mut self, ui: &Ui) {
        self.stop();
        self.error.clear();
        let [w, h] = self.size;
        let cmd = CommandRequest::new("ffmpeg").args([
            "-nostdin",
            "-loglevel",
            "error",
            "-f",
            "v4l2",
            "-video_size",
            &format!("{w}x{h}"),
            "-i",
            &self.devices[self.index].path,
            "-vf",
            "fps=30",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ]);
        self.feed = Some(Feed::start(
            ui.ctx(),
            cmd,
            self.device.clone(),
            w * h * 4,
            move |data| Some(Arc::new(ColorImage::from_rgba_unmultiplied([w, h], data))),
        ));
        self.rate = Some((Instant::now(), 0, 0.));
    }
    fn poll(&mut self, ui: &Ui) {
        if let Some(result) = self.scan.as_ref().and_then(Task::poll) {
            self.scan = None;
            self.index = 0;
            self.devices = result
                .map_err(|e| e.to_string())
                .and_then(|d| d)
                .unwrap_or_else(|e| {
                    self.error = e;
                    Vec::new()
                });
        }
        match self.feed.as_ref().and_then(Feed::take) {
            Some(Ok(frame)) => {
                if let Some(t) = &mut self.texture {
                    t.set(frame.clone(), Default::default());
                } else {
                    self.texture = Some(ui.ctx().load_texture(
                        "camera",
                        frame.clone(),
                        Default::default(),
                    ));
                }
                self.frame = Some(frame);
                if let Some((start, count, fps)) = &mut self.rate {
                    *count += 1;
                    if start.elapsed().as_secs_f32() >= 1. {
                        *fps = *count as f32 / start.elapsed().as_secs_f32();
                        *start = Instant::now();
                        *count = 0;
                    }
                }
            }
            Some(Err(e)) => {
                self.stop();
                self.error = format!("Preview failed (ffmpeg) · {e}");
            }
            None => {}
        }
    }
    fn controls(&mut self, ui: &mut Ui) {
        let old = (self.index, self.size);
        ComboBox::from_id_salt("camera")
            .width(275.)
            .selected_text(&self.devices[self.index].name)
            .show_ui(ui, |ui| {
                for (i, d) in self.devices.iter().enumerate() {
                    ui.selectable_value(&mut self.index, i, &d.name);
                }
            });
        let sizes = &self.devices[self.index].sizes;
        if !sizes.contains(&self.size) {
            self.size = *sizes.iter().min_by_key(|[w, _]| w.abs_diff(1280)).unwrap();
        }
        let label = |[w, h]: [usize; 2]| format!("{w} × {h}");
        ComboBox::from_id_salt("resolution")
            .selected_text(label(self.size))
            .show_ui(ui, |ui| {
                for &s in sizes {
                    ui.selectable_value(&mut self.size, s, label(s));
                }
            });
        if old != (self.index, self.size) {
            self.stop();
        }
        let live = self.feed.is_some();
        if live {
            if ui
                .add_enabled(self.frame.is_some(), egui::Button::new("Take picture"))
                .clicked()
            {
                self.feed = None;
            }
            if ui.button("Stop").clicked() {
                self.stop();
            }
            if let Some((_, _, fps)) = self.rate {
                ui.weak(format!("{fps:.1} fps · preview"));
            }
        } else if ui
            .button(if self.frame.is_some() {
                "Retake"
            } else {
                "Start preview"
            })
            .clicked()
        {
            self.start(ui);
        }
    }
    pub fn show(&mut self, ui: &mut Ui) {
        self.poll(ui);
        ui.horizontal_wrapped(|ui| {
            if self.scan.is_some() {
                ui.spinner();
                ui.label("Finding cameras…");
                ui.ctx().request_repaint_after(Duration::from_millis(75));
                return;
            }
            if !self.devices.is_empty() {
                self.controls(ui);
            }
            if ui.button("Refresh cameras").clicked() {
                self.discover();
            }
        });
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.error);
        }
        if self.feed.is_none()
            && let Some(frame) = self.frame.clone()
        {
            self.export.png_export(ui, "webcam.png", move |_| {
                Ok(image::RgbaImage::from_fn(
                    frame.resolution()[0] as u32,
                    frame.resolution()[1] as u32,
                    |x, y| image::Rgba(frame[(x as usize, y as usize)].to_array()),
                ))
            });
        }
        ui.separator();
        if let Some(t) = &self.texture {
            let size = t.resolution_vec2();
            let scale = (ui.available_width() / size.x)
                .min(ui.available_height() / size.y)
                .max(0.);
            ui.centered_and_justified(|ui| ui.image((t.id(), size * scale)));
        } else if self.scan.is_none() {
            ui.vertical_centered(|ui|{
                ui.add_space(ui.available_height()*0.32);
                ui.heading(if self.devices.is_empty(){"No compatible cameras found"}else if self.feed.is_some(){"Waiting for the first frame…"}else{"Camera off"});
                if self.devices.is_empty(){ui.weak("Connect a V4L2 camera and refresh.");}
                else if self.feed.is_none(){ui.weak("Start preview to check framing. Take picture freezes the full frame for saving.");}
            });
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn formats_are_unique_and_bounded() {
        assert_eq!(
            super::sizes(
                "Size: Discrete 640x480\n Size: Discrete 640x480\nSize: Discrete 65535x65535\nSize: Discrete 0x20"
            ),
            [[640, 480]]
        );
    }
}
