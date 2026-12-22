//! Shared interface readout for section selections and detector histories.
use super::super::{
    Kind, Part,
    canvas::normalize_angle,
    fresnel::{Backing, Boundary, Outcome, Scatter},
    imaging::plots::{AQUA, Chart, GOLD},
};
use super::{Sample, Segment, Stokes, Ui, V, trace, xyz};
use egui::Color32;

#[derive(Default, Clone, Copy, PartialEq)]
pub(in super::super) enum Port {
    #[default]
    Incident,
    Reflected,
    Transmitted,
}

impl Port {
    fn outcome(self, event: Scatter) -> Option<Outcome> {
        match self {
            Self::Incident => None,
            Self::Reflected => Some(event.reflected),
            Self::Transmitted => event.transmitted,
        }
    }
    pub fn choose(&mut self, ui: &mut Ui, event: Scatter) {
        if self.outcome(event).is_none() {
            *self = Port::Incident;
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(self, Self::Incident, "Incident");
            ui.selectable_value(self, Self::Reflected, "Reflected");
            ui.add_enabled_ui(event.transmitted.is_some(), |ui| {
                ui.selectable_value(self, Self::Transmitted, "Transmitted");
            });
        })
        .response
        .on_hover_text("At the selected interface, before branch limits and sampling weights.");
    }
}

impl super::super::detector::Interface {
    pub fn readout(&self, ui: &mut Ui, port: &mut Port, reflected: Option<bool>) {
        ui.strong("Endpoint · incidence frame");
        if let Some(reflected) = reflected {
            ui.weak(if reflected {
                "Recorded path · reflected"
            } else {
                "Recorded path · transmitted"
            });
        }
        port.choose(ui, self.event);
        let out = port.outcome(self.event).unwrap_or(self.incident);
        ui.monospace(format!(
            "S {}\nP {}",
            xyz(self.s),
            xyz(out.direction.cross(&self.s))
        ));
        super::state(ui, out.light);
        super::graphics(ui, out.light, None);
        surface(ui, self.event, self.incident.light, None);
    }
}

impl Sample {
    pub(super) fn port(&self, port: Port) -> Option<Outcome> {
        if self.fraction != 1. {
            return None;
        }
        port.outcome(self.event?)
    }

    pub(super) fn state(&self, ui: &mut Ui, port: &mut Port) -> (Stokes, f64, V) {
        let (light, opl) = self.segment.at(self.fraction);
        if self.fraction == 1.
            && let Some(trace::Interface::Surface(contact)) = self.segment.interface
            && let Some(event) = self.event
        {
            port.choose(ui, event);
            if let Some(out) = port.outcome(event) {
                return (out.light, opl, out.direction.xy());
            }
            return (light, opl, contact.incidence.dir.xy());
        }
        *port = Port::Incident;
        let [start, end] = self.segment.tangents;
        (light, opl, start.lerp(&end, self.fraction).normalize())
    }

    pub(super) fn interface(
        &self,
        ui: &mut Ui,
        scene: &mut [Part],
        target: &mut Option<super::Target>,
    ) {
        let incident = self.segment.at(1.).0;
        match self.segment.interface {
            None => {}
            Some(trace::Interface::Crystal(c)) => c.inspect(ui, incident),
            Some(trace::Interface::Surface(_)) => {
                let Some(event) = self.event else { return };
                let pivot = target
                    .as_mut()
                    .and_then(|t| Pivot::for_segment(&self.segment, scene, t));
                surface(ui, event, incident, pivot);
            }
        }
    }
}

/// Rotate a free smooth block about the first hit. This keeps the ray
/// intersection and the local surface coordinate fixed while scrubbing.
struct Pivot<'a> {
    part: &'a mut Part,
    target: &'a mut super::Target,
    point: V,
    signed: f64,
}

impl<'a> Pivot<'a> {
    fn for_segment(
        s: &Segment,
        scene: &'a mut [Part],
        target: &'a mut super::Target,
    ) -> Option<Self> {
        let i = s.hit?;
        let part = scene.get_mut(i)?;
        if target.part != Some(i)
            || s.parent.is_some()
            || part.kind != Kind::Slab
            || part.group != 0
            || part.finish.roughness > 0.
            || part.crystal.is_some()
            || part.muted
        {
            return None;
        }
        let axis = part.axis();
        let axial = (s.b - part.pos).dot(&axis);
        if (axial.abs() - 0.5 * part.thick).abs() > 1e-7 {
            return None;
        }
        let dir = (s.b - s.a).try_normalize(1e-12)?;
        let normal = axis * (-axial.signum());
        let cosine = dir.dot(&normal);
        if cosine <= 0. {
            return None;
        }
        let signed = dir.perp(&normal).atan2(cosine).to_degrees();
        Some(Self {
            part,
            target,
            point: s.b,
            signed,
        })
    }

