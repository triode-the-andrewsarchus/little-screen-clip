use super::*;
use egui_kittest::{Harness, kittest::Queryable};

fn lab(size: [f32; 2]) -> Harness<'static, Drums> {
    Harness::builder()
        .with_size(size)
        .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
        .build_ui_state(
            |ui, d: &mut Drums| {
                ui.horizontal_wrapped(|ui| d.views(ui));
                if d.desk == Desk::Room {
                    d.room_view(ui, 440.);
                }
            },
            Drums::default(),
        )
}

#[test]
fn room_inspection_never_edits_the_kit_and_uses_all_of_the_available_height() {
    for [w, h] in [
        [1280., 800.],
        [1870., 1000.],
        [2470., 1300.],
        [3730., 1100.],
    ] {
        let mut ui = lab([w, h]);
        let saved = ui.state().kit;
        for label in [
            "Room",
            "Top",
            "Front",
            "Side",
            "Fit kit",
            "3D",
            "Paths",
            "Arrivals",
            "Modes",
            "Acoustics",
            "Placement",
        ] {
            ui.get_by_role_and_label(egui::Role::Button, label).click();
            ui.run_steps(3);
            assert!(saved == ui.state().kit, "{label} modified a saved setup");
        }
        assert!(ui.state().room.tab == Tab::Place);
        let end = ui.get_by_label("Arrivals").rect();
        assert!(
            end.top() > 0.56 * h && end.bottom() < h - 80.,
            "{w}×{h}: {end:?}"
        );
        let edge = ui.get_by_label("Modes").rect();
        assert!(
            edge.right() < w && edge.left() > 0.64 * w,
            "{w}×{h}: {edge:?}"
        );
    }
}

#[test]
fn room_microphones_can_be_unlinked_aimed_and_returned_to_the_bar() {
    let mut ui = lab([1890., 988.]);
    ui.get_by_label("Room").click();
    ui.run_steps(3);
    let original = ui.state().kit;
    ui.get_by_label("Independent").click();
    ui.run_steps(3);
    let initial = ui.state().kit.placement.room_stands.unwrap();
    let id = ui.state().play.selected;
    ui.get_by_label(&format!("Aim at {}", NAMES[id])).click();
    ui.run_steps(3);
    let g = Geometry::new(&ui.state().kit);
    assert!(g.room[0].cosine(g.instruments[id].anchor) > 0.99999);
    assert_eq!(ui.state().kit.placement.room_stands.unwrap()[1], initial[1]);
    ui.get_by_label("Stereo bar").click();
    ui.run_steps(3);
    assert!(ui.state().kit == original);
    ui.get_by_label("Craft").click();
    ui.run_steps(3);
    assert!(ui.state().desk == Desk::Cymbals);
}

#[test]
fn exploring_a_kick_mode_and_tuning_are_distinct_edits() {
    let mut ui = lab([1870., 1000.]);
    ui.state_mut().select(KICK);
    let saved = ui.state().kit;
    for label in ["Room", "Modes"] {
        ui.get_by_role_and_label(egui::Role::Button, label).click();
        ui.run_steps(3);
    }
    let pitch = saved.pieces[KICK].pitch(KICK);
    let bank = Arc::new(saved.space.spectrum());
    let s = Study::new(&saved, KICK, Destination::Room(0), false, bank);
    let m = s.nearest(pitch).unwrap();
    let nearest = format!(
        "Nearest mode  {:.1} Hz   ·   {:+.1} Hz",
        m.frequency,
        pitch - m.frequency
    );
    ui.get_by_label(&nearest).click();
    ui.run_steps(3);
    assert_eq!(ui.state().room.order, m.order);
    assert!(saved == ui.state().kit);
    ui.get_by_role_and_label(egui::Role::Button, "+").click();
    ui.run_steps(3);
    let changed = ui.state().kit;
    assert!(changed.pieces[KICK].pitch(KICK) > pitch);
    assert!(changed.space == saved.space && changed.placement == saved.placement);
    assert!(changed.valid());
}

#[test]
fn spot_spill_inspects_only_the_emitter_and_its_floor_image() {
    let mut k = Kit::default();
    for q in [Quality::Studio, Quality::Detailed] {
        k.space.treatment.quality = q;
        let s = Study::new(
            &k,
            SNARE,
            Destination::Close(4, false),
            true,
            Arc::default(),
        );
        assert!(!s.rear);
        assert_eq!(s.paths.len(), 2);
        assert_eq!(studio::key(&s.paths[1]), [Some(Wall::Floor), None]);
    }
    k.align = true;
    let s = Study::new(&k, SNARE, Destination::Overhead(0), false, Arc::default());
    assert!(s.direct.advance > 0.);
    for p in &s.paths {
        assert!((s.ms(p) - milliseconds(p.ray.distance - s.direct.advance)).abs() < 1e-4);
    }
}
