use super::super::super::{
    capture::{Native, solve::Pixel},
    wave::Input,
};
use super::*;
use clip_optics::{
    C,
    archive::Origin,
    field::{Field, Grid, jones::Jones},
    lightfield::{Array, Frame, Stack},
    mask::plate::ImageMask,
};
use std::time::{Duration, Instant};

fn photo(ctx: &Context, red: u8) -> ImageArtwork {
    ImageArtwork::new(
        ctx,
        RgbaImage::from_fn(11, 7, |x, y| image::Rgba([red, x as u8, y as u8, 231])),
    )
}

fn encoded(s: &Snapshot) -> Vec<u8> {
    let mut result = Vec::new();
    s.write(&mut result, &false.into()).unwrap();
    result
}

fn decode(ctx: &Context, mut bytes: &[u8]) -> Result<Snapshot, String> {
    let length = bytes.len() as u64;
    Snapshot::read(ctx, &mut bytes, length, &false.into())
}

fn roles(s: &Snapshot) -> Vec<Role> {
    let bytes = encoded(s);
    bundle::inspect(&mut bytes.as_slice(), bytes.len() as u64)
        .unwrap()
        .iter()
        .map(|v| v.role)
        .collect()
}

#[test]
fn active_view_omits_unrelated_photos_until_explicitly_included() {
    let ctx = Context::default();
    let mut p = Photo::default();
    p.input.install(photo(&ctx, 91));
    let mut b = Bench::default();
    b.author.relief.install(photo(&ctx, 86));
    b.author.groups.install(photo(&ctx, 22));
    b.project.wave.active = true;
    let selected =
        |b: &Bench, both, author| Snapshot::selected(b, &p, Scope { both, author }).unwrap();
    assert_eq!(roles(&selected(&b, false, false)), [Role::Layout]);
    assert_eq!(
        roles(&selected(&b, true, false)),
        [Role::Layout, Role::Photo]
    );
    assert_eq!(
        roles(&selected(&b, false, true)),
        [Role::Layout, Role::Photo, Role::Relief, Role::Materials]
    );
    b.project.wave.input = Input::Emitter;
    let shared = selected(&b, true, false);
    assert_eq!(roles(&shared), [Role::Preview, Role::Layout, Role::Photo]);
    let saved = decode(&ctx, &encoded(&shared)).unwrap();
    assert_eq!(saved.inputs.photo.unwrap().full[(8, 4)].0, [91, 8, 4, 231]);
    assert!(Snapshot::selected(&b, &Photo::default(), Scope::default()).is_err());
}

#[test]
fn opening_complex_project_rebinds_original_mask_and_reversibly_swaps_histories() {
    let ctx = Context::default();
    let mut b = Bench::default();
    let mut p = Photo::default();
    let g = Grid::new(64, 0.004, 550.).unwrap();
    let field = Jones::new(
        Field::generate(g, C::new),
        Field::generate(g, |x, y| C::from_polar(1., 3. * x - 4. * y)),
    )
    .unwrap();
    let s = &mut b.project.wave;
    s.active = true;
    s.input = Input::Complex;
    s.samples = 64;
    s.padding = 1;
    s.width_mm = g.span_mm();
    s.image_mask = ImageMask::Phase;
    let images = Attachments {
        field: Some(Arc::new(field.clone())),
        mask: Some(photo(&ctx, 177)),
        ..Default::default()
    };
    b.wave.restore_attachments(s, images);
    let source = Snapshot::selected(&b, &p, Scope::default()).unwrap();
    assert_eq!(roles(&source), [Role::Layout, Role::Field, Role::Mask]);
    let decoded = decode(&ctx, &encoded(&source)).unwrap();
    let mut other = Bench::default();
    p.input.install(photo(&ctx, 17));
    let prior = other.project.clone();
    other.undo.add_undo(&prior);
    other.project.nm = 638.;
    Workspace {
        snapshot: decoded,
        name: Some("Plate".into()),
        undo: Default::default(),
    }
    .swap(&mut other, &mut p);
    assert!(p.input.art.is_none());
    let later = Snapshot::selected(&other, &p, Scope::default()).unwrap();
    assert_eq!(
        later.inputs.wave.mask.as_ref().unwrap().full[(0, 0)][0],
        177
    );
    assert_eq!(
        later.inputs.wave.field.unwrap().components()[1].samples(),
        field.components()[1].samples()
    );
    assert_eq!(other.files.export_filename(), "Plate.json");
    other
        .files
        .previous
        .take()
        .unwrap()
        .swap(&mut other, &mut p);
    assert_eq!(p.input.art.as_ref().unwrap().full[(0, 0)][0], 17);
    assert_eq!(other.project.nm, 638.);
    assert!(other.undo.undo(&other.project) == Some(&prior));
    other
        .files
        .previous
        .take()
        .unwrap()
        .swap(&mut other, &mut p);
    assert_eq!(
        encoded(&Snapshot::selected(&other, &p, Scope::default()).unwrap()),
        encoded(&source)
    );
}

