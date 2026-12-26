//! On-demand local devices. Leaving a tool retires its input immediately.
mod camera;
mod keys;
mod pinout;
mod radio;
mod stream;

use egui::Ui;
pub(super) const TABS: &[&str] = &["Keyboard tester", "Webcam", "HackRF", "Harness Maker"];

#[derive(Default)]
pub(super) struct State {
    keyboard: keys::Tester,
    pub camera: camera::Camera,
    radio: radio::Receiver,
    pinout: pinout::Bench,
    active: Option<usize>,
}

impl State {
    pub fn poll_saves(&mut self, ctx: &egui::Context) -> bool {
        self.camera.export.poll(ctx);
        let pinout_busy = self.pinout.poll_save(ctx);
        self.keyboard.poll_save(ctx) || self.camera.export.saving() || pinout_busy
    }

    pub fn suspend(&mut self) {
        self.pinout.suspend();
        self.keyboard.stop();
        self.camera.stop();
        self.radio.stop();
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
            1 => self.camera.show(ui),
            2 => self.radio.show(ui),
            _ => self.pinout.show(ui),
        }
    }
}
