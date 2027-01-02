use super::*;
use crate::arrangement::surface::View;

fn plane(log: bool) -> Plane {
    let view = View {
        left: -1.,
        zoom: 200.,
        ..Default::default()
    };
    Plane {
        axis: Axis::new(
            Rect::from_min_size(pos2(50., 120.), vec2(800., 380.)),
            &view,
        ),
        scale: Scale {
            low: 0.,
            high: 24000.,
            log,
        },
        rate: 48000,
    }
}

#[test]
fn draft_resize_and_move_are_frequency_accurate_in_both_axes() {
    for log in [true, false] {
        let p = plane(log);
        let a = pos2(p.axis.x(0.), p.y(220.));
        let b = pos2(p.axis.x(0.75), p.y(5500.));
        let draft = Drag::new(p, b, None).value(p, a).unwrap();
        assert!(draft.start.abs() < 1e-6 && (draft.end - 0.75).abs() < 1e-6);
        assert!((draft.low_hz - 220.).abs() < 0.01 && (draft.high_hz - 5500.).abs() < 0.01);
        let e = Drag::new(p, b, Some(draft.clone()))
            .value(p, b + vec2(20., -4.))
            .unwrap();
        assert!((e.end - 0.85).abs() < 1e-6 && e.high_hz > draft.high_hz);
        assert_eq!(e.low_hz, draft.low_hz);
        let mid = p.rect(&e).center();
        let moved = Drag::new(p, mid, Some(e.clone()))
            .value(p, mid + vec2(100., -500.))
            .unwrap();
        assert!((moved.high_hz - 24000.).abs() < 0.05);
        assert!((moved.start - 0.5).abs() < 1e-6);
        assert_eq!(
            p.hit(&[draft, e, moved.clone()], p.rect(&moved).center()),
            Some(2)
        );
    }
}

#[test]
fn reopen_label_modify_then_undo_and_recall_to_another_track() {
    let mut s = Studio::blank(Default::default());
    s.recall_band(0.5, 3., [Some(300.), None]);
    assert!(s.spectrum.open);
    assert_eq!(s.spectrum.draft.as_ref().unwrap().high_hz, 24000.);
    s.apply_mask(Action::Delete);
    s.doc.finish().unwrap();
    s.apply_mask(Action::Repair);
    s.doc.finish().unwrap();
    assert_eq!(
        s.doc.project().tracks[0].spectral.edits[0].action,
        Action::Repair
    );
    s.doc.undo();
    assert_eq!(
        s.doc.project().tracks[0].spectral.edits[0].action,
        Action::Delete
    );
    s.remove_mask();
    s.doc.finish().unwrap();
    assert!(s.doc.project().tracks[0].spectral.edits.is_empty());
    s.doc.undo();
    assert_eq!(s.doc.project().tracks[0].spectral.edits.len(), 1);
    s.open_roll(s.doc.project().tracks[1].id);
    assert!(!s.spectrum.open);
    s.recall_band(1., 3., [Some(440.), None]);
    assert!(!s.spectrum.open);
}

#[test]
fn moving_wider_than_current_nyquist_is_bounded_and_valid() {
    let p = plane(true);
    let e = Edit {
        start: 0.,
        end: 2.,
        low_hz: 400.,
        high_hz: 96000.,
        fade_ms: 0.,
        feather_hz: 3.,
        brush: Default::default(),
        action: Action::Delete,
        enabled: true,
    };
    let a = pos2(p.axis.x(1.), p.y(2000.));
    let edit = Drag::new(p, a, Some(e)).value(p, a + vec2(1., 6.)).unwrap();
    assert!(edit.valid() && edit.high_hz <= 24000.);
}

#[test]
fn hit_testing_distinguishes_moving_bands_their_partials_and_empty_space() {
    use clip_timeline::Point;
    let p = plane(true);
    let mut e = Edit::stroke(&[Point::new(0., 320.), Point::new(1., 3200.)], 90., 24000.).unwrap();
    e.brush.partials = 2;
    let pick = |hz| p.hit(std::slice::from_ref(&e), pos2(p.axis.x(0.5), p.y(hz)));
    assert_eq!(pick(1760.), Some(0));
    assert_eq!(pick(3520.), Some(0));
    assert_eq!(pick(730.), None);
    assert_eq!(pick(2560.), None);
}
