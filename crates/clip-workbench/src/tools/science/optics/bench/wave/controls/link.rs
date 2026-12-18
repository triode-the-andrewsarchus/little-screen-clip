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
