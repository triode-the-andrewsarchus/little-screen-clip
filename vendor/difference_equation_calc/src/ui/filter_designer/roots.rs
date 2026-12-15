use super::*;

#[derive(Clone, Copy, Debug)]
pub struct RootDrag {
    stage: usize,
    pole: bool,
    root: Complex,
    partner: Complex,
}

impl RootDrag {
    fn apply(self, c: &mut BiquadCoeffs, mut z: Complex, limit: f64, snap: f64) {
        let scale = (z.mag() / limit).max(1.);
        z.re /= scale;
        z.im /= scale;
        // When a conjugate pair reaches the real axis it becomes a repeated
        // root. Grab again to split it into two independent real roots.
        let (sum, product) = if z.im.abs() <= snap {
            let other = if self.partner.im.abs() < 1e-8 {
                self.partner.re
            } else {
                z.re
            };
            (z.re + other, z.re * other)
        } else {
            (2. * z.re, z.re * z.re + z.im * z.im)
        };
        if self.pole {
            (c.a1, c.a2) = (-sum, product);
        } else {
            (c.b1, c.b2) = (-sum * c.b0, product * c.b0);
        }
    }
}

pub(super) fn controls(ui: &mut Ui, s: &mut FilterDesignerState) -> bool {
    let count = s.pole_count / 2;
    s.selected_stage = s.selected_stage.min(count - 1);
    if count > 1 {
        ui.horizontal(|ui| {
            ui.label("Stage");
            for i in 0..count {
                ui.selectable_value(&mut s.selected_stage, i, (i + 1).to_string());
            }
        });
    }
    ui.weak("Drag a × or ○ on the Z-plane. Drop on the real axis to split a pair.");
    if s.manual.is_some() {
        ui.weak("Custom roots · changing tuning restores the preset.");
        if ui.button("Reset roots").clicked() {
            s.manual = None;
            return true;
        }
    }
    false
}

// Coincident roots use the stage selected in the controls.
fn nearest_root(
    origin: Pos2,
    selected_stage: usize,
    poles: &[(Complex, Complex)],
    stages: Option<&[BiquadCoeffs]>,
    to_screen: impl Fn(Complex) -> Pos2,
) -> Option<RootDrag> {
    let mut nearest = None;
    let mut best = 14.;
    for (stage, &pair) in poles.iter().enumerate() {
        let mut consider = |pole, (a, b)| {
            for (root, partner) in [(a, b), (b, a)] {
                let d = to_screen(root).distance(origin);
                if d < best || (d == best && stage == selected_stage) {
                    best = d;
                    nearest = Some(RootDrag {
                        stage,
                        pole,
                        root,
                        partner,
                    });
                }
            }
        };
        consider(true, pair);
        if let Some(stages) = stages {
            consider(false, stages[stage].zeros());
        }
    }
    nearest
}
pub(super) fn interact(
    s: &mut FilterDesignerState,
    cascade: &CascadeFilter,
    poles: &[(Complex, Complex)],
    response: &egui::Response,
    to_screen: impl Fn(Complex) -> Pos2,
    from_screen: impl Fn(Pos2) -> Complex,
    r: f32,
) -> bool {
    let editable = s.engine == FilterEngine::BiquadDirectForm2;
    let pointer = response.hover_pos().or(response.interact_pointer_pos());
    if !response.dragged() {
        s.drag = None;
    }
    let Some(pos) = pointer else { return false };
    let origin = if response.drag_started() {
        response
            .ctx
            .input(|i| i.pointer.press_origin())
            .unwrap_or(pos)
    } else {
        pos
    };
    let nearest = nearest_root(
        origin,
        s.selected_stage,
        poles,
        editable.then_some(&cascade.stages),
        to_screen,
    );
    if let Some(hit) = nearest {
        let kind = if hit.pole { "Pole" } else { "Zero" };
        response.clone().on_hover_text(format!(
            "{kind} · stage {}\n{:.4} {:+.4}j   |z| = {:.5}",
            hit.stage + 1,
            hit.root.re,
            hit.root.im,
            hit.root.mag()
        ));
        if editable && response.drag_started() {
            s.drag = Some(hit);
            s.selected_stage = hit.stage;
        }
    }
    let Some(hit) = s.drag else { return false };
    let limit = if hit.pole && !s.allow_self_oscillation {
        0.9999
    } else {
        1.2
    };
    let stages = s.manual.get_or_insert_with(|| cascade.stages.clone());
    hit.apply(
        &mut stages[hit.stage],
        from_screen(pos),
        limit,
        4. / r as f64,
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roots_edit_the_live_document() {
        let mut s = FilterDesignerState::default();
        let mut stages = s.cascade().stages;
        let c = &mut stages[0];
        let mut hit = RootDrag {
            stage: 0,
            pole: true,
            root: c.poles().0,
            partner: c.poles().1,
        };
        hit.apply(c, Complex::new(0.3, 0.4), 0.9999, 0.01);
        assert_eq!((c.a1, c.a2), (-0.6, 0.25));
        hit.pole = false;
        hit.partner = c.zeros().1;
        hit.apply(c, Complex::new(0.5, 0.), 1.2, 0.01);
        assert!((c.zeros().0.re - 0.5).abs() < 1e-7);
        s.manual = Some(stages);
        let mut doc = Document::default();
        apply_filter_to_document(&s, &mut doc);
        assert_eq!(
            doc.state
                .parameters
                .iter()
                .find(|p| p.name == "a1")
                .unwrap()
                .value,
            -0.6
        );
    }
}
