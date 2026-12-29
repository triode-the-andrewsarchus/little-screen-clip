use super::*;
use metalwork::{Design, Template};

#[test]
fn edits_coalesce_and_only_the_latest_live_request_can_replace_the_audible_blank() {
    let mut builder = Builder::default();
    let ctx = egui::Context::default();
    let mut kit = Kit::default();
    let d = Design::from_piece(kit.pieces[CRASH]);
    let mut designs = BTreeMap::from([(CRASH, d)]);
    let advance = |b: &mut Builder, k: &Kit, designs: &_, time| {
        clip_ui::test_support::run_ui(
            &ctx,
            egui::RawInput {
                time: Some(time),
                ..Default::default()
            },
            |ui| b.update(ui.ctx(), k, designs, CRASH, false),
        );
    };
    advance(&mut builder, &kit, &designs, 0.);
    assert!(builder.pending(CRASH) && builder.job.is_none());
    advance(&mut builder, &kit, &designs, 0.25);
    assert!(builder.job.is_some());
    designs.get_mut(&CRASH).unwrap().top = Template::Eight.face();
    advance(&mut builder, &kit, &designs, 0.27);
    assert!(builder.job.is_none() && builder.pending(CRASH));
    let start = std::time::Instant::now();
    while builder.pending(CRASH) {
        let elapsed = start.elapsed().as_secs_f64();
        assert!(elapsed < 90.);
        advance(&mut builder, &kit, &designs, 0.55 + elapsed);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(builder.error(CRASH), None);
    let plate = builder.plates.get(CRASH).unwrap().clone();
    assert_eq!(plate.top.sheet.cuts.len(), 8);
    let mut time = 1. + start.elapsed().as_secs_f64();
    let mut step = |b: &mut Builder, k: &Kit, d: &BTreeMap<usize, Design>| {
        time += 0.02;
        advance(b, k, d, time);
    };
    let mut next = designs.clone();
    next.get_mut(&CRASH).unwrap().top = Template::Staggered.face();
    step(&mut builder, &kit, &next);
    assert!(builder.pending(CRASH));
    assert_eq!(builder.plates.serial(CRASH), plate.serial);
    step(&mut builder, &kit, &BTreeMap::new());
    assert_eq!(builder.plates.serial(CRASH), 0);
    kit.pieces[CRASH].azimuth += 10.;
    step(&mut builder, &kit, &designs);
    assert!(Arc::ptr_eq(builder.plates.get(CRASH).unwrap(), &plate));
    assert!(!builder.pending(CRASH) && builder.job.is_none());
    kit.pieces[CRASH].thickness += 0.1;
    step(&mut builder, &kit, &designs);
    assert!(builder.pending(CRASH));
}

#[test]
fn previewing_a_shape_never_installs_it_until_selected_and_switching_back_reuses_it() {
    let mut builder = Builder::default();
    let ctx = egui::Context::default();
    let kit = Kit::default();
    let start = std::time::Instant::now();
    let step = |b: &mut Builder, designs: &_| {
        clip_ui::test_support::run_ui(
            &ctx,
            egui::RawInput {
                time: Some(start.elapsed().as_secs_f64()),
                ..Default::default()
            },
            |ui| b.update(ui.ctx(), &kit, designs, CRASH, true),
        );
    };
    let mut drafts = BTreeMap::new();
    loop {
        step(&mut builder, &drafts);
        assert!(builder.plates.get(CRASH).is_none());
        if !builder.pending(CRASH) {
            break;
        }
        assert!(start.elapsed().as_secs_f64() < 90.);
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    let p = kit.pieces[CRASH];
    let mut d = Design::preview(CRASH, p);
    let plate = builder.lookup(CRASH, p, &d).unwrap().clone();
    for enabled in [true, false, true] {
        d.enabled = enabled;
        drafts.insert(CRASH, d.clone());
        step(&mut builder, &drafts);
        assert!(!builder.pending(CRASH));
        assert_eq!(
            builder.plates.serial(CRASH),
            if enabled { plate.serial } else { 0 }
        );
    }
}
