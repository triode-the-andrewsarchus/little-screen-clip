//! Controls for physical illumination, the two-lens relay and mask settings.
mod etalon;
mod experiment;
mod illumination;
mod link;
mod polarized;
mod scale;
use super::{
    display::View,
    process::{Plane, ResultSet},
    *,
};
use clip_optics::pupil::{Aberration, LABELS};
use egui::{ComboBox, DragValue, Slider};
pub(super) use link::Link;
pub(super) use scale::Units;

pub(super) fn number(
    ui: &mut Ui,
    label: &str,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    unit: &str,
    speed: f64,
) {
    ui.horizontal(|ui| {
        let name = ui.label(label);
        ui.add(
            DragValue::new(value)
                .range(range)
                .speed(speed)
                .suffix(unit)
                .max_decimals(6),
        )
        .labelled_by(name.id);
    });
}

impl Input {
    fn help(self) -> &'static str {
        match self {
            Self::Chart => "A coherent target with periodic textures and a transparent phase disk.",
            Self::Slide => {
                "A plane wave illuminates the slide. Linear intensity sets power transmission."
            }
            Self::Amplitude => {
                "Linear pixel values set field amplitude. The illumination has a common phase."
            }
            Self::Phase => "Unit amplitude inside the image. Linear intensity maps to 0–2π phase.",
            Self::Emitter => {
                "Independent emitting pixels. The ideal relay convolves intensities with its PSF."
            }
            Self::StokesEmitter => {
                "Emit polarized light from each pixel independently. Use a polarization-dependent pupil or analyzer."
            }
            Self::AnalyzerSlide => {
                "Expose a new coherent slide using the intensity seen through the analyzer."
            }
            Self::Formula => {
                "Define amplitude and phase as functions of physical position and wavelength."
            }
            Self::Complex => {
                "Preserve complex amplitudes, pitch and wavelength from an optical field file."
            }
        }
    }
}

fn object_picker(ui: &mut Ui, s: &mut Settings) {
    let picker_label = ui.strong("Object interpretation");
    let before = s.input;
    ComboBox::from_id_salt("object-type")
        .width(ui.available_width().min(260.))
        .selected_text(s.input.title())
        .show_ui(ui, |ui| {
            for v in [
                Input::Chart,
                Input::Slide,
                Input::Amplitude,
                Input::Phase,
                Input::Emitter,
                Input::StokesEmitter,
                Input::AnalyzerSlide,
                Input::Formula,
                Input::Complex,
            ] {
                ui.selectable_value(&mut s.input, v, v.title())
                    .on_hover_text(v.help());
            }
        })
        .response
        .labelled_by(picker_label.id);
    if before != s.input {
        s.patch = None;
    }
}

impl Lab {
    pub(in super::super) fn suspend(&mut self) {
        self.job.suspend();
        self.native.cancel();
    }
    pub(in super::super) fn reset_view(&mut self) {
        self.job = Default::default();
        self.native = Default::default();
        self.link = None;
        self.link_error = None;
        self.editor = Default::default();
        self.display = Default::default();
    }

