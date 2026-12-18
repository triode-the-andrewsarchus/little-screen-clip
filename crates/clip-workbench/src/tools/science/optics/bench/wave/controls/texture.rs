//! Local spectral peaks, footprint guides and removable physical stops.
use super::*;
use clip_optics::relay::Peak;

impl Settings {
    pub(in super::super) fn orders(&self, nm: f64, peak: Peak) -> [[f64; 2]; 2] {
        let f = self.relay.lenses[0].focal(nm);
        [1., -1.].map(|sign| {
            std::array::from_fn(|i| {
                f * (self.illumination.center[i] * 0.001 + sign * peak.frequency[i] * nm * 1e-6)
            })
        })
    }

    fn stop_radius(&self, nm: f64, peak: Peak, region: Region) -> f64 {
        let [x, y] = peak.frequency;
        let [w, h] = region.size_mm;
        // Keep the zero order open even on a very narrow selection.
        let radius = (1.5 / w.min(h)).min(0.45 * x.hypot(y));
        (radius * nm * 1e-6 * self.relay.lenses[0].focal(nm)).clamp(1e-7, 1e4)
    }

    fn stops(&self, nm: f64, peak: Peak, region: Region, all_bands: bool) -> Vec<Stroke> {
        let bands: &[f64] = if self.rgb && all_bands {
            &self.wavelengths
        } else {
            std::slice::from_ref(&nm)
        };
        let conjugate = self.illumination.center == [0.; 2];
        let mut stops = Vec::new();
        for (i, &band) in bands.iter().enumerate() {
            if bands[..i].contains(&band) {
                continue;
            }
            let pair = self.orders(band, peak);
            for &point in &pair[..if conjugate { 1 } else { 2 }] {
                stops.push(Stroke {
                    points: vec![point],
                    radius_mm: self.stop_radius(band, peak, region),
                    conjugate,
                    ..Default::default()
                });
            }
        }
        stops
    }
}

fn select(ui: &mut Ui, selection: &mut usize, peaks: &[Peak]) -> Option<Peak> {
    if peaks.is_empty() {
        ui.weak("No resolved peaks. Include at least three repeats in the selection.");
        return None;
    }
    *selection = (*selection).min(peaks.len() - 1);
    ui.horizontal_wrapped(|ui| {
        ui.label("Pair");
        for (i, peak) in peaks.iter().enumerate() {
            ui.selectable_value(selection, i, format!("{}", i + 1))
                .on_hover_text(format!(
                    "({:+.2}, {:+.2}) lp/mm · {:+.1} dB",
                    peak.frequency[0],
                    peak.frequency[1],
                    10. * peak.relative_power.log10()
                ));
        }
    });
    let peak = peaks[*selection];
    let [x, y] = peak.frequency;
    ui.label(format!(
        "({x:+.2}, {y:+.2}) lp/mm · {:.1} µm period",
        1000. / x.hypot(y)
    ));
    ui.weak(format!("Pair power {:+.1} dB from strongest", 10.*peak.relative_power.log10()))
        .on_hover_text("Ranked by the sum at opposite bins after mean removal and Hann windowing. A strong edge can also produce peaks.");
    Some(peak)
}

