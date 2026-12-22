use super::*;

#[test]
fn opening_cymbal_design_and_inspecting_either_hat_keeps_saved_data_intact() {
    let ctx = egui::Context::default();
    let mut drums = Drums::default();
    let base = drums.library.snapshot(drums.kit);
    let show = |d: &mut Drums| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1810., 900.))),
                ..Default::default()
            },
            |ui| d.cymbal_design(ui),
        );
        out.textures_delta.clear();
    };
    drums.design_metal(SNARE);
    assert_eq!(drums.designer.slot, CRASH);
    show(&mut drums);
    drums.design_metal(HAT);
    for bottom in [true, false] {
        drums.designer.switch(HAT, bottom);
        show(&mut drums);
    }
    assert!(drums.library.snapshot(drums.kit) == base);
    let mut plate = Design::from_piece(drums.kit.pieces[HAT]);
    plate.top = mw::Template::Vintage.face();
    plate.bottom = Some(mw::Template::Wave.face());
    Arc::make_mut(&mut drums.library.designs).insert(HAT, plate);
    let hand = drums.library.snapshot(drums.kit);
    for bottom in [false, true] {
        drums.designer.switch(HAT, bottom);
        for page in [Page::Modes, Page::Holes, Page::Finish] {
            drums.designer.page = page;
            show(&mut drums);
            assert!(drums.library.snapshot(drums.kit) == hand);
        }
    }
}

#[test]
fn successive_additions_find_whole_rings_and_stay_valid() {
    let mut e = Editor::default();
    let mut f = Face::default();
    let mut s = f.resolve(220.);
    for layout in [mw::Layout::Ring, mw::Layout::Ring, mw::Layout::Rosette] {
        e.add_layer(&mut f, &s, layout);
        s = f.resolve(220.);
        assert_eq!(s.rejected, 0);
        assert_eq!(
            s.cuts.len(),
            f.patterns.iter().map(|p| p.count as usize).sum::<usize>()
        );
    }
}

#[test]
fn craft_view_modes_render_cleanly_and_keep_calibrated_state() {
    let ctx = egui::Context::default();
    let mut drums = Drums::default();
    drums.design_metal(HAT);
    for view in [CraftView::Metal, CraftView::DualModes, CraftView::Motion3D] {
        drums.designer.view = view;
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1500., 860.))),
                ..Default::default()
            },
            |ui| drums.cymbal_design(ui),
        );
        out.textures_delta.clear();
    }
    assert!(drums.library.designs.get(&HAT).is_none_or(|d| !d.enabled));
}
