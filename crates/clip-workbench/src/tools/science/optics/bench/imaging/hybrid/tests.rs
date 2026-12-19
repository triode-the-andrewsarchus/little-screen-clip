use super::*;
use egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use std::time::{Duration, Instant};

fn resolve(ctx: &egui::Context, panel: &mut Panel, p: &Project) -> Arc<Report> {
    let start = Instant::now();
    while !panel
        .job
        .tick(ctx, panel.key(p, V::new(0., 10.), None), None)
    {
        assert!(start.elapsed() < Duration::from_secs(40));
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(panel.job.error.is_none(), "{:?}", panel.job.error);
    panel.job.result.clone().unwrap()
}

#[test]
fn sensor_edits_reuse_the_optical_report_and_virtual_focus_reuses_the_ray_family() {
    let ctx = egui::Context::default();
    let mut p = Project::default();
    let mut panel = Panel {
        side: 64,
        ..Default::default()
    };
    let first = resolve(&ctx, &mut panel, &p);
    let b = &first.bundle;
    assert_eq!(b.focus.len(), measure::FOCUS);
    assert!(b.fields.iter().all(Option::is_some));
    assert!(b.focus[8].strehl > 0.999);
    assert!(first.focus.peak.strehl > 0.999);
    assert!(first.focus.peak.offset_mm.iter().all(|v| v.abs() < 1e-8));
    assert!(b.focus[0].stats.rms_um > 0.1);
    p.imaging.camera.pitch = 4.;
    panel.page = Page::Transfer;
    let second = resolve(&ctx, &mut panel, &p);
    assert!(Arc::ptr_eq(&first.focus, &second.focus));
    for f in [0., 37., 65., 120.] {
        let z = second.focus.wave.transfer(f, 0., 0.004).unwrap();
        let y = second.focus.profile.at(f, 0.004)[0];
        assert!((z - y).norm() < 1e-8);
    }
    panel.z_mm = 0.004;
    let third = resolve(&ctx, &mut panel, &p);
    assert!(Arc::ptr_eq(&first.bundle, &third.bundle));
    assert!(third.focus.wave.strehl < 0.99);
    assert!(third.focus.peak.strehl + 1e-12 >= third.focus.wave.strehl);
    shift_plate(&mut p, panel.z_mm).unwrap();
    panel.z_mm = 0.;
    let fourth = resolve(&ctx, &mut panel, &p);
    assert!(!Arc::ptr_eq(&first.bundle, &fourth.bundle));
    assert!((fourth.focus.wave.strehl - third.focus.wave.strehl).abs() < 1e-8);
    let original = p.clone();
    assert!(shift_plate(&mut p, -151.).is_err());
    assert!(original == p);
}

#[test]
fn quality_pages_share_the_selected_focus_and_move_the_project_plate() {
    let mut h = Harness::builder()
        .with_size(vec2(950., 980.))
        .build_ui_state(
            |ui, (panel, p, save): &mut (Panel, Project, ToolExport)| {
                resolve(ui.ctx(), panel, p);
                panel.show(ui, p, V::new(0., 10.), 900., None, save);
            },
            (
                Panel {
                    side: 64,
                    z_mm: 0.003,
                    ..Default::default()
                },
                Project::default(),
                ToolExport::default(),
            ),
        );
    for page in [
        "Pupil & OPD",
        "Transfer",
        "Ray fans",
        "Field & focus",
        "Image comparison",
    ] {
        h.get_by_label(page).click();
        h.run_steps(2);
        assert!(h.state().0.job.result.as_ref().unwrap().display.page == h.state().0.page);
    }
    assert_eq!(
        h.state()
            .0
            .job
            .result
            .as_ref()
            .unwrap()
            .gallery
            .as_ref()
            .unwrap()
            .selected(2)
            .unwrap()
            .dimensions(),
        (96, 96)
    );
    h.get_by_label("Move plate here").click();
    h.run_steps(2);
    assert!((h.state().1.scene[2].pos.x - 300.003).abs() < 1e-9);
    assert_eq!(h.state().0.z_mm, 0.);
}

#[test]
fn oversized_comparison_can_refocus_without_losing_the_pupil_or_moving_the_plate() {
    let mut h = Harness::builder()
        .with_size(vec2(1024., 750.))
        .build_ui_state(
            |ui, (panel, p, save): &mut (Panel, Project, ToolExport)| {
                resolve(ui.ctx(), panel, p);
                panel.show(ui, p, V::new(0., 10.), 700., None, save);
            },
            (
                Panel {
                    side: 64,
                    z_mm: 5.,
                    page: Page::Images,
                    ..Default::default()
                },
                Project::default(),
                ToolExport::default(),
            ),
        );
    h.run_steps(2);
    let old = h.state().0.job.result.clone().unwrap();
    assert!(old.gallery.is_err());
    h.get_by_label("Min RMS focus").click();
    h.run_steps(3);
    let new = h.state().0.job.result.as_ref().unwrap();
    assert!(Arc::ptr_eq(&old.bundle, &new.bundle));
    assert!(new.gallery.is_ok());
    assert!(new.focus.z_mm.abs() < 1e-9);
    assert!(new.focus.profile.stats.rms_um < 1e-8);
    assert_eq!(h.state().1.scene[2].pos.x, 300.);
}
