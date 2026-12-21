//! Rebalance the two capsules captured on a single strike. Bleed, strip
//! processing, and speaker pan are excluded just as they are in Focus.
use super::*;

#[derive(Default, PartialEq, Clone, Copy)]
pub(super) enum Window {
    Tip,
    #[default]
    Attack,
    Body,
}

impl Window {
    fn samples(self) -> usize {
        match self {
            Self::Tip => 240,
            Self::Attack => 960,
            Self::Body => 3840,
        }
    }
}

struct Mix {
    gain: [f32; 2],
    scale: f32,
    balance: Option<f32>,
}

impl Mix {
    fn new(samples: &[[f32; 2]], gain: [f32; 2]) -> Self {
        let mut peak = 0f32;
        let mut power = [0.; 2];
        let mut cross = 0.;
        for &[a, b] in samples {
            let (x, y) = (a * gain[0], b * gain[1]);
            power[0] += x * x;
            power[1] += y * y;
            cross += x * y;
            peak = peak.max(x.abs()).max(y.abs());
        }
        // Compare with two uncorrelated inputs at the same levels.
        // Unlike correlation alone this accounts for an uneven balance.
        let balance = (power[0].min(power[1]) > 1e-12)
            .then(|| (2. * cross / (power[0] + power[1])).clamp(-1., 1.));
        Self {
            gain,
            scale: 1. / peak.max(1e-8),
            balance,
        }
    }

    fn label(&self, flipped: bool) -> String {
        let Some(v) = self.balance else {
            return "—".into();
        };
        let ratio = if flipped { 1. - v } else { 1. + v };
        if ratio < 1e-6 {
            return "≤ −60 dB".into();
        }
        format!("{:+.1} dB", 10. * ratio.log10())
    }

    fn draw(&self, ui: &Ui, rect: egui::Rect, samples: &[[f32; 2]]) {
        let p = ui.painter_at(rect);
        let plot = rect.shrink2(vec2(10., 20.));
        let y = plot.center().y;
        let x = |n: usize| plot.left() + n as f32 * plot.width() / samples.len() as f32;
        p.hline(plot.x_range(), y, (1., plot_grid(ui)));
        for index in 0..=4 {
            let n = index * samples.len() / 4;
            p.vline(x(n), plot.y_range(), (1., plot_grid(ui)));
            let align = match index {
                0 => Align2::LEFT_TOP,
                4 => Align2::RIGHT_TOP,
                _ => Align2::CENTER_TOP,
            };
            p.text(
                pos2(x(n), plot.bottom()),
                align,
                format!("{} ms", (n as f32 * 100000. / RATE).round() / 100.),
                FontId::monospace(11.),
                ui.visuals().weak_text_color(),
            );
        }
        for (i, ink) in [AQUA, GOLD].into_iter().enumerate() {
            if self.gain[i] == 0. {
                continue;
            }
            let scale = self.scale * self.gain[i] * 0.5 * plot.height();
            let points = samples
                .iter()
                .enumerate()
                .map(|(n, v)| pos2(x(n), y - scale * v[i]))
                .collect();
            p.add(egui::Shape::line(points, (1.3, trace_color(ui, ink))));
        }
    }
}

impl Comparison {
    pub(in super::super) fn pair_view(
        &mut self,
        ui: &mut Ui,
        h: f32,
        id: usize,
        piece: &mut Piece,
    ) {
        let samples = self
            .current
            .as_ref()
            .filter(|hit| hit.id == id)
            .map_or(&[][..], |hit| {
                &hit.pair[..hit.pair.len().min(self.pair_window.samples())]
            });
        let gain = [
            piece.level,
            if piece.invert {
                -piece.bottom
            } else {
                piece.bottom
            },
        ];
        let mix = Mix::new(samples, gain);
        ui.horizontal_wrapped(|ui| {
            ui.strong(piece.label(id));
            for (i, label) in piece.mic_names(id).into_iter().enumerate() {
                if gain[i] == 0. {
                    ui.weak(format!("{label} off"));
                } else {
                    ui.colored_label(trace_color(ui, [AQUA, GOLD][i]), label);
                }
            }
            ui.separator();
            for (window, label) in [
                (Window::Tip, "5 ms"),
                (Window::Attack, "20 ms"),
                (Window::Body, "80 ms"),
            ] {
                ui.selectable_value(&mut self.pair_window, window, label);
            }
            if mix.balance.is_some() {
                ui.monospace(format!("Sum {}", mix.label(false)))
                    .on_hover_text("Change in power relative to two uncorrelated signals at these levels. Negative values mean cancellation.");
                if ui.button(format!("Flip  {}", mix.label(true)))
                    .on_hover_text("Reverse the second microphone. The value predicts how the sum changes for this strike.")
                    .clicked()
                {
                    piece.invert = !piece.invert;
                }
            }
        });
        let (rect, response) = graph(ui, h);
        response.on_hover_text("Last strike before bleed and EQ. Levels and polarity update here immediately. Strike again after moving a microphone.");
        if samples.len() < 2 || gain == [0.; 2] {
            let message = if gain == [0.; 2] {
                "Raise a mic level to see its signal".into()
            } else {
                format!("Strike {} to compare mic signals", piece.label(id))
            };
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                message,
                FontId::proportional(14.),
                ui.visuals().weak_text_color(),
            );
        } else {
            mix.draw(ui, rect, samples);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pair_reports_energy_change_for_polarity_and_unbalanced_microphones() {
        let impulse = [[1., -1.], [-0.5, 0.5]];
        let raw = Mix::new(&impulse, [1., 1.]);
        assert_eq!(raw.label(false), "≤ −60 dB");
        assert_eq!(raw.label(true), "+3.0 dB");
        assert_eq!(Mix::new(&impulse, [1., -0.5]).label(false), "+2.6 dB");
        assert_eq!(Mix::new(&impulse, [1., 0.]).balance, None);
        let separate = [[1., 0.], [0., 1.]];
        assert_eq!(Mix::new(&separate, [1., 1.]).balance, Some(0.));
    }
}
