//! A flat witness and the ray inspector report the same local power
//! fractions. The witness can be illuminated through either transparent
//! medium, without moving the physical part.
use super::super::super::fresnel::{Backing, Boundary};
use super::*;

#[derive(Clone, Copy, Default, PartialEq)]
enum Quantity {
    #[default]
    Reflection,
    Transmission,
    Absorption,
    Ellipsometry,
}

impl Quantity {
    fn title(self) -> &'static str {
        match self {
            Self::Reflection => "Reflection %",
            Self::Transmission => "Transmission %",
            Self::Absorption => "Absorbed %",
            Self::Ellipsometry => "Ellipsometry · °",
        }
    }

    fn sample(self, c: Coefficients) -> [f64; 2] {
        let power = |z: C| 100. * z.norm_sqr();
        match self {
            Self::Reflection => c.r.map(power),
            Self::Transmission => c.t.map(power),
            Self::Absorption => {
                std::array::from_fn(|i| (100. - power(c.r[i]) - power(c.t[i])).max(0.))
            }
            Self::Ellipsometry => c.ellipsometry().map_or([f64::NAN; 2], |(psi, delta)| {
                [psi, delta.unwrap_or(f64::NAN)]
            }),
        }
    }

    fn plot(self, values: impl Iterator<Item = [f64; 2]>, nm: f64) -> Chart<'static> {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        let phase = self == Self::Ellipsometry;
        let mut previous = f64::NAN;
        for [first, second] in values {
            a.push(first);
            // Avoid drawing a fictitious slope through a phase wrap.
            b.push(if phase && (second - previous).abs() > 180. {
                f64::NAN
            } else {
                second
            });
            previous = second;
        }
        let [x, y] = if phase { ["Ψ", "Δ"] } else { ["S", "P"] };
        Chart {
            title: self.title(),
            x: "nm",
            range: [380., 780.],
            cursor: Some(nm),
            lines: vec![(AQUA, x, a), (GOLD, y, b)],
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Probe {
    quantity: Quantity,
    degrees: f64,
    back: bool,
    nm: Option<f64>,
}

impl Probe {
    fn controls(&mut self, ui: &mut Ui, mirror: bool) {
        reset_field(ui, "Incidence", &mut self.degrees, 0., 0.0..=89.9, "°", 0.5);
        if mirror {
            self.back = false;
            if self.quantity == Quantity::Transmission {
                self.quantity = Quantity::Reflection;
            }
        } else {
            ui.checkbox(&mut self.back, "From glass toward air");
        }
        use Quantity::*;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.quantity, Reflection, "R");
            if !mirror {
                ui.selectable_value(&mut self.quantity, Transmission, "T");
            }
            ui.selectable_value(&mut self.quantity, Absorption, "Absorption");
            ui.selectable_value(&mut self.quantity, Ellipsometry, "Ψ, Δ");
        });
    }

    fn boundary(self, s: Stack, p: &Part, nm: f64) -> Boundary {
        let s = s.at(p, nm);
        let cosine = self.degrees.to_radians().cos();
        if p.reflector() {
            return Boundary {
                film: s,
                ..Boundary::mirror(p, cosine, nm)
            };
        }
        let n = p
            .crystal
            .and_then(|c| c.mean_index(nm))
            .unwrap_or_else(|| p.ior(nm));
        let media = if self.back { [n, 1.] } else { [1., n] };
        Boundary::new(media, cosine, s, nm)
    }

    fn inspect(&mut self, ui: &mut Ui, bench_nm: f64) -> Option<f64> {
        let mut nm = self.nm.unwrap_or(bench_nm);
        let mut set = None;
        ui.horizontal_wrapped(|ui| {
            if reset_drag(ui, "Probe", &mut nm, bench_nm, |v| {
                v.speed(0.25).range(380.0..=780.).suffix(" nm")
            })
            .changed()
            {
                self.nm = Some(nm);
            }
            if ui
                .small_button("Use on bench")
                .on_hover_text("Set the bench to this single wavelength.")
                .clicked()
            {
                self.nm = None;
                set = Some(nm);
            }
            if self.nm.is_some() && ui.small_button("Follow bench").clicked() {
                self.nm = None;
            }
        });
        set
    }
}