fn spin(b: &mut Bench, ctx: &Context, p: &mut Photo) {
    let limit = Instant::now() + Duration::from_secs(8);
    while b.files.pending.is_some() {
        b.poll(ctx, p);
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn guarded_open_rejects_corruption_then_preserves_edits_during_an_in_flight_load() {
    let ctx = Context::default();
    let mut p = Photo::default();
    let mut b = Bench::default();
    p.input.install(photo(&ctx, 10));
    let data = encoded(&Snapshot::selected(&b, &p, Scope::default()).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lens.LSCBENCH");
    std::fs::write(&path, &data).unwrap();
    p.input.install(photo(&ctx, 40));
    b.open(&ctx, &p, Some(path.clone()));
    p.input.install(photo(&ctx, 70));
    spin(&mut b, &ctx, &mut p);
    assert_eq!(p.input.art.as_ref().unwrap().full[(0, 0)][0], 70);
    b.files
        .pending_replace
        .take()
        .unwrap()
        .apply(&mut b, &mut p);
    assert_eq!(p.input.art.as_ref().unwrap().full[(0, 0)][0], 10);
    let mut altered = data;
    let pos = altered.len() - 37;
    altered[pos] ^= 1;
    std::fs::write(&path, &altered).unwrap();
    b.open(&ctx, &p, Some(path));
    spin(&mut b, &ctx, &mut p);
    assert!(b.files.error.as_ref().unwrap().contains("checksum"));
    assert_eq!(p.input.art.as_ref().unwrap().full[(0, 0)][0], 10);
}

#[test]
fn geometric_and_wave_photographs_retain_separate_native_transfers() {
    let ctx = Context::default();
    let mut b = Bench::default();
    let a = Native::Word(image::ImageBuffer::from_pixel(
        5,
        7,
        image::Rgb([31415, 55117, 305]),
    ));
    let mut original = Original::prepare(&ctx, Shot::from_project(&ctx, a, &false.into()).unwrap());
    original.exposure.linear = true;
    b.capture.active = Some(Active::Original(original));
    let photo = Native::Float(Arc::new(image::Rgb32FImage::from_pixel(
        20,
        30,
        image::Rgb([1.75, 2.5, 0.128]),
    )));
    let shot = Shot::from_project(&ctx, photo, &false.into()).unwrap();
    b.wave.receive_picture(
        &mut b.project,
        Exposure { shot, linear: true },
        2.2,
        &[610., 550., 450.],
    );
    let selected = Snapshot::selected(
        &b,
        &Photo::default(),
        Scope {
            both: true,
            author: false,
        },
    )
    .unwrap();
    assert_eq!(
        roles(&selected),
        [Role::Preview, Role::Layout, Role::Camera, Role::WavePhoto]
    );
    let round = decode(&ctx, &encoded(&selected)).unwrap().inputs;
    let Some(Active::Original(original)) = round.camera else {
        panic!()
    };
    assert!(original.exposure.linear);
    let Native::Word(exposure) = &original.exposure.shot.native else {
        panic!()
    };
    assert_eq!(exposure[(4, 6)].0, [31415, 55117, 305]);
    let v = round.wave.original.unwrap();
    assert!(v.linear);
    let Native::Float(native) = &v.shot.native else {
        panic!()
    };
    assert_eq!(native[(11, 27)].0, [1.75, 2.5, 0.128]);
}

#[test]
fn angular_radiance_and_detector_stokes_remain_distinct() {
    let ctx = Context::default();
    let mut b = Bench::default();
    let size = [8, 6];
    let mut map = Map::new(
        size,
        vec![
            Pixel {
                i: [1.3; 3],
                v: [0.25; 3],
                ..Default::default()
            };
            48
        ],
        Origin::MeasuredFull,
    );
    map.pitch_mm = Some(0.0032);
    let mut img = ResultImage::from_map(&ctx, map, None);
    let mut detector = Map::new(
        size,
        vec![
            Pixel {
                i: [0.83; 3],
                v: [-0.54; 3],
                ..Default::default()
            };
            48
        ],
        Origin::Generated,
    );
    detector.simulation = Some(archive::Simulation {
        source: Some(Origin::MeasuredFull),
        rgb: true,
        wavelengths_nm: [655., 550., 435.],
    });
    let views = (0..3)
        .map(|k| Arc::new(Frame::rgb(size, &false.into(), |i| [k as f32, i as f32, 1.]).unwrap()))
        .collect();
    let array = Array {
        count: [3, 1],
        ..Default::default()
    };
    img.angular = Some(Arc::new(Stack::new(array, 0.0032, views).unwrap()));
    b.capture.active = Some(Active::Map(img));
    let s = &mut b.project.wave;
    s.active = true;
    s.input = Input::StokesEmitter;
    b.wave.restore_attachments(
        s,
        Attachments {
            detector: Some(ResultImage::from_map(&ctx, detector, None)),
            ..Default::default()
        },
    );
    let snapshot = |both| {
        Snapshot::selected(
            &b,
            &Photo::default(),
            Scope {
                both,
                author: false,
            },
        )
        .unwrap()
    };
    assert_eq!(
        roles(&snapshot(false)),
        [Role::Preview, Role::Layout, Role::Detector]
    );
    let both = snapshot(true);
    assert_eq!(
        roles(&both),
        [
            Role::Preview,
            Role::Layout,
            Role::Camera,
            Role::Angles,
            Role::Detector
        ]
    );
    let loaded = decode(&ctx, &encoded(&both)).unwrap().inputs;
    let detector = loaded.wave.detector.unwrap();
    assert_eq!(
        detector.map.simulation.unwrap().source,
        Some(Origin::MeasuredFull)
    );
    assert_eq!(detector.map.pixels[4].v, [-0.54; 3]);
    let Some(Active::Map(img)) = loaded.camera else {
        panic!()
    };
    assert_eq!(img.map.pixels[4].v, [0.25; 3]);
    let angular = img.angular.unwrap();
    assert_eq!(angular.pitch_mm(), 0.0032);
    assert_eq!(angular.frames()[2].at(10)[0], [2., 10., 1.]);
}

#[test]
fn portable_photo_depth_stays_with_its_reference_and_retains_floats() {
    let ctx = Context::default();
    let mut b = Bench::default();
    let mut p = Photo::default();
    p.input.install(photo(&ctx, 44));
    let source = b.capture.photo(&p).unwrap().original.id();
    let field = Arc::new(
        clip_optics::depth::Map::new(
            [2, 2],
            clip_optics::depth::Units::Meters,
            vec![[1.251, 0.8234], [1.252, 0.7888], [2.1, 0.], [0., 0.]],
        )
        .unwrap(),
    );
    b.depth_capture.bind(
        source,
        Attachment {
            reference_size: [11, 7],
            field: field.clone(),
        },
    );
    b.project.imaging.depth = true;
    let snapshot = Snapshot::selected(&b, &p, Scope::default()).unwrap();
    assert!(roles(&snapshot).contains(&Role::PhotoDepth));
    let reopened = decode(&ctx, &encoded(&snapshot)).unwrap();
    b.capture.bracket.open = true;
    reopened.inputs.install(&mut b, &mut p);
    assert!(!b.capture.is_editing());
    let new_source = b.capture.photo(&p).unwrap().original.id();
    assert_ne!(new_source, source);
    let saved = b.depth_capture.attachment(new_source).unwrap();
    assert_eq!(saved.field.pixels(), field.pixels());
    assert_eq!(saved.field.units(), clip_optics::depth::Units::Meters);
    assert!(b.depth_capture.attachment(source).is_none());
    p.input.install(photo(&ctx, 77));
    let following = Snapshot::selected(&b, &p, Scope::default()).unwrap();
    assert!(!roles(&following).contains(&Role::PhotoDepth));
}
