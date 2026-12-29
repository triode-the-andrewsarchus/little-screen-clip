use super::{Gesture, Kind, PAUSE, Pencil, recognize::recognize};

const RECT: &[[f64; 2]] = &[[0., 0.], [180., 3.], [180., 96.], [1., 94.], [1., 0.]];

#[test]
fn paused_shapes_keep_their_own_coordinates_and_ignore_short_or_ambiguous_marks() {
    let rect = recognize(RECT, 1.).unwrap();
    assert_eq!(rect, (Kind::Rectangle, [0., 0.], [180., 96.]));
    let diamond = [
        [15., 80.],
        [120., 17.],
        [221., 80.],
        [120., 145.],
        [17., 82.],
    ];
    assert_eq!(recognize(&diamond, 1.).unwrap().0, Kind::Diamond);
    let arc: Vec<_> = (0..=70)
        .map(|i| {
            let (s, c) = (i as f64 * std::f64::consts::TAU / 70.).sin_cos();
            [c * 100. + 1e8, s * 70. - 1e8]
        })
        .collect();
    assert_eq!(recognize(&arc, 1.).unwrap().0, Kind::Ellipse);
    let line = [[500., 28.], [434., 61.], [369., 92.]];
    assert_eq!(recognize(&line, 1.), Some((Kind::Line, line[0], line[2])));
    let arrow = [
        [0., 0.],
        [170., -7.],
        [143., -29.],
        [170., -7.],
        [139., 13.],
    ];
    assert_eq!(
        recognize(&arrow, 1.),
        Some((Kind::Arrow, arrow[0], arrow[1]))
    );
    assert!(recognize(&arrow, 0.1).is_none());
    assert!(recognize(&[[15., 20.]; 20], 2.).is_none());
    assert!(recognize(&[[0., 0.], [55., 65.], [105., 2.], [143., 70.]], 1.).is_none());
}

struct Stroke {
    ctx: egui::Context,
    raw: Gesture,
    pencil: Pencil,
}
impl Stroke {
    fn start(enabled: bool) -> Self {
        let mut stroke = Self {
            ctx: Default::default(),
            raw: Gesture::Draw {
                start: RECT[0],
                current: RECT[4],
                kind: Kind::Freedraw,
                points: RECT.to_vec(),
            },
            pencil: Pencil {
                enabled,
                ..Default::default()
            },
        };
        stroke.frame(0., Some(true), false);
        stroke
    }

    fn frame(&mut self, time: f64, pressed: Option<bool>, alt: bool) {
        let events = pressed
            .map(|pressed| egui::Event::PointerButton {
                pos: egui::pos2(15., 15.),
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            })
            .into_iter()
            .collect();
        let input = egui::RawInput {
            time: Some(time),
            events,
            ..Default::default()
        };
        let _ = clip_ui::test_support::run_frame(&self.ctx, input, |ctx| {
            self.pencil.update(ctx, &self.raw, 1., alt);
        });
    }

    fn finish(mut self, alt: bool) -> Kind {
        self.frame(1., Some(false), alt);
        let Gesture::Draw { kind, points, .. } = self.pencil.release(self.raw) else {
            panic!()
        };
        if kind == Kind::Freedraw {
            assert_eq!(points, RECT);
        }
        kind
    }
}

#[test]
fn releasing_without_a_preview_keeps_every_sample_even_on_a_slow_frame() {
    let mut default = Stroke::start(false);
    default.frame(0.9, None, false);
    assert_eq!(default.finish(false), Kind::Freedraw);
    let mut late = Stroke::start(true);
    late.frame(PAUSE - 0.001, None, false);
    assert_eq!(late.finish(false), Kind::Freedraw);
}

#[test]
fn motion_or_alt_returns_to_the_original_ink_and_the_preview_can_be_accepted_once() {
    let mut stroke = Stroke::start(true);
    stroke.frame(PAUSE + 0.02, None, false);
    assert!(matches!(
        stroke.pencil.feedback(Some(&stroke.raw)),
        Some(Gesture::Draw {
            kind: Kind::Rectangle,
            ..
        })
    ));
    assert_eq!(stroke.finish(false), Kind::Rectangle);
    let mut bypass = Stroke::start(true);
    bypass.frame(0.8, None, false);
    assert_eq!(bypass.finish(true), Kind::Freedraw);
    let mut moved = Stroke::start(true);
    moved.frame(0.8, None, false);
    if let Gesture::Draw { points, .. } = &mut moved.raw {
        points.push([84., 47.]);
    }
    moved.frame(0.81, None, false);
    assert!(moved.pencil.preview.is_none());
    assert!(moved.pencil.deadline.unwrap() > 1.3);
}
