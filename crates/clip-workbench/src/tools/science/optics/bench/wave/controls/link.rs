//! The meridional drawing carries the physical dimensions shared with 4f.
//! The scalar wave model additionally has a horizontal transverse dimension.
use super::super::super::{
    Emission,
    Kind::{Plate, Source, Stop, Thin},
    Part,
};
use super::super::*;

#[derive(Clone, PartialEq)]
pub(in super::super) struct Link {
    order: [usize; 5],
    section: [[f64; 4]; 5],
}

impl Link {
    fn read(scene: &[Part]) -> Result<Self, String> {
        let mut order: Vec<_> = scene
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.muted)
            .map(|(i, _)| i)
            .collect();
        order.sort_by(|&i, &j| scene[i].pos.x.total_cmp(&scene[j].pos.x));
        let order:[usize;5]=order.try_into().map_err(|_|"Use five enabled parts in order · source, positive thin lens, stop, positive thin lens, plate.")?;
        for (i, kind) in order.into_iter().zip([Source, Thin, Stop, Thin, Plate]) {
            let p = &scene[i];
            if p.kind != kind || p.angle.abs() > 1e-8 || p.kind == Thin && p.negative {
                return Err("Use an untilted source, positive thin lens, stop, positive thin lens and plate, in that order.".into());
            }
        }
        let section = order.map(|i| {
            let p = &scene[i];
            [p.pos.x, p.pos.y, p.half, p.focal]
        });
        if section.windows(2).any(|w| w[1][0] <= w[0][0])
            || (section[4][1] - section[0][1]).abs() > 1e-7
        {
            return Err("Keep all five planes separated and the source and detector centered on the same axis.".into());
        }
        Ok(Self { order, section })
    }

    fn apply(&self, s: &mut Settings) -> Result<(), String> {
        let mut next = s.clone();
        let v = self.section;
        next.width_mm = 2. * v[0][2];
        next.mask.preset = Preset::LowPass;
        next.mask.center_mm[1] = v[2][1] - v[0][1];
        next.mask.radius_mm = v[2][2];
        for (i, l) in [1, 3].into_iter().zip(&mut next.relay.lenses) {
            l.focal_mm = v[i][3];
            l.radius_mm = v[i][2];
            l.center_mm[1] = v[i][1] - v[0][1];
            l.offsets_mm = [
                v[i][0] - v[i - 1][0] - l.focal_mm,
                v[i + 1][0] - v[i][0] - l.focal_mm,
            ];
            if l.offsets_mm.iter().any(|v| v.abs() > 1e-7) || l.center_mm[1].abs() > 1e-7 {
                next.relay.model = Model::Fresnel;
            }
        }
        if !next.valid() {
            return Err("The section is outside the wave grid or lens limits.".into());
        }
        next.linked = true;
        *s = next;
        Ok(())
    }

    fn write(&self, s: &Settings, scene: &mut [Part]) -> Result<(), String> {
        if s.mask.preset != Preset::LowPass {
            return Err("Section link released. Only the circular low-pass aperture has a matching geometric stop.".into());
        }
        let [a, b] = s.relay.lenses;
        let mut parts = self.order.map(|i| scene[i].clone());
        let origin = parts[0].pos;
        let mut x = origin.x;
        parts[0].half = s.width_mm * 0.5;
        for (i, l) in [1, 3].into_iter().zip([a, b]) {
            let offsets = if s.relay.model == Model::Ideal {
                [0.; 2]
            } else {
                l.offsets_mm
            };
            x += l.focal_mm + offsets[0];
            parts[i].pos.x = x;
            parts[i].pos.y = origin.y
                + if s.relay.model == Model::Ideal {
                    0.
                } else {
                    l.center_mm[1]
                };
            parts[i].focal = l.focal_mm;
            parts[i].half = l.radius_mm;
            x += l.focal_mm + offsets[1];
            parts[i + 1].pos.x = x;
        }
        parts[2].half = s.mask.radius_mm;
        parts[2].pos.y = origin.y + s.mask.center_mm[1];
        parts[4].half = s.width_mm * 0.5 * b.focal_mm / a.focal_mm;
        if !parts.iter().all(Part::valid_dims) {
            return Err("Section link released. The 4f dimensions exceed the section limits. Previous section preserved.".into());
        }
        for (i, p) in self.order.into_iter().zip(parts) {
            scene[i] = p;
        }
        Ok(())
    }
}

impl Lab {
    fn unlink(&mut self, s: &mut Settings, reason: String) {
        s.linked = false;
        self.link = None;
        self.link_error = Some(reason);
    }

    pub(in super::super) fn sync_scene(&mut self, p: &mut Project) {
        if !p.wave.linked {
            self.link = None;
            return;
        }
        let update = Link::read(&p.scene).and_then(|link| {
            if Some(&link) != self.link.as_ref() {
                link.apply(&mut p.wave)?;
            }
            Ok(link)
        });
        match update {
            Ok(link) => {
                self.link = Some(link);
                self.link_error = None;
            }
            Err(reason) => self.unlink(&mut p.wave, reason),
        }
    }

