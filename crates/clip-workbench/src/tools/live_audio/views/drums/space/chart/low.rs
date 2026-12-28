use super::*;

#[derive(PartialEq)]
struct Input {
    body: placement::Instrument,
    mic: Capsule,
    room: SpectrumKey,
    id: usize,
    rear: bool,
    max: f32,
}

#[derive(Default)]
pub(super) struct Graph {
    input: Option<Input>,
    samples: Vec<f32>,
}

impl Graph {
    fn update(&mut self, s: &Study, count: usize, max: f32) {
        let input = Input {
            body: s.g.instruments[s.id],
            mic: s.mic,
            room: SpectrumKey::new(&s.room),
            id: s.id,
            rear: s.rear,
            max,
        };
        if self.input.as_ref() == Some(&input) && self.samples.len() == count {
            return;
        }
        self.input = Some(input);
        let bank = sound::Resonances::new(&s.bank, &s.g, s.id, s.mic, s.rear);
        self.samples.clear();
        self.samples
            .extend((0..count).map(|i| db(bank.magnitude(max * i as f32 / (count - 1) as f32))));
    }

    pub(super) fn show(&mut self, ui: &mut Ui, s: &Study, mode: Mode) -> Option<[u8; 3]> {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Late modes").on_hover_text("Response to unit pressure before channel gain. Includes the directional source, mic pattern and low-pass crossover. Direct sound, early reflections and diffuse reverb are separate.");
            if !s.room.treatment.modes {
                ui.weak("Preview only");
            }
            ui.colored_label(trace_color(ui, BLUE), format!("Selected  {:.1} Hz", mode.frequency));
            if let Some(f) = s.pitch {
                ui.colored_label(trace_color(ui, GOLD), format!("{}  {f:.1} Hz", s.label));
            }
            ui.weak("Click a peak to inspect the nearest mode");
        });
        let (r, res) = canvas(ui);
        let p = ui.painter();
        if s.mic.internal {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                "An internal kick mic does not receive the room return.",
                FontId::proportional(15.),
                ui.visuals().text_color(),
            );
            return None;
        }
        // Include the estimated pitch marker without collapsing the bass range
        // into a few pixels on high-pitched drums.
        let upper = (s.bank.crossover * 1.65).max((s.pitch.unwrap_or_default() + 8.).min(280.));
        let max = (upper / 20.).ceil() * 20.;
        self.update(s, (r.width() * 1.8).clamp(720., 4200.) as usize, max);
        let x = |f: f32| r.left() + r.width() * f / max;
        let y = db_axis(ui, r, 48., 24.);
        axes(ui, r, max);
        let line = self
            .samples
            .iter()
            .enumerate()
            .map(|(n, &v)| {
                pos2(
                    r.left() + n as f32 * r.width() / (self.samples.len() - 1) as f32,
                    y(v),
                )
            })
            .collect();
        p.add(Shape::line(line, (1.9, trace_color(ui, AQUA))));
        p.vline(x(mode.frequency), r.y_range(), (2., trace_color(ui, BLUE)));
        if let Some(f) = s.pitch
            && f < max
        {
            p.add(Shape::dashed_line(
                &[pos2(x(f), r.top()), pos2(x(f), r.bottom())],
                (2., trace_color(ui, GOLD)),
                6.,
                3.,
            ));
        }
        let pt = res.hover_pos().filter(|pt| r.contains(*pt))?;
        let hz = (pt.x - r.left()) * max / r.width();
        let nearest = s.nearest(hz)?;
        let level = self.samples[((self.samples.len() - 1) as f32 * hz / max).round() as usize];
        p.circle_filled(pos2(pt.x, y(level)), 3.5, trace_color(ui, AQUA));
        readout(
            ui,
            r,
            pt.x,
            format!(
                "{hz:.1} Hz   {level:+.1} dB   ·   nearest {:.1} Hz",
                nearest.frequency
            ),
        );
        res.clicked().then_some(nearest.order)
    }
}

fn axes(ui: &Ui, r: Rect, max: f32) {
    let p = ui.painter();
    let ink = ui.visuals().weak_text_color();
    let step = if max > 240. { 40 } else { 20 };
    for hz in (0..=max as usize).step_by(step) {
        let x = r.left() + hz as f32 * r.width() / max;
        p.vline(x, r.y_range(), (1., plot_grid(ui)));
        p.text(
            pos2(x, r.bottom() + 5.),
            Align2::CENTER_TOP,
            hz.to_string(),
            FontId::monospace(11.),
            ink,
        );
    }
}

#[test]
fn room_modes_follow_the_measured_path_and_active_boundaries_only() {
    let ctx = egui::Context::default();
    clip_ui::test_support::run_ui(&ctx, egui::RawInput::default(), |ui| {
        let mut kit = Kit::default();
        let mut plot = Graph::default();
        let study = |k: &Kit| {
            Study::new(
                k,
                SNARE,
                Destination::Close(SNARE, false),
                false,
                spectrum(ui, &k.space),
            )
        };
        let original = study(&kit);
        plot.update(&original, 201, 200.);
        let curve = plot.samples.clone();

        kit.space.spacing += 0.25;
        kit.space.distance += 0.1;
        kit.space.treatment.reflected_coupling = !kit.space.treatment.reflected_coupling;
        kit.space.treatment.modes = !kit.space.treatment.modes;
        kit.space.rt60 += 0.1;
        let other = study(&kit);
        assert!(Arc::ptr_eq(&original.bank, &other.bank));
        plot.samples[0] = f32::NAN;
        plot.update(&other, 201, 200.);
        assert!(
            plot.samples[0].is_nan(),
            "unrelated edit rebuilt the close mic trace"
        );

        kit.pieces[SNARE].move_top(87.);
        let moved = study(&kit);
        assert!(Arc::ptr_eq(&original.bank, &moved.bank));
        plot.update(&moved, 201, 200.);
        assert!(plot.samples[0].is_finite());
        assert_ne!(plot.samples, curve);

        kit.space.width += 0.2;
        let resized = study(&kit);
        assert!(!Arc::ptr_eq(&original.bank, &resized.bank));
        kit.space.treatment.physical = false;
        let manual = study(&kit);
        assert!(!Arc::ptr_eq(&resized.bank, &manual.bank));
        kit.space.treatment.walls[1] = Material::Glass;
        kit.space.damping *= 0.5;
        assert!(Arc::ptr_eq(&manual.bank, &study(&kit).bank));
        kit.space.rt60 += 0.1;
        assert!(!Arc::ptr_eq(&manual.bank, &study(&kit).bank));
    });
}
