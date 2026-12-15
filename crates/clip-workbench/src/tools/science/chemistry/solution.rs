use super::{Ui, field, value, view};
#[derive(PartialEq)]
enum Mode {
    Solid,
    Molarity,
    Stock,
    Serial,
}
pub(super) struct Solution {
    mode: Mode,
    grams: f64,
    volume: f64,
    target: f64,
    stock: f64,
    factor: f64,
    steps: usize,
}
impl Default for Solution {
    fn default() -> Self {
        Self {
            mode: Mode::Solid,
            grams: 1.,
            volume: 100.,
            target: 0.1,
            stock: 1.,
            factor: 2.,
            steps: 5,
        }
    }
}
impl Solution {
    pub fn show(&mut self, ui: &mut Ui, molar: f64) {
        view::panel(ui, |ui| {
            ui.strong("Solution preparation");
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.mode, Mode::Solid, "From solid");
                ui.selectable_value(&mut self.mode, Mode::Molarity, "Molarity");
                ui.selectable_value(&mut self.mode, Mode::Stock, "Dilute stock");
                ui.selectable_value(&mut self.mode, Mode::Serial, "Serial dilution");
            });
            if self.mode == Mode::Molarity {
                field(ui, "Solute", &mut self.grams, 0.0..=1e9, "g", 0.01);
            }
            if matches!(self.mode, Mode::Stock | Mode::Serial) {
                field(ui, "Stock", &mut self.stock, 1e-6..=1e4, "mol/L", 0.001);
            }
            if matches!(self.mode, Mode::Solid | Mode::Stock) {
                field(ui, "Target", &mut self.target, 1e-6..=1e4, "mol/L", 0.001);
            }
            field(
                ui,
                if self.mode == Mode::Serial {
                    "Volume per step"
                } else {
                    "Final volume"
                },
                &mut self.volume,
                0.001..=1e8,
                "mL",
                0.1,
            );
            match self.mode {
                Mode::Solid => {
                    ui.separator();
                    value(
                        ui,
                        "Solute",
                        format!("{:.7} g", molar * self.volume * self.target / 1000.),
                    );
                    ui.weak("Dissolve the solid and bring the solution to the final volume.");
                }
                Mode::Molarity => value(
                    ui,
                    "Concentration",
                    format!("{:.7} mol/L", self.grams * 1000. / (molar * self.volume)),
                ),
                Mode::Stock if self.target > self.stock => {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "Choose a target at or below the stock concentration.",
                    );
                }
                Mode::Stock => self.transfer(ui, self.stock / self.target),
                Mode::Serial => self.serial(ui),
            }
        });
    }
    fn transfer(&self, ui: &mut Ui, factor: f64) {
        let stock = self.volume / factor;
        ui.separator();
        value(ui, "Transfer", format!("{stock:.6} mL"));
        value(ui, "Make up to", format!("{} mL", self.volume));
        value(
            ui,
            "Diluent (approx.)",
            format!("{:.6} mL", self.volume - stock),
        );
    }
    fn serial(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Factor");
            ui.add(
                egui::DragValue::new(&mut self.factor)
                    .speed(0.1)
                    .range(1.01..=1000.)
                    .suffix("×"),
            );
            ui.label("Steps");
            ui.add(egui::DragValue::new(&mut self.steps).range(1..=24));
        });
        self.transfer(ui, self.factor);
        ui.weak("Repeat with the previous solution at each step.");
        egui::Grid::new("serial_concentrations")
            .striped(true)
            .show(ui, |ui| {
                for step in 1..=self.steps {
                    ui.label(format!("Step {step}"));
                    ui.monospace(format!(
                        "{:.6e} mol/L",
                        self.stock / self.factor.powi(step as i32)
                    ));
                    ui.end_row();
                }
            });
    }
}