    pub(super) fn sidebar(
        &mut self,
        ui: &mut Ui,
        project: &mut Project,
        photo: &mut ImageInput,
        item: Option<&crate::ClipItem>,
        save: &mut ToolExport,
        assets: &Assets,
    ) {
        let mode = project.wave.mode;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut project.wave.mode, Mode::Relay, "4f processor");
            ui.selectable_value(&mut project.wave.mode, Mode::Experiment, "Experiments");
            ui.selectable_value(&mut project.wave.mode, Mode::Train, "Bench");
        });
        if mode != project.wave.mode {
            self.panel = Pane::Mask;
            self.animate = false;
            self.display = Default::default();
            if project.wave.mode != Mode::Relay {
                self.display.focus = View::Output;
            }
        }
        let relay = project.wave.mode == Mode::Relay;
        let native = relay && (project.wave.input.photo() || project.wave.input.map());
        if !native && self.panel == Pane::Native {
            self.panel = Pane::Light;
        }
        ui.horizontal_wrapped(|ui| {
            for (p, title) in [
                (Pane::Mask, if relay { "Mask" } else { "Setup" }),
                (Pane::Light, "Input"),
                (Pane::Optics, if relay { "Optics" } else { "Beam" }),
                (Pane::Measure, "Inspect"),
            ] {
                ui.selectable_value(&mut self.panel, p, title);
            }
            if native {
                ui.selectable_value(&mut self.panel, Pane::Native, "Render")
                    .on_hover_text("Render at the original photograph size");
            }
        });
        ui.separator();
        ui.push_id(self.panel as u8, |ui| match self.panel {
            Pane::Mask if project.wave.mode == Mode::Train => self.train_controls(ui, project),
            Pane::Mask if !relay => self.experiment_controls(ui, project),
            Pane::Optics if !relay => self.beam(ui, &mut project.wave),
            Pane::Mask => self.mask(ui, project, item, save),
            Pane::Light => self.light(ui, project, photo, item, assets),
            Pane::Optics => self.optics(ui, project),
            Pane::Measure => self.measure(ui, &project.wave, save),
            Pane::Native => self
                .native
                .controls(ui, project, assets, save, &mut self.studio),
        });
        ui.separator();
        self.studio.resume(ui);
        self.sampling(ui, project);
    }

    fn mask(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        item: Option<&crate::ClipItem>,
        save: &mut ToolExport,
    ) {
        let s = &mut p.wave;
        let nm = s.reference_nm(p.nm);
        let picker_label = ui.strong("Fourier plane");
        let m = &mut s.mask;
        let before = m.preset;
        ComboBox::from_id_salt("mask-preset")
            .width(ui.available_width().min(260.))
            .selected_text(m.preset.name())
            .show_ui(ui, |ui| {
                for (preset, label) in Preset::ALL {
                    ui.selectable_value(&mut m.preset, preset, label);
                }
            })
            .response
            .labelled_by(picker_label.id);
        if before != m.preset {
            let pitch = self
                .job
                .result
                .as_ref()
                .and_then(|r| r.plane(Plane::Spectrum))
                .map_or(0.02, |v| v.field().grid().pitch_mm());
            preset(m, pitch);
        }
        ui.weak(lesson(m.preset));
        let units = Units::picker(ui, &mut self.spatial, s.relay, nm);
        mask_fields(ui, m, units);
        ui.horizontal_wrapped(|ui| {
            if ui
                .small_button("Remember")
                .on_hover_text("Keep a reusable copy of this mask for this session")
                .clicked()
            {
                self.bookmark = Some(m.clone());
            }
            if let Some(stored) = &self.bookmark
                && ui.small_button("Recall").clicked()
            {
                *m = stored.clone();
            }
            if ui.small_button("Clear plane").clicked() {
                *m = Mask::default();
                s.image_mask = ImageMask::Off;
            }
        });
        ui.collapsing("Mask files", |ui| {
            self.mask_files(ui, m, save);
            if s.image_mask != ImageMask::Off {
                ui.weak("Image layers stay separate from the saved aperture and drawings.");
            }
        });
        ui.collapsing("Image mask", |ui| {
            self.image_controls(ui, s, item, nm, units)
        });
        ui.separator();
        if self.editor.tool == editor::Tool::Plate
            && (s.image_plate.is_none() || s.image_mask == ImageMask::Off)
        {
            self.editor.tool = editor::Tool::Inspect;
        }
        self.editor.controls(ui, &mut s.mask, units);
        if s.patch.is_some() && !s.input.independent() {
            self.patch_controls(ui, s);
        }
    }

    fn light(
        &mut self,
        ui: &mut Ui,
        project: &mut Project,
        photo: &mut ImageInput,
        item: Option<&crate::ClipItem>,
        assets: &Assets,
    ) {
        let s = &mut project.wave;
        object_picker(ui, s);
        if s.mode != Mode::Relay {
            ui.checkbox(&mut s.object_beam, "Use input as illumination");
            if !s.object_beam {
                ui.weak("This experiment uses its own illumination.");
            }
        }
        if s.input.photo() {
            self.precision.controls(ui, s, photo, item);
            if !s.precision.active()
                && let Some(art) = &photo.art
            {
                self.studio.button(
                    ui,
                    "Edit input in image studio",
                    &art.full,
                    studio::Sampling {
                        pitch_mm: Some(
                            s.width_mm / f64::from(art.full.width().max(art.full.height())),
                        ),
                        nm: s.reference_nm(project.nm),
                        title: "Optical input",
                    },
                );
            }
        }
        if s.input.map() {
            self.map_controls(ui, project, assets.map.as_ref().map(|p| p.1.as_ref()));
        }
        let s = &mut project.wave;
        match s.input {
            Input::StokesEmitter | Input::AnalyzerSlide => {}
            Input::Formula => {
                ui.label("Amplitude");
                ui.text_edit_singleline(&mut s.amplitude);
                ui.label("Phase · radians");
                ui.text_edit_singleline(&mut s.phase);
                formula_hint(ui);
            }
            Input::Complex => self.complex_input(ui, project.nm, s),
            v => {
                ui.weak(v.help());
            }
        }
        if s.mode == Mode::Relay && s.input.independent() {
            polarized::controls(ui, s);
        } else if s.mode == Mode::Relay {
            illumination::controls(ui, s, project.nm);
        }
        if s.input != Input::Complex {
            wavelengths(ui, s);
        }
        ui.weak("A photo supplies no measured optical phase or new viewpoint.");
        if s.mode == Mode::Relay && !s.input.independent() {
            self.patch_controls(ui, s);
        }
    }

    fn complex_input(&mut self, ui: &mut Ui, nm: f64, s: &mut Settings) {
        self.import
            .button(ui, "Open optical field…", FIELD_LIMIT, |_, bytes, _| {
                decode(bytes)
            });
        self.import.paste(ui, Media::Field, decode);
        if let Some(field) = &self.complex {
            let g = field.grid();
            ui.label(format!(
                "{}² · {:.3} µm · {:.1} nm",
                g.side(),
                g.pitch_mm() * 1000.,
                g.nm()
            ));
            if s.grid(nm).ok() != Some(g) {
                ui.weak("Reload the field to restore its sampling.");
            }
            ui.add(Slider::new(&mut s.analyzer, -90.0..=90.).text("Project Jones °"));
            ui.weak("The scalar relay takes the field projected onto this axis.");
        }
    }

    fn sampling(&self, ui: &mut Ui, project: &mut Project) {
        let s = &mut project.wave;
        ui.strong("Sampling");
        ui.add_enabled_ui(s.input != Input::Complex, |ui| {
            if !s.rgb {
                ui.add(Slider::new(&mut project.nm, 380.0..=780.).text("λ · nm"));
            }
            number(
                ui,
                "Object width",
                &mut s.width_mm,
                0.001..=1000.,
                " mm",
                0.01,
            );
            ui.horizontal_wrapped(|ui| {
                ui.label("Grid");
                for n in [64, 128, 256, 512, 1024] {
                    if ui
                        .selectable_value(&mut s.samples, n, n.to_string())
                        .clicked()
                    {
                        s.padding = s.padding.min(1024 / n);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Padding");
                for n in [1, 2, 4] {
                    if s.samples * n <= 1024 {
                        ui.selectable_value(&mut s.padding, n, format!("{n}×"));
                    }
                }
            });
        });
        if let Ok(g) = s.grid(s.reference_nm(project.nm)) {
            ui.weak(format!(
                "{}² FFT · Δx {:.3} µm · Nyquist {:.1} lp/mm",
                g.side(),
                g.pitch_mm() * 1000.,
                0.5 / g.pitch_mm()
            ));
        }
        ui.collapsing("Display exposure", |ui| {
            ui.checkbox(&mut s.normalize, "Normalize output peak");
            ui.add(Slider::new(&mut s.exposure, -8.0..=24.).text("EV"));
            ui.add(Slider::new(&mut s.log_span, 1.0..=14.).text("Log decades"));
            ui.weak("Only display images and PNG exports use these settings.");
        });
    }

    fn patch_controls(&mut self, ui: &mut Ui, s: &mut Settings) {
        ui.separator();
        let Some(region) = s.patch else {
            ui.weak("Drag over a texture in Input to locate its Fourier peaks.");
            return;
        };
        ui.label(format!(
            "Patch · {:.3} × {:.3} mm",
            region.size_mm[0], region.size_mm[1]
        ));
        if let Some(result) = self.job.result.as_ref().filter(|_| !self.job.busy)
            && let Some(freq) = result.peak
        {
            ui.label(format!("Peak ({:+.2}, {:+.2}) lp/mm", freq[0], freq[1]));
            if s.illumination.extended() {
                ui.weak("Guide rings mark the object's unilluminated spectrum. Each source direction shifts this pair.");
            }
            let scale = result.central_nm * 1e-6 * s.relay.lenses[0].focal(result.central_nm);
            ui.horizontal_wrapped(|ui| {
                for (reject, label) in [(true, "Suppress"), (false, "Isolate")] {
                    if ui.button(label).clicked() {
                        s.mask.select_peak(
                            freq.map(|v| v * scale),
                            1.5 * scale / region.size_mm[0].min(region.size_mm[1]),
                            reject,
                        );
                        self.panel = Pane::Mask;
                    }
                }
            });
        } else {
            ui.weak("Looking for periodic structure in the patch…");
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
            }
            if ui.small_button("Clear patch").clicked() {
                s.patch = None;
            }
        });
    }

    fn optics(&mut self, ui: &mut Ui, project: &mut Project) {
        let s = &mut project.wave;
        ui.strong("Relay model");
        ui.horizontal_wrapped(|ui| {
            for (v, title) in [
                (Model::Ideal, "Ideal FFT"),
                (Model::Fresnel, "Fresnel"),
                (Model::Angular, "Angular"),
                (Model::BandLimited, "Band-limited"),
            ] {
                ui.selectable_value(&mut s.relay.model, v, title);
            }
        });
        let general = s.relay.model != Model::Ideal;
        ui.weak(if general {"Explicit free-space steps through finite paraxial lenses. The mask is at its actual axial position."}
            else {"Infinite thin lenses at the exact focal distances. The image inverts in both axes."});
        let nm = s.reference_nm(project.nm);
        ui.label(format!(
            "Signed magnification {:+.3}×",
            s.relay.magnification(nm)
        ));
        for (i, l) in s.relay.lenses.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.separator();
                ui.strong(format!("Lens {}", i + 1));
                number(
                    ui,
                    "Focal length",
                    &mut l.focal_mm,
                    0.01..=10000.,
                    " mm",
                    0.25,
                );
                number(
                    ui,
                    "Δf/f per 100 nm",
                    &mut l.dispersion,
                    -0.2..=0.2,
                    "",
                    0.001,
                );
                if general {
                    number(
                        ui,
                        "Clear radius",
                        &mut l.radius_mm,
                        0.001..=5000.,
                        " mm",
                        0.01,
                    );
                    for k in 0..2 {
                        number(
                            ui,
                            ["Shift X", "Shift Y"][k],
                            &mut l.center_mm[k],
                            -100.0..=100.,
                            " mm",
                            0.001,
                        );
                        number(
                            ui,
                            ["Before · Δz", "After · Δz"][k],
                            &mut l.offsets_mm[k],
                            -l.focal_mm + 1e-5..=1000.,
                            " mm",
                            0.1,
                        );
                    }
                    aberrations(ui, &mut l.aberration);
                }
            });
        }
        if general && ui.button("Balance sampling for lens 1").clicked() {
            let n = (s.samples * s.padding) as f64;
            s.width_mm = (s.relay.lenses[0].focal(nm) * nm * 1e-6 / n).sqrt() * s.samples as f64;
        }
        ui.separator();
        self.link_controls(ui, project);
    }

    fn measure(&mut self, ui: &mut Ui, s: &Settings, save: &mut ToolExport) {
        let Some(result) = self.job.result.as_ref() else {
            ui.label("Waiting for a field.");
            return;
        };
        let view = self.display.focus;
        let Some(tile) = result.tile(view) else {
            ui.label("Choose a visible plane.");
            return;
        };
        let Some(data) = result.plane(view.plane()) else {
            return;
        };
        let g = tile.grid;
        ui.strong(result.title(view));
        ui.label(if matches!(view.plane(), Plane::Otf | Plane::Spatial) {
            format!("Δf {:.3} lp/mm", g.pitch_mm())
        } else {
            format!(
                "Δx {:.4} µm · {:.3} mm wide",
                g.pitch_mm() * 1000.,
                g.span_mm()
            )
        });
        let index = self
            .display
            .probe(view, g)
            .unwrap_or(g.size() / 2 + g.side() / 2);
        readout(ui, result, view, index, s);
        ui.separator();
        self.display.cuts(ui, result, view, data, index);
        ui.add_enabled_ui(self.job.exportable(s), |ui| {
            self.studio.button(ui,"Edit in image studio",&tile.pixels,studio::Sampling {
                pitch_mm: (!matches!(view.plane(),Plane::Otf | Plane::Spatial)).then_some(g.pitch_mm()),
                nm:g.nm(),
                title:result.title(view)
            });
            let pixels = tile.pixels.clone();
            save.png_export(ui, "optical-view.png", move |_| Ok((*pixels).clone()));
            if ui.button("Copy view").clicked() {
                ui.ctx()
                    .copy_image(egui::ColorImage::from_rgba_unmultiplied(
                        [g.side(); 2],
                        &tile.pixels,
                    ));
            }
            if view.plane()==Plane::Output && let Some(detector)=&result.output_light {
                let map=detector.map.clone();
                map.exchange(ui,save,"detector.lscstokes");
                save.export_status(ui,&["detector.lscstokes"]);
                if ui.button("Use detector as bench source").clicked() { self.transfer=true; }
                ui.weak("Linear I, Q, U and V at the detector before any viewing analyzer. Includes padding, pitch and wavelengths.");
            }
            if result.exportable_plane(view) {
                let data = data.clone();
                Media::Field.offer(ui,save,"plane.lscfield", g.size()*32+archive::MAX_PREFIX,move || data.encode(view.plane()));
                save.export_status(ui, &["plane.lscfield"]);
                ui.weak("Export retains complex amplitude, phase, pitch and wavelength.");
            }
        });
    }
}