impl Lab {
    pub(in super::super) fn patch_controls(&mut self, ui: &mut Ui, s: &mut Settings) {
        let Some(region) = s.patch else {
            ui.weak("Drag over a texture in Input to locate its Fourier peaks.");
            return;
        };
        ui.strong(format!(
            "Texture · {:.3} × {:.3} mm",
            region.size_mm[0], region.size_mm[1]
        ));
        if s.coherence() == 0. {
            ui.weak("Independent illumination has no localized spectral orders. Increase the coherent fraction to use a stop.");
        } else if self.job.busy || self.job.draft {
            ui.weak("Measuring texture…");
        } else if let Some(result) = &self.job.result
            && let Some(scan) = result.cache.texture.as_ref().filter(|v| v.region == region)
            && let Some(peak) = select(ui, &mut self.peak, &scan.peaks)
        {
            self.place_stops(ui, s, result.central_nm, region, peak);
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    s.coherence() == 1. && !s.illumination.extended(),
                    egui::Button::new("Match patch"),
                )
                .on_disabled_hover_text("Matching requires a single coherent direction")
                .clicked()
            {
                s.mask.preset = Preset::Matched;
                self.panel = Pane::Mask;
            }
            if ui.small_button("Clear patch").clicked() {
                s.patch = None;
                self.peak = 0;
            }
        });
    }

    fn place_stops(&mut self, ui: &mut Ui, s: &mut Settings, nm: f64, region: Region, peak: Peak) {
        if s.illumination.extended() {
            ui.weak("Guides use the source center. Each illumination direction shifts the pair.");
        }
        if s.relay.model != Model::Ideal {
            ui.weak("Nominal positions only. Real propagation can shift and blur the peaks.");
        }
        let [first, second] = s.orders(nm, peak);
        let radius = s.stop_radius(nm, peak, region);
        ui.horizontal_wrapped(|ui| {
            for (reject, label) in [(true, "Suppress"), (false, "Isolate")] {
                if ui.button(label).on_hover_text("Replace the base mask at the reference wavelength. Keep drawings and image layers.").clicked() {
                    s.mask.select_peak(first,radius,reject);
                    s.mask.pair_origin_mm = std::array::from_fn(|k| 0.5*(first[k]+second[k]));
                    s.mask.feather_mm = 0.;
                    self.panel = Pane::Mask;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Trace pair")
                .on_hover_text("Show both peaks together, the remaining frequencies and their interference after the current filter")
                .clicked() {
                self.explore_pair([first,second],radius);
            }
            let stops = s.stops(nm,peak,region,self.all_bands);
            if ui.add_enabled(self.editor.can_add(&s.mask,stops.len()),egui::Button::new("Add stops"))
                .on_hover_text("Block this pair with movable drawings. Keeps the current mask. All bands pass through the same physical stops.")
                .on_disabled_hover_text("Remove a drawing to make room.")
                .clicked() {
                self.editor.block_peaks(&mut s.mask, stops);
                self.panel = Pane::Mask;
            }
            if s.rgb {
                ui.checkbox(&mut self.all_bands, "At all 3 wavelengths");
            }
        });
    }
}

#[test]
fn selecting_a_texture_pair_can_accumulate_stops_and_follow_oblique_rgb_light() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut s = Settings {
        input: Input::Formula,
        amplitude: "0.5 + 0.24*cos(tau*8*x) + 0.12*sin(tau*19*y)".into(),
        phase: "0".into(),
        samples: 128,
        padding: 1,
        width_mm: 1.,
        rgb: true,
        wavelengths: [620., 500., 450.],
        patch: Some(Region {
            center_mm: [0.; 2],
            size_mm: [0.8, 0.82],
        }),
        ..Default::default()
    };
    s.illumination.center = [1.5, 2.];
    let ctx = egui::Context::default();
    let run = |s: &Settings, cache| {
        process::render(&ctx, s, &Assets::default(), 500., cache, &false.into()).unwrap()
    };
    let first = run(&s, Default::default());
    assert_eq!(first.cache.texture.as_ref().unwrap().peaks.len(), 2);
    let mut lab = Lab::default();
    lab.job.result = Some(Arc::new(first));
    let mut h = Harness::builder()
        .with_size(egui::vec2(370., 400.))
        .build_ui_state(
            |ui, (lab, s): &mut (Lab, Settings)| lab.patch_controls(ui, s),
            (lab, s),
        );
    h.get_by_label("2").click();
    h.run_steps(2);
    h.get_by_label("Suppress").click();
    h.run_steps(2);
    let (lab, s) = h.state();
    assert_eq!(lab.peak, 1);
    assert_eq!(s.mask.preset, Preset::Notch);
    assert!((s.mask.center_mm[1] - 1.15).abs() < 0.001);
    assert!((s.mask.pair_origin_mm[1] - 0.2).abs() < 1e-12);
    let frame = run(s, lab.job.result.as_ref().unwrap().cache.clone());
    for (i, &v) in frame.detected.iter().enumerate() {
        let x = s.grid(500.).unwrap().xy(i)[0];
        let want = (0.5 + 0.24 * (std::f64::consts::TAU * 8. * x).cos()).powi(2);
        assert!((v - want).abs() < 1e-10);
    }
    h.get_by_label("1").click();
    h.run_steps(2);
    h.get_by_label("At all 3 wavelengths").click();
    h.run_steps(2);
    h.get_by_label("Add stops").click();
    h.run_steps(2);
    let (lab, s) = h.state();
    assert_eq!(s.mask.strokes.len(), 6);
    assert!(s.mask.strokes.iter().all(|s| !s.conjugate));
    assert_eq!(s.mask.preset, Preset::Notch);
    assert_eq!(lab.editor.tool, editor::Tool::Move);
    let frame = run(s, frame.cache);
    assert!(frame.detected.iter().all(|v| (v - 0.25).abs() < 1e-10));
    let mut next = s.clone();
    next.amplitude = "1".into();
    let frame = run(&next, frame.cache);
    assert!(frame.cache.texture.unwrap().peaks.is_empty());
}