    fn rotate(self, ui: &mut Ui, angle: f64) {
        let signed = if self.signed < -1e-9 { -angle } else { angle };
        let delta = signed.clamp(-89.99, 89.99) - self.signed;
        let center = self.point
            + nalgebra::Rotation2::new(delta.to_radians()) * (self.part.pos - self.point);
        if center.abs().max() > 10000. {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "This tilt moves the block outside the bench.",
            );
            return;
        }
        self.part.angle = normalize_angle(self.part.angle + delta);
        self.part.pos = center;
        self.target.point = self.point;
    }
}

fn surface(ui: &mut Ui, event: Scatter, incident: Stokes, pivot: Option<Pivot<'_>>) {
    let b = event.boundary;
    let [n1, n2] = b.media;
    let angle = b.cosine.acos().to_degrees();
    ui.separator();
    match b.backing {
        Backing::Glass => angles(ui, event, angle),
        Backing::Metal(n) => {
            ui.strong(format!("Conductor · n {:.4} + {:.4}i", n.re, n.im));
            ui.label(format!("Incidence {angle:.2}° · Opaque"));
        }
        Backing::IdealMirror => {
            ui.strong("Ideal reflector");
            ui.label(format!("Incidence {angle:.2}°"));
        }
    }
    let chart = curves(b, angle);
    if let Some(part) = pivot {
        let requested = chart.draw_scrub(ui, 172.);
        let snap = ui
            .horizontal_wrapped(|ui| {
                ui.weak("Drag the curve to tilt the block");
                ui.small_button("Set Brewster")
                    .on_hover_text("Use the bare-interface angle. A coating can move the minimum.")
                    .clicked()
            })
            .inner;
        let angle = if snap {
            Some((n2 / n1).atan().to_degrees())
        } else {
            requested
        };
        if let Some(a) = angle {
            part.rotate(ui, a);
        }
    } else {
        chart.draw(ui, 172.);
        if b.backing == Backing::Glass {
            ui.weak("Angle scrubbing & Set Brewster require an ungrouped smooth glass slab on its first hit.");
        }
    }
    if b.film.coated() || matches!(b.backing, Backing::Metal(_)) {
        b.power_table(ui);
        ui.weak("Local optical power before rough surface masking.");
    }
    port_values(ui, event, incident);
}

fn angles(ui: &mut Ui, event: Scatter, angle: f64) {
    let [n1, n2] = event.boundary.media;
    let transmitted = event.coefficients.cos_t.map_or_else(
        || "evanescent".into(),
        |c| format!("{:.2}°", c.min(1.).acos().to_degrees()),
    );
    ui.strong(format!("Interface · {n1:.4} → {n2:.4}"));
    ui.label(format!("Incidence {angle:.2}° · Exit {transmitted}"));
    let critical = if n1 > n2 {
        format!("{:.2}°", (n2 / n1).asin().to_degrees())
    } else {
        "none".into()
    };
    ui.label(format!(
        "Bare Brewster {:.2}° · Critical {critical}",
        (n2 / n1).atan().to_degrees()
    ));
}

fn curves(b: Boundary, angle: f64) -> Chart<'static> {
    let curves: Vec<_> = (0..=180)
        .map(|i| {
            let c = (i as f64 * 0.5).to_radians().cos();
            Boundary { cosine: c, ..b }.amplitudes()
        })
        .collect();
    let series = |k: usize, reflect: bool| {
        curves
            .iter()
            .map(|c| {
                let coeff = if reflect { c.r } else { c.t };
                coeff[k].norm_sqr() * 100.
            })
            .collect()
    };
    let mut lines = vec![(AQUA, "Rs", series(0, true)), (GOLD, "Rp", series(1, true))];
    if b.backing == Backing::Glass {
        lines.push((Color32::from_rgb(110, 160, 245), "Ts", series(0, false)));
        lines.push((Color32::from_rgb(221, 126, 180), "Tp", series(1, false)));
    }
    Chart {
        title: "Fresnel power %",
        x: "incidence °",
        range: [0., 90.],
        cursor: Some(angle),
        lines,
    }
}

fn port_values(ui: &mut Ui, event: Scatter, incident: Stokes) {
    for (name, coeff) in [("r", event.coefficients.r), ("t", event.coefficients.t)] {
        if name == "t" && event.transmitted.is_none() {
            continue;
        }
        ui.monospace(format!(
            "{name}s {:+.3}{:+.3}i  {name}p {:+.3}{:+.3}i",
            coeff[0].re, coeff[0].im, coeff[1].re, coeff[1].im
        ));
    }
    ui.weak("Flux-normalized complex amplitudes");
    for (name, light) in [
        ("Incident", Some(incident)),
        ("Reflected", Some(event.reflected.light)),
        ("Transmitted", event.transmitted.map(|o| o.light)),
    ] {
        if let Some(s) = light {
            ui.label(format!("{name} · I {:.5}", s.i));
            ui.monospace(format!("Q {:+.4} U {:+.4} V {:+.4}", s.q, s.u, s.v));
        }
    }
}