pub(super) fn readout(ui: &mut Ui, r: &ResultSet, view: View, i: usize, s: &Settings) {
    let Some(data) = r.plane(view.plane()) else {
        return;
    };
    let g = data.field().grid();
    let Some(&v) = data.component(r.p_component).samples().get(i) else {
        return;
    };
    let [x, y] = g.xy(i);
    let unit = if matches!(view.plane(), Plane::Otf | Plane::Spatial) {
        "lp/mm"
    } else {
        "mm"
    };
    ui.monospace(format!("({x:+.4}, {y:+.4}) {unit}"));
    if view.fourier() {
        let scale = g.wavelength_mm() * s.relay.lenses[0].focal(g.nm());
        let label = if s.relay.model == Model::Ideal {
            ""
        } else {
            "nominal "
        };
        ui.label(format!(
            "{label}({:+.2}, {:+.2}) lp/mm",
            x / scale,
            y / scale
        ));
    }
    if view == View::Difference {
        if let Some(delta) = r.difference.get(i) {
            ui.monospace(format!("|ΔI| {delta:.6}"));
        }
        return;
    }
    if view.plane() == Plane::Output
        && let Some(intensity) = r.detected.get(i)
    {
        ui.label(format!("Detected I {intensity:.6}"));
    }
    describe_sample(ui, r, view, v, g);
    if matches!(data.as_ref(), process::Data::Jones(_))
        || (r.emitter.is_some() && matches!(view.plane(), Plane::Object | Plane::Output))
    {
        if r.emitter.is_some() && view.plane() == Plane::Output {
            ui.weak("Simulated Stokes before viewing analyzer");
        }
        let [i, q, u, v] = r.observed(view.plane(), i);
        let light = super::super::light::Stokes { i, q, u, v };
        super::super::polarization::state(ui, light);
        super::super::polarization::graphics(ui, light, None);
    }
}

