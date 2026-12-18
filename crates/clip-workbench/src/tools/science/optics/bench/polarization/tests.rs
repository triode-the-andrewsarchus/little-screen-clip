use super::super::{Project, drag_between, presets};
use super::*;
use egui::{pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};

struct Rig {
    p: Project,
    inspect: Inspector,
}

impl Rig {
    fn setup(angle: f64) -> Self {
        let mut p = presets::make(2, 11);
        let block = &mut p.scene[1];
        block.angle = angle;
        let point = block.pos - V::x() * (block.thick * 0.5 / block.axis().x.abs());
        Self {
            p,
            inspect: Inspector {
                target: Some(Target {
                    point,
                    part: Some(1),
                }),
                ..Default::default()
            },
        }
    }

    fn show(&mut self, ui: &mut Ui) {
        let source = &self.p.scene[0];
        let path = trace::Path::launch(source, source.launch(0.), 0., self.p.nm);
        let target = self.inspect.target;
        let mut scan = Scan::new(target, 1.);
        scan.trace(&self.p.scene, path, self.p.nm, |_, _, _| {});
        self.inspect.update(target, scan, false);
        self.inspect.show(ui, &mut self.p.scene);
    }

    fn hit(&self) -> V {
        self.inspect.selected().unwrap().segment.b
    }
}

#[test]
fn scrubbing_keeps_the_first_hit_on_either_face_and_brewster_selects_pure_s_reflection() {
    for initial in [27., -27., 153., -153.] {
        let mut h = Harness::builder()
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .with_size(vec2(380., 1200.))
            .build_ui_state(|ui, r: &mut Rig| r.show(ui), Rig::setup(initial));
        h.run_steps(3);
        let hit = h.state().hit();
        let y = h.get_by_label("Set Brewster").rect().center().y - 85.;
        drag_between(&mut h, pos2(170., y), pos2(225., y));
        h.run_steps(2);
        let changed = h.state().p.scene[1].angle;
        assert!(
            (changed - initial).abs() > 8. && (changed - initial).abs() < 36.,
            "{initial} -> {changed}"
        );
        assert!((h.state().hit() - hit).norm() < 1e-8);
        h.get_by_label("Set Brewster").click();
        h.run_steps(3);
        h.get_by_label("Reflected").click();
        h.run_steps(3);
        let state = h.state();
        assert!((state.hit() - hit).norm() < 1e-8);
        let probe = state.inspect.selected().unwrap();
        let r = probe.port(state.inspect.port).unwrap();
        let t = probe.port(Port::Transmitted).unwrap();
        assert!(r.light.i > 0.05 && (r.light.i - r.light.q).abs() < 1e-12);
        assert!((r.light.i + t.light.i - 1.).abs() < 1e-12);
        assert!(r.direction.dot(&t.direction).abs() < 1e-10);
        h.get_by_label("Transmitted").click();
        h.run_steps(2);
        assert!((h.state().inspect.exit_arrow().unwrap().1 - t.direction.xy()).norm() < 1e-12);
        h.state_mut().p.scene[1].group = 1;
        h.run_steps(2);
        assert!(h.query_by_label("Set Brewster").is_none());
    }
}
