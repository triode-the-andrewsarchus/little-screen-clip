use super::*;
use crate::tools::science::optics::bench::{
    capture::solve::Pixel,
    data::media::{Exchange, Media},
};
use clip_optics::{
    C,
    field::{Field, jones::Matrix},
};

pub(super) fn column(focus: &Focus, pupil: bool, input: usize) -> Result<Vec<u8>, String> {
    let g = if pupil {
        focus.pupil.grid()
    } else {
        focus.amplitude.grid()
    };
    let mut s = Vec::with_capacity(g.size());
    let mut p = Vec::with_capacity(g.size());
    let mut push = |m: Matrix| {
        s.push(m.0[input] / g.pitch_mm());
        p.push(m.0[input + 2] / g.pitch_mm());
    };
    if pupil {
        focus
            .pupil
            .matrices(focus.z_mm, focus.ideal)
            .for_each(&mut push);
    } else {
        focus.amplitude.matrices().for_each(push);
    }
    let launch = if input == 0 { "S" } else { "P" };
    let name = if pupil {
        "Angular pupil at 1 mm"
    } else {
        "Point response"
    };
    archive::encode_field(
        &Field::from_samples(g, s)?,
        Some(&Field::from_samples(g, p)?),
        &format!("{name} · {launch} input"),
    )
}

impl Report {
    pub(super) fn stokes_map(&self) -> Map {
        let g = self.focus.amplitude.grid();
        let factor = 1. / g.pitch_mm().powi(2);
        let pixels = self
            .measurement
            .states
            .iter()
            .map(|s| {
                let [i, q, u, v] = s.map(|x| [(factor * x) as f32; 3]);
                Pixel {
                    i,
                    q,
                    u,
                    v,
                    confidence: 0.,
                }
            })
            .collect();
        let mut map = Map::new([g.side() as u32; 2], pixels, archive::Origin::Generated);
        map.pitch_mm = Some(g.pitch_mm());
        map.simulation = Some(archive::Simulation {
            source: self.request.origin,
            wavelengths_nm: [g.nm(); 3],
            rgb: false,
        });
        map
    }
}

impl Session {
    pub(super) fn exports(&self, ui: &mut Ui, r: &Arc<Report>, save: &mut ToolExport) {
        ui.horizontal_wrapped(|ui| {
            if let Some(img) = r.gallery.selected(self.selected) {
                save.png_export(ui, "jones-view.png", move |_| Ok((*img).clone()));
            }
            let size = r.focus.amplitude.grid().size();
            if r.request.drawing.plane == Plane::Light {
                let report = r.clone();
                let bytes = size * archive::Samples::StokesRgb32.stride() + archive::MAX_PREFIX;
                Media::Stokes.offer(ui, save, "point.lscstokes", bytes, move || {
                    report.stokes_map().encode()
                });
                ui.weak("Before analyzer · per mm²");
            } else {
                let input = self.selected % 2;
                let pupil = r.request.drawing.plane == Plane::Pupil;
                let focus = r.focus.clone();
                let bytes = size * size_of::<[C; 2]>() + archive::MAX_PREFIX;
                Media::Field.offer(ui, save, "response.lscfield", bytes, move || {
                    column(&focus, pupil, input)
                });
                ui.weak(if input == 0 {
                    "S input · both outputs"
                } else {
                    "P input · both outputs"
                });
            }
        });
        save.export_status(
            ui,
            &["jones-view.png", "point.lscstokes", "response.lscfield"],
        );
    }
}