fn formula_hint(ui: &mut Ui) {
    ui.weak("x, y, r in mm · theta in radians · nm for wavelength. Use sin, cos, exp, atan2, sqrt, min, max, clamp and ^.");
}

fn preset(m: &mut Mask, pitch: f64) {
    m.center_mm = [0.; 2];
    m.radius_mm = pitch
        * match m.preset {
            Preset::DarkField | Preset::PhaseContrast => 1.6,
            Preset::Notch | Preset::Isolate => 3.,
            _ => 24.,
        };
    if matches!(m.preset, Preset::Notch | Preset::Isolate) {
        m.center_mm = [24. * pitch, 0.];
    }
    m.width_mm = 8. * pitch;
    m.feather_mm = pitch * 0.5;
}

fn mask_fields(ui: &mut Ui, m: &mut Mask, units: Units) {
    use Preset::*;
    match m.preset {
        Formula => {
            ui.label("Amplitude · 0 to 1");
            ui.text_edit_singleline(&mut m.amplitude_expr);
            ui.label("Phase · radians");
            ui.text_edit_singleline(&mut m.phase_expr);
            formula_hint(ui);
        }
        Clear | Matched | PhaseOnly | AmplitudeOnly => {}
        Vortex => {
            ui.add(Slider::new(&mut m.charge, -12..=12).text("Charge"));
        }
        _ => {
            if m.preset != Knife {
                units.length(ui, "Radius", &mut m.radius_mm, false);
            }
            if matches!(m.preset, BandPass | BandStop | Directional) {
                units.length(ui, "Band width", &mut m.width_mm, false);
            }
            if matches!(m.preset, Directional | Derivative | Knife) {
                ui.add(Slider::new(&mut m.angle_deg, -180.0..=180.).text("Angle °"));
            }
            if m.preset == PhaseContrast {
                ui.add(Slider::new(&mut m.phase_deg, -180.0..=180.).text("Phase °"));
            }
            if !matches!(m.preset, Derivative | Laplacian) {
                units.length(ui, "Feather", &mut m.feather_mm, true);
            }
        }
    }
    if m.preset != Clear && !m.preset.adaptive() {
        units.coordinate(ui, &mut m.center_mm);
    }
    ui.add(Slider::new(&mut m.transmission, 0.0..=1.).text("Amplitude gain"));
}

