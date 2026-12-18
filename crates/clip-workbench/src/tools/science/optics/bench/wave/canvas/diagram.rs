//! Compact axial schematic. Each gap gets the same space on screen, with
//! actual distances printed below. The stop uses a calibrated transverse scale.
use super::*;

pub(super) fn draw(ui: &mut Ui, s: &mut Settings) {
    if ui.available_width() < 220. {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 86.), Sense::hover());
    let p = ui.painter_at(rect);
    let y = rect.center().y;
    let ink = ui.visuals().text_color();
    let weak = ui.visuals().weak_text_color();
    let step = (rect.width() - 60.) / 4.;
    let x = |i: usize| rect.left() + 30. + step * i as f32;
    let beam = |i: usize, h: f32| pos2(x(i), y + h);
    p.rect_filled(rect, 5., ui.visuals().faint_bg_color);
    p.hline(x(0)..=x(4), y, (1., weak.gamma_multiply(0.36)));
    for sign in [-1., 1.] {
        let ray = [-13., -19. * sign, 0., 19. * sign, 13.];
        let vertices = ray
            .into_iter()
            .enumerate()
            .map(|(i, h)| beam(i, h))
            .collect();
        p.add(egui::Shape::line(vertices, (1., GOLD.gamma_multiply(0.72))));
    }
    for (i, label) in ["Object", "Lens 1", "Mask", "Lens 2", "Image"]
        .into_iter()
        .enumerate()
    {
        p.text(
            beam(i, -34.),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.),
            ink,
        );
        if i == 2 {
            continue;
        }
        let height = if i % 2 == 1 { 22. } else { 14. };
        let a = beam(i, -height);
        let b = beam(i, height);
        if i % 2 == 1 {
            p.add(egui::Shape::convex_polygon(
                vec![a, beam(i, 0.) + Vec2::X * 4., b, beam(i, 0.) - Vec2::X * 4.],
                AQUA.gamma_multiply(0.5),
                (1., AQUA),
            ));
        } else {
            p.line_segment([a, b], (2., ink));
            let point = if i == 0 { a } else { b };
            p.circle_filled(point, 3., GOLD);
        }
    }
    for i in 0..4 {
        let l = s.relay.lenses[i / 2];
        let distance = l.focal_mm
            + if s.relay.model == Model::Ideal {
                0.
            } else {
                l.offsets_mm[i % 2]
            };
        let text = if step > 91. {
            format!("{distance:.2} mm")
        } else {
            format!("{distance:.1}")
        };
        p.text(
            pos2(x(i) + 0.5 * step, y + 32.),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(11.),
            weak,
        );
    }
    let pitch = 550e-6 * s.relay.lenses[0].focal_mm / s.width_mm;
    let mm = (pitch * 40.).clamp(0.001, 1e4);
    let m = &mut s.mask;
    let pos = |h: f64| beam(2, 22. * (h / mm).clamp(-1., 1.) as f32);
    if !matches!(
        m.preset,
        Preset::LowPass
            | Preset::Clear
            | Preset::HighPass
            | Preset::DarkField
            | Preset::PhaseContrast
    ) {
        p.line_segment([beam(2, -21.), beam(2, 21.)], (3., GOLD));
        return;
    }
    let center = m.center_mm[1];
    let lower = pos(center + m.radius_mm);
    let upper = pos(center - m.radius_mm);
    let stroke = (3., ink);
    if matches!(
        m.preset,
        Preset::HighPass | Preset::DarkField | Preset::PhaseContrast
    ) {
        p.line_segment([upper, lower], stroke);
    } else if m.preset == Preset::LowPass {
        p.line_segment([beam(2, -22.), upper], stroke);
        p.line_segment([lower, beam(2, 22.)], stroke);
    }
    for (i, loc) in [lower, upper, pos(center)].into_iter().enumerate() {
        let cursor = if i == 2 {
            egui::CursorIcon::Grab
        } else {
            egui::CursorIcon::ResizeVertical
        };
        let id = ui.scope_id().with(("diaphragm", i));
        let loc = if i == 2 { loc - vec2(10., 0.) } else { loc };
        let hit = ui
            .interact(
                Rect::from_center_size(loc, vec2(12., 12.)),
                id,
                Sense::drag(),
            )
            .on_hover_cursor(cursor)
            .on_hover_text(if i == 2 {
                format!("Shift vertically · {center:.4} mm")
            } else {
                format!("Set radius · {:.4} mm · drag to insert a stop", m.radius_mm)
            });
        let color = if hit.hovered() || hit.dragged() {
            Color32::WHITE
        } else if i == 2 {
            AQUA
        } else {
            GOLD
        };
        p.circle_filled(loc, 3.8, color);
        if hit.dragged() {
            if m.preset == Preset::Clear {
                m.preset = Preset::LowPass;
            }
            let delta = hit.drag_delta().y as f64 * mm / 22.;
            if i == 2 {
                m.center_mm[1] = (center + delta).clamp(-1e4, 1e4);
            } else {
                m.radius_mm = (m.radius_mm + if i == 0 { delta } else { -delta }).clamp(1e-7, 1e4);
            }
        }
    }
}
