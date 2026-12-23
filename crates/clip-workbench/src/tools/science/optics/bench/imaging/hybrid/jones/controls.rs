use super::*;

pub(super) fn launch(l: light::Settings) -> Stokes {
    Axis {
        angle_deg: l.axis,
        ellipticity_deg: l.ellipticity,
    }
    .basis()
    .restore([1., l.degree, 0., 0.])
}

pub(super) fn state([i, q, u, v]: Stokes) -> light::Stokes {
    light::Stokes { i, q, u, v }
}

pub(super) fn photo_pixel(
    map: &Map,
    k: &OpticalKey,
    channel: Option<usize>,
) -> Result<(Stokes, [u32; 2]), String> {
    let source = Part::active_photo(&k.scene).ok_or("Enable a photo source.")?;
    let point = k.end * k.fraction;
    let [w, h] = map.size;
    let scale = 0.5 * f64::from(h) / source.half;
    let u = point.x * scale + 0.5 * f64::from(w);
    let v = point.y * scale + 0.5 * f64::from(h);
    if !(0.0..=w as f64).contains(&u) || !(0.0..=h as f64).contains(&v) {
        return Err("This field point is outside the source map.".into());
    }
    let x = (u as u32).min(w - 1);
    let y = (v as u32).min(h - 1);
    let p = map.pixels[(x + y * w) as usize];
    let p = if source.negative { p.negative() } else { p };
    let [i, q, u, v] = p.state(channel);
    if i <= 0. {
        return Err("This source sample is dark. Pick a different field point or color.".into());
    }
    // Project small floating-point excursions back to the physical ball.
    let norm = i.max(q.hypot(u).hypot(v));
    Ok(([1., q / norm, u / norm, v / norm], [x, y]))
}

impl Session {
    fn point_presets(&mut self, ui: &mut Ui, has_map: bool) {
        let l = &mut self.incident;
        ui.horizontal_wrapped(|ui|{
            ui.strong("Point source");
            for (label,angle,ellipticity,degree) in [
                ("Unpolarized",0.,0.,0.),("S",0.,0.,1.),("P",90.,0.,1.),
                ("+45°",45.,0.,1.),("+V",0.,45.,1.),("−V",0.,-45.,1.)
            ]{
                let on=!self.use_pixel && l.degree==degree && (degree==0. || l.axis==angle && l.ellipticity==ellipticity);
                if ui.selectable_label(on,label).clicked(){
                    self.use_pixel=false;
                    l.axis=angle;l.ellipticity=ellipticity;l.degree=degree;
                }
            }
            ui.add_enabled_ui(has_map,|ui|{
                ui.selectable_value(&mut self.use_pixel,true,"Photo pixel")
                    .on_hover_text("Use the normalized Stokes state at the chosen object position. The test point still emits unit power.");
            });
        });
    }

    fn source(
        &mut self,
        ui: &mut Ui,
        map: Option<&Map>,
        k: &OpticalKey,
    ) -> Result<(Stokes, Option<archive::Origin>), String> {
        self.point_presets(ui, map.is_some());
        let l = &mut self.incident;
        if self.use_pixel {
            let map = map
                .ok_or("Load a measured or designed Stokes map, or choose a test polarization.")?;
            ui.horizontal_wrapped(|ui| {
                for (channel, name) in [
                    (None, "Luma"),
                    (Some(0), "R"),
                    (Some(1), "G"),
                    (Some(2), "B"),
                ] {
                    ui.selectable_value(&mut self.channel, channel, name);
                }
                ui.weak(map.source_name());
            });
            let (v, [x, y]) = photo_pixel(map, k, self.channel)?;
            ui.weak(format!("Pixel ({x}, {y}) · unit intensity · Q {:+.3} U {:+.3} V {:+.3}",v[1],v[2],v[3]))
                .on_hover_text("Apply this polarization to the monochromatic probe. The photo does not measure a continuous spectrum or inter-pixel phase.");
            return Ok((v, Some(map.origin)));
        }
        ui.collapsing("Edit source on the sphere", |ui| {
            let def = light::Settings::default();
            ui.horizontal_wrapped(|ui| {
                crate::tools::science::optics::bench::controls::reset_slider(
                    ui,
                    &mut l.degree,
                    def.degree,
                    0.0..=1.,
                    "DoP",
                );
                crate::tools::science::optics::bench::controls::reset_slider(
                    ui,
                    &mut l.axis,
                    def.axis,
                    -90.0..=90.,
                    "Axis °",
                );
                crate::tools::science::optics::bench::controls::reset_slider(
                    ui,
                    &mut l.ellipticity,
                    def.ellipticity,
                    -45.0..=45.,
                    "Ellipticity °",
                );
            });
            polarization::graphics(ui, state(launch(*l)), Some(l));
        });
        Ok((launch(*l), Some(archive::Origin::Generated)))
    }

    fn options(&mut self, ui: &mut Ui) {
        let compact = ui.available_width() < 520.;
        ui.horizontal_wrapped(|ui|{
            if compact {
                ui.menu_button("Analyzer…",|ui|{
                    ui.set_width(232.);
                    super::super::analyzer(ui,&mut self.analyzer);
                });
                let a=self.analyzer;
                ui.weak(format!("{:+.1}° · {:+.1}°",a.angle_deg,a.ellipticity_deg));
            } else {
                ui.strong("Analyzer");
                super::super::analyzer(ui, &mut self.analyzer);
            }
            ui.checkbox(&mut self.flat,"Flat path")
                .on_hover_text("Remove geometric optical path errors while retaining the phases of coatings and retarders.");
        });
        let d = &mut self.drawing;
        ui.horizontal_wrapped(|ui| {
            for (plane, label) in [
                (Plane::Light, "Spot & Stokes"),
                (Plane::Pupil, "Pupil matrix"),
                (Plane::Image, "Spot matrix"),
            ] {
                if ui.selectable_value(&mut d.plane, plane, label).changed() {
                    self.anchor = None;
                    self.selected = 0;
                }
            }
            if d.plane != Plane::Light {
                ui.checkbox(&mut d.phase, "Phase");
                if !d.phase {
                    ui.checkbox(&mut d.separate, "Scale each").on_hover_text(
                        "Show weak leakage by scaling each component to its own peak.",
                    );
                }
            }
        });
    }

    pub(super) fn controls(
        &mut self,
        ui: &mut Ui,
        key: Key,
        photo: Option<&Photo>,
    ) -> Option<Request> {
        let (light, origin) =
            match self.source(ui, photo.and_then(|p| p.map.as_deref()), &key.optics) {
                Ok(v) => v,
                Err(e) => {
                    ui.colored_label(ui.visuals().warn_fg_color, e);
                    return None;
                }
            };
        self.options(ui);
        self.drawing.log = key.display.log;
        Some(Request {
            optics: key.optics,
            z_mm: key.z_mm,
            flat: self.flat,
            light,
            origin,
            analyzer: self.analyzer,
            drawing: self.drawing,
        })
    }
}