pub(super) fn aberrations(ui: &mut Ui, ab: &mut Aberration) {
    ui.collapsing("Wavefront · Zernike OPD", |ui| {
        ui.weak("Micrometers RMS on the clear unit disk. Noll modes 1–15.");
        for (label, value) in LABELS.iter().zip(&mut ab.0) {
            number(ui, label, value, -100.0..=100., " µm", 0.002);
        }
        if ui.small_button("Flat wavefront").clicked() {
            *ab = Aberration::default();
        }
    });
}

fn wavelengths(ui: &mut Ui, s: &mut Settings) {
    ui.checkbox(&mut s.rgb, "Three wavelengths · RGB");
    if !s.rgb {
        return;
    }
    ui.weak("Independent intensities. Green sets the detector grid, phase and mask views.");
    ui.collapsing("Spectral samples", |ui| {
        for (value, channel) in s.wavelengths.iter_mut().zip(["Red", "Green", "Blue"]) {
            ui.add(Slider::new(value, 380.0..=780.).text(channel).suffix(" nm"));
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("650 / 550 / 450").clicked() {
                s.wavelengths = Settings::default().wavelengths;
            }
            if ui.button("Bench RGB").clicked() {
                s.wavelengths = super::super::plate::RGB;
            }
        });
    });
}

