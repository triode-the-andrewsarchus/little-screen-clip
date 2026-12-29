//! On-demand local devices. Leaving a tool retires its input immediately.
mod camera;
mod keys;
mod pinout;
mod radio;
pub(super) use radio::Receiver;
mod stream;

use egui::Ui;
pub(super) const TABS: &[&str] = &["Keyboard tester", "Webcam", "Harness Maker"];

#[derive(Default)]
pub(super) struct State {
    keyboard: keys::Tester,
    pub camera: camera::Camera,
    pinout: pinout::Bench,
    active: Option<usize>,
}

impl State {
    pub(super) fn defer_close(&mut self) -> bool {
        self.keyboard.defer_close()
    }

    pub(super) fn confirm_keyboard_change(&mut self, ctx: &egui::Context) {
        self.keyboard.confirm_change(ctx);
    }

    pub fn poll_saves(&mut self, ctx: &egui::Context) -> bool {
        self.camera.export.poll(ctx);
        let pinout_busy = self.pinout.poll_save(ctx);
        self.keyboard.poll_save(ctx) || self.camera.export.saving() || pinout_busy
    }

    pub fn keyboard_drop(
        &mut self,
        ctx: &egui::Context,
        path: Option<std::path::PathBuf>,
        hovered: bool,
    ) {
        self.keyboard.handle_drop(ctx, path, hovered);
    }

    pub fn suspend(&mut self) {
        self.pinout.suspend();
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
            1 => self.camera.show(ui),
            _ => self.pinout.show(ui),
        }
    }
}