    pub(in super::super) fn write_scene(&mut self, p: &mut Project) {
        let Some(link) = &self.link else {
            return;
        };
        if !p.wave.linked {
            return;
        }
        match link.write(&p.wave, &mut p.scene) {
            Ok(()) => self.link = Link::read(&p.scene).ok(),
            Err(reason) => self.unlink(&mut p.wave, reason),
        }
    }

    fn replace_section(&mut self, p: &mut Project) {
        let mut scene: Vec<_> = [Source, Thin, Stop, Thin, Plate]
            .into_iter()
            .enumerate()
            .map(|(i, kind)| Part::new(kind, 100. * i as f64))
            .collect();
        scene[0].emission = Emission::Photo;
        let mut settings = p.wave.clone();
        settings.mask.preset = Preset::LowPass;
        settings.linked = true;
        let result = Link::read(&scene).and_then(|link| link.write(&settings, &mut scene));
        if let Err(reason) = result {
            self.link_error = Some(reason);
            return;
        }
        p.scene = scene;
        p.wave = settings;
        self.link = Link::read(&p.scene).ok();
        self.link_error = None;
    }

    pub(in super::super) fn link_controls(&mut self, ui: &mut Ui, p: &mut Project) {
        ui.strong("Link section geometry");
        if p.wave.linked {
            ui.label("Linked · change the stop or lens positions in Section, or edit them here.");
            if ui.button("Unlink").clicked() {
                p.wave.linked = false;
                self.link = None;
            }
        } else {
            if ui.button("Read and link current section").clicked() {
                p.wave.linked = true;
                self.sync_scene(p);
            }
            if ui
                .button("Replace section with linked 4f")
                .on_hover_text(
                    "Replaces the geometric layout with five editable parts. Undo restores it.",
                )
                .clicked()
            {
                self.replace_section(p);
            }
        }
        ui.weak("Shares spacing, source width, lenses and the vertical position and radius of a circular stop. Wave-only masks and illumination stay here. Shifted or defocused sections select explicit propagation.");
        if let Some(reason) = &self.link_error {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        }
    }
}

#[test]
fn shifted_linked_4f_and_the_shared_jones_train_agree_at_the_stop_and_receiver() {
    use clip_optics::field::{Propagation, jones::vector};
    let mut p = Project::default();
    let s = &mut p.wave;
    s.samples = 128;
    s.width_mm = 1.6;
    s.padding = 1;
    s.mask.feather_mm = 0.;
    s.mask.radius_mm = 0.253;
    s.mask.center_mm = [0., 0.033];
    for (lens, (f, r, y, spacing)) in s.relay.lenses.iter_mut().zip([
        (30., 0.413, 0.024, [0.2, -0.8]),
        (35., 0.522, -0.044, [1.1, 0.3]),
    ]) {
        lens.focal_mm = f;
        lens.radius_mm = r;
        lens.center_mm = [0., y];
        lens.offsets_mm = spacing;
    }
    let g = s.grid(550.).unwrap();
    let object = Field::generate(g, |x, y| {
        C::from_polar(
            (-((x - 0.031).powi(2) + (y + 0.084).powi(2)) / 0.025).exp(),
            17. * x - 12. * y,
        )
    });
    let cancel = false.into();
    for (model, method) in [
        (Model::Fresnel, Propagation::Fresnel),
        (Model::Angular, Propagation::Angular),
        (Model::BandLimited, Propagation::BandLimited),
    ] {
        p.wave.relay.model = model;
        Lab::default().replace_section(&mut p);
        assert!(p.wave.linked);
        let s = &mut p.wave;
        s.train.model = method;
        s.train.station = 2;
        let mut input = Jones::polarized(object.clone(), 28., -14.);
        let obs = train::PrefixCache::default()
            .run(s, &p.scene, &mut input, &cancel)
            .unwrap();
        let front = s.relay.prepare(object.clone(), &cancel).unwrap();
        let mask = s.mask.fixed(g, None, &cancel).unwrap();
        let mut after = front.spectrum.clone();
        for (z, t) in after.samples_mut().iter_mut().zip(mask.samples()) {
            *z *= t;
        }
        let result = s.relay.finish(&front, mask, 1., &cancel).unwrap();
        let basis = vector(28., -14.);
        for (field, scalar) in [
            (obs.second.as_ref().unwrap(), &front.spectrum),
            (&obs.intermediate, &after),
            (&obs.detector, &result.out),
        ] {
            let error = field
                .samples()
                .zip(scalar.samples())
                .map(|(v, scalar)| {
                    (v[0] - scalar * basis[0]).norm_sqr() + (v[1] - scalar * basis[1]).norm_sqr()
                })
                .sum::<f64>();
            let relative = (error * g.pitch_mm().powi(2) / scalar.power()).sqrt();
            assert!(relative < 1e-8, "{model:?}: {relative:e}");
        }
    }
}