impl ResultSet {
    pub(super) fn has_phase(&self, view: View) -> bool {
        (self.vector || self.coherent || matches!(view.plane(), Plane::Mask | Plane::Otf))
            && view.plane() != Plane::Psf
            && view != View::Difference
            && (view.plane() != Plane::Output || self.coherent)
    }
    pub(super) fn exportable_plane(&self, view: View) -> bool {
        self.has_phase(view)
            && !matches!(view.plane(), Plane::Otf | Plane::Spatial)
            && (self.vector || self.coherent || view.plane() == Plane::Mask)
    }
}

fn describe_sample(ui: &mut Ui, r: &ResultSet, view: View, v: C, g: Grid) {
    match view.plane() {
        Plane::Psf => {
            ui.monospace(format!("PSF {:.6}", v.re));
        }
        Plane::Otf => {
            ui.monospace(format!("OTF {:.5} {:+.5}i", v.re, v.im));
            ui.monospace(format!("MTF {:.5} · φ {:+.3} rad", v.norm(), v.arg()));
        }
        _ if !r.has_phase(view) => {
            if view.plane() != Plane::Output {
                ui.monospace(format!("Mean I {:.6}", v.norm_sqr()));
            }
            ui.weak("Incoherent sum · no single field phase");
        }
        _ if v.norm_sqr() < 1e-24 => {
            ui.weak("Zero amplitude · undefined phase");
        }
        _ => {
            ui.monospace(format!("|E| {:.5} · φ {:+.3} rad", v.norm(), v.arg()));
            if view.phase() {
                ui.weak(format!(
                    "Wrapped OPD {:+.1} nm",
                    v.arg() / std::f64::consts::TAU * g.nm()
                ));
            }
        }
    }
}