impl Stack {
    pub(super) fn witness(&self, ui: &mut Ui, p: &Part, bench_nm: f64) -> Option<f64> {
        let id = ui.make_persistent_id("film-witness");
        let mut probe = ui.data(|d| d.get_temp::<Probe>(id)).unwrap_or_default();
        probe.controls(ui, p.reflector());
        let optical_nm: f64 = self.layers[..self.count]
            .iter()
            .enumerate()
            .map(|(i, [n, d])| p.spectra.layers[i].as_ref().map_or(*n, |c| c.n_bounds()[1]) * d)
            .sum();
        // Aim for eight samples per round-trip phase turn at the blue end.
        let count = (2. * optical_nm * 400. * 8. / 380f64.powi(2)).ceil() as usize;
        let n = count.clamp(200, 1600);
        let samples = (0..=n).map(|i| {
            let nm = 380. + 400. * i as f64 / n as f64;
            probe
                .quantity
                .sample(probe.boundary(*self, p, nm).amplitudes())
        });
        let plot = probe.quantity.plot(samples, probe.nm.unwrap_or(bench_nm));
        if let Some(nm) = plot.draw_scrub(ui, 164.) {
            probe.nm = Some(nm);
        }
        if count > n {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Dense fringes may alias. Check a wavelength with Probe.",
            );
        }
        let requested = probe.inspect(ui, bench_nm);
        let nm = requested.or(probe.nm).unwrap_or(bench_nm);
        probe.boundary(*self, p, nm).power_table(ui);
        ui.data_mut(|d| d.insert_temp(id, probe));
        ui.weak(if p.reflector() {
            "Flat metal witness. The opaque backing absorbs the light entering it."
        } else {
            "Flat witness at the primary glass index. Both exterior faces carry this stack."
        });
        requested
    }
}

impl Boundary {
    /// Show fractions of unit local S and P power before any facet masking.
    pub(in super::super::super) fn power_table(self, ui: &mut Ui) {
        let [a, b] = self.media;
        let exit = match self.backing {
            Backing::Glass => C::from(b),
            Backing::Metal(n) => n,
            Backing::IdealMirror => return,
        };
        let response = self.film.response(a, exit, self.cosine, self.nm);
        let ports = response.ports;
        ui.monospace("Power %           S        P");
        let row = |ui: &mut Ui, label: &str, [s, p]: [f64; 2]| {
            ui.monospace(format!(
                "{label:<12} {s:>7.3}  {p:>7.3}",
                s = s * 100.,
                p = p * 100.
            ));
        };
        row(ui, "Reflected", ports.r.map(|v| v.norm_sqr()));
        if exit.im == 0. {
            row(ui, "Transmitted", ports.t.map(|v| v.norm_sqr()));
        } else {
            row(ui, "Metal heat", response.substrate);
        }
        for i in 0..self.film.count {
            let Some(index) = self.film.layer_index(i, a) else {
                continue;
            };
            if self.film.extinction[index] > 0. {
                row(
                    ui,
                    &format!("Layer {} heat", index + 1),
                    response.absorption[i],
                );
            }
        }
        if let Some((psi, delta)) = ports.ellipsometry() {
            let phase = delta.map_or_else(|| "undefined".into(), |v| format!("{v:+.2}°"));
            ui.monospace(format!("Ψ {psi:.2}°   Δ {phase}"))
                .on_hover_text(
                    "tan Ψ = |rₚ/rₛ|. Δ is the phase of −rₚ/rₛ for tangential electric fields.",
                );
        }
    }
}
