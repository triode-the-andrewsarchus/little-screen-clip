use super::*;
#[test]
fn reusable_mask_keeps_physical_geometry_and_enforces_scope() {
    let mut m = Mask {
        preset: Preset::Notch,
        center_mm: [1.25, 0.55],
        ..Default::default()
    };
    m.strokes.push(Stroke {
        points: vec![[0., 0.], [0.2, 0.4]],
        phase_deg: 130.,
        ..Default::default()
    });
    let bytes = Document::new(m.clone(), None).encode().unwrap();
    assert_eq!(Document::read(&bytes).unwrap().mask, m);
    assert!(Document::read(br#"{"version":3,"mask":{}}"#).is_err());
    assert!(Document::read(br#"{"version":1,"mask":{"radius_mm":-0.8}}"#).is_err());
}

#[test]
fn drawing_roundtrip_keeps_axes_without_importing_the_original_source_or_analyzer() {
    use clip_optics::relay::polarized::Orientation;
    let mut source = Settings::default();
    source.polarized.jones = true;
    source.polarized.launch.angle_deg = 13.;
    source.polarized.analyze = true;
    source.polarized.pupil.delay_nm = 260.;
    source.polarized.pupil.pattern.orientation = Orientation::Drawing;
    source.mask.strokes.push(Stroke {
        points: vec![[0.3, 0.2]],
        ..Default::default()
    });
    let bytes = source.document().encode().unwrap();
    let mut lab = Lab::default();
    for input in [Input::Chart, Input::StokesEmitter] {
        let mut dest = Settings {
            input,
            ..Default::default()
        };
        lab.install_mask(
            &mut dest,
            Filter::read(&egui::Context::default(), &bytes, &false.into()).unwrap(),
        );
        assert_eq!(dest.document(), source.document());
        assert_eq!(dest.input, input);
        assert!(!dest.polarized.analyze);
        assert_eq!(dest.polarized.launch.angle_deg, 0.);
        assert_eq!(lab.editor.pen.ink, clip_optics::mask::paint::Ink::Phase);
    }
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    json["version"] = 1.into();
    assert!(Document::read(&serde_json::to_vec(&json).unwrap()).is_err());
    json["version"] = 2.into();
    json["pupil"]["pattern"]["order"] = 87.into();
    assert!(Document::read(&serde_json::to_vec(&json).unwrap()).is_err());
    assert!(Document::read(br#"{"version":2,"mask":{}}"#).is_err());
}

fn masked(ctx: &Context, s: &mut Settings, lab: &mut Lab, offset: u8) {
    use clip_optics::mask::plate::Plate;
    let src = RgbaImage::from_fn(17, 11, |x, y| {
        image::Rgba([(13 * x) as u8, offset, (17 * y) as u8, (11 * x + y) as u8])
    });
    s.samples = 64;
    s.padding = 1;
    s.image_mask = ImageMask::Delay;
    s.image_delay_nm = 460.;
    s.image_plate = Some(Plate {
        angle_deg: 21.,
        span_mm: 1.5,
        center_mm: [0.1, -0.08],
        clear_outside: false,
    });
    lab.plate_history
        .install(s, &mut lab.mask_input, ImageArtwork::new(ctx, src));
}

fn picture(ctx: &Context, s: &Settings, lab: &Lab, nm: f64) -> Vec<f64> {
    let assets = Assets {
        mask: lab.plate_pixels(s),
        ..Default::default()
    };
    let input =
        super::super::process::render(ctx, s, &assets, nm, Default::default(), &false.into())
            .unwrap();
    input.detected
}

#[test]
fn reopened_mask_restores_rgba_samples_placement_and_the_chromatic_detector_image() {
    let ctx = Context::default();
    let mut s = Settings::default();
    let mut lab = Lab::default();
    masked(&ctx, &mut s, &mut lab, 224);
    let before = [470., 635.].map(|nm| picture(&ctx, &s, &lab, nm));
    let archive = lab.filter(&s).unwrap().encode().unwrap();
    let original = lab.mask_input.art.as_ref().unwrap().full.clone();
    masked(&ctx, &mut s, &mut lab, 0);
    assert_ne!(picture(&ctx, &s, &lab, 470.), before[0]);
    s.image_plate = None;
    s.image_mask = ImageMask::Phase;
    let filter = Filter::read(&ctx, &archive, &false.into()).unwrap();
    lab.install_mask(&mut s, filter);
    assert_eq!(lab.mask_input.art.as_ref().unwrap().full, original);
    assert_eq!(lab.filter(&s).unwrap().encode().unwrap(), archive);
    assert_eq!(before, [470., 635.].map(|nm| picture(&ctx, &s, &lab, nm)));
}

#[test]
fn loading_a_legacy_drawing_clears_unrelated_image_and_polarization_layers() {
    let ctx = Context::default();
    let mut s = Settings::default();
    let mut lab = Lab::default();
    masked(&ctx, &mut s, &mut lab, 200);
    s.polarized.jones = true;
    s.polarized.pupil.delay_nm = 18.;
    let bytes = Document::new(Mask::default(), None).encode().unwrap();
    lab.install_mask(&mut s, Filter::read(&ctx, &bytes, &false.into()).unwrap());
    assert_eq!(s.image_mask, ImageMask::Off);
    assert!(s.image_revision.is_none());
    assert!(lab.mask_input.art.is_none());
    assert!(s.polarized.jones);
    assert_eq!(s.polarized.pupil, Default::default());
}

#[test]
fn plate_pixels_follow_remember_recall_undo_and_redo_without_entering_layout_json() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h =
        Harness::builder()
            .with_size(egui::vec2(550., 210.))
            .build_ui_state(
                |ui,
                 (lab, s, undo, init): &mut (
                    Lab,
                    Settings,
                    egui::util::undoer::Undoer<Settings>,
                    bool,
                )| {
                    if !*init {
                        masked(ui.ctx(), s, lab, 221);
                        undo.add_undo(s);
                        *init = true;
                    }
                    crate::tools::history(ui, undo, s);
                    lab.sync_image_plate(ui, s);
                    lab.mask_presets(ui, s);
                },
                (
                    Lab::default(),
                    Settings::default(),
                    Default::default(),
                    false,
                ),
            );
    let revision = h.state().1.image_revision;
    assert!(revision.is_some());
    assert!(
        !serde_json::to_string(&h.state().1)
            .unwrap()
            .contains("image_revision")
    );
    for (action, active) in [
        ("Remember", true),
        ("Clear plane", false),
        ("Undo", true),
        ("Redo", false),
        ("Recall", true),
    ] {
        h.get_by_label(action).click();
        h.run_steps(4);
        let (lab, s, _, _) = h.state();
        assert_eq!(
            s.image_revision,
            if active { revision } else { None },
            "{action}"
        );
        assert_eq!(
            lab.mask_input.art.as_ref().map(|a| a.original.id()),
            s.image_revision
        );
    }
}

#[test]
fn an_evicted_image_requests_the_original_and_never_substitutes_the_current_picture() {
    let ctx = Context::default();
    let (mut s, mut lab) = (Settings::default(), Lab::default());
    masked(&ctx, &mut s, &mut lab, 27);
    let old = s.clone();
    for k in 0..18 {
        masked(&ctx, &mut s, &mut lab, k);
    }
    let recent = s;
    let mut s = old;
    assert!(lab.plate_pixels(&s).is_none());
    lab.restore_plate(&mut s);
    assert!(lab.mask_input.art.is_none());
    assert!(lab.mask_import.error.is_some());
    assert!(lab.filter(&s).is_none());
    s = recent;
    lab.restore_plate(&mut s);
    assert_eq!(lab.plate_pixels(&s).unwrap().1[(2, 4)][1], 17);
}