impl display::Display {
    fn cuts(
        &mut self,
        ui: &mut Ui,
        result: &ResultSet,
        view: View,
        data: &process::Data,
        index: usize,
    ) {
        use super::super::imaging::plots::{AQUA, Chart, GOLD};
        let g = data.field().grid();
        let row = index / g.side() * g.side();
        let intensity = (row..row + g.side())
            .map(|i| match view.plane() {
                _ if view == View::Difference => f64::from(result.difference[i]),
                Plane::Output => result.detected[i],
                Plane::Psf => data.field().samples()[i].re,
                Plane::Otf => data.field().samples()[i].norm(),
                _ => data.stokes(i)[0],
            })
            .collect();
        let span = g.span_mm() * 0.5;
        let range = [-span, span - g.pitch_mm()];
        let [x, y] = g.xy(index);
        let unit = if matches!(view.plane(), Plane::Otf | Plane::Spatial) {
            "lp/mm"
        } else {
            "mm"
        };
        let title = match view {
            View::Difference => "Absolute difference",
            View::Mtf | View::Ptf => "Modulation",
            _ => "Intensity",
        };
        let chart = |title, color, values| Chart {
            title,
            x: unit,
            range,
            cursor: Some(x),
            lines: vec![(color, "", values)],
        };
        let mut moved = chart(title, GOLD, intensity).draw_scrub(ui, 144.);
        if result.has_phase(view) {
            ui.checkbox(&mut self.unwrap, "Unwrap phase across this row");
            let cut = data
                .component(result.p_component)
                .phase_cut(index / g.side(), self.unwrap);
            moved = chart("Phase · radians", AQUA, cut)
                .draw_scrub(ui, 158.)
                .or(moved);
        }
        if let Some(value) = moved {
            self.sample = Some((view, [value, y]));
        }
    }
}

fn lesson(preset: Preset) -> &'static str {
    use Preset::*;
    match preset {
        Clear => "Drag on the bright spectrum to block a pattern, or insert a filter above.",
        LowPass => "Open the central hole to admit finer detail. Close it to soften the image.",
        HighPass => {
            "A central obstruction removes broad shading. Increase it to isolate fine detail."
        }
        BandPass => "An open ring keeps a range of texture sizes in every direction.",
        BandStop => "An opaque ring removes a range of texture sizes.",
        Directional => {
            "The slit passes frequencies along its axis. Rotate it to reveal perpendicular edges."
        }
        Derivative => {
            "A signed amplitude ramp and quarter-cycle phase differentiate the field along the chosen axis."
        }
        Laplacian => "A quadratic radial ramp differentiates twice and emphasizes narrow edges.",
        Notch => {
            "Block both peaks of a repeating pattern. Drag over the texture in Input to locate them."
        }
        Isolate => "Pass one pair of peaks to see the pattern they contribute to the image.",
        Sharpen => "Attenuate the center to increase fine detail relative to the background.",
        DarkField => {
            "Stop the direct beam. Scattered light from fine structure reaches the detector."
        }
        PhaseContrast => {
            "Rotate the phase of the direct beam to turn phase variations into brightness."
        }
        Vortex => {
            "Phase winds around the center. Change the charge to explore phase singularities."
        }
        PhaseOnly => {
            "Equalize bright spectral amplitudes at one millionth of the peak while keeping phase."
        }
        AmplitudeOnly => {
            "Cancel spectral phase and keep amplitudes. Position information disappears."
        }
        Matched => {
            "Use the conjugate spectrum of a patch. Without a patch the result is autocorrelation."
        }
        Knife => "Slide one edge past the direct beam to show gradients in transparent objects.",
        Formula => "Write a passive transmission. Amplitude clamps to 0–1 and phase is in radians.",
    }
}
