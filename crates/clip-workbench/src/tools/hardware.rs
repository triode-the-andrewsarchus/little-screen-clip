//! On-demand local devices. Leaving a tool retires its input immediately.
mod camera;
mod keys;
mod radio;
pub(super) use radio::Receiver;
mod stream;

use egui::Ui;
pub(super) const TABS: &[&str] = &["Keyboard tester", "Webcam"];

#[derive(Default)]
pub(super) struct State {
    keyboard: keys::Tester,
    pub camera: camera::Camera,
    active: Option<usize>,
}

impl State {
    pub fn poll_saves(&mut self, ctx: &egui::Context) -> bool {
        self.camera.export.poll(ctx);
        self.keyboard.poll_save(ctx) || self.camera.export.saving()
    }

    pub fn suspend(&mut self) {
        self.keyboard.stop();
        self.camera.stop();
        self.active = None;
    }

    pub fn show(&mut self, ui: &mut Ui, index: usize) {
        if self.active != Some(index) {
            self.suspend();
            self.active = Some(index);
            if index == 1 {
                self.camera.discover();
            }
        }
        match index {
            0 => self.keyboard.show(ui),
            _ => self.camera.show(ui),
        }
    }
}
