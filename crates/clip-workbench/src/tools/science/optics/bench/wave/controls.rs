//! Controls for physical illumination, the two-lens relay and mask settings.
mod etalon;
mod experiment;
mod illumination;
mod link;
mod object;
mod polarized;
mod scale;
mod texture;
mod tutorial;
use super::{
    display::View,
    process::{Plane, ResultSet},
    *,
};
use clip_optics::pupil::{Aberration, LABELS};
use egui::{ComboBox, DragValue, Slider};
pub(super) use link::Link;
pub(super) use object::ObjectLayer;
pub(super) use scale::Units;
pub(super) use tutorial::Guide;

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
            Self::Point => {
                "One coherent on-axis sample with unit integrated power. The ideal first lens illuminates every Fourier pixel equally."
            }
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
                Input::Point,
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
        s.guide = None;
    }
}

impl Lab {
    pub(in super::super) fn suspend(&mut self) {
        self.job.suspend();
        self.native.cancel();
        self.design.cancel();
        self.frequency.suspend();
    }
    pub(in super::super) fn reset_view(&mut self) {
        self.camera_plate = None;
        self.mask_import = Default::default();
        self.mask_input = Default::default();
        self.job = Default::default();
        self.tuner = Default::default();
        self.native = Default::default();
        self.link = None;
        self.link_error = None;
        self.editor = Default::default();
        self.object = Default::default();
        self.frequency = Default::default();
        self.design = Default::default();
        self.display = Default::default();
    }

    fn mode_picker(&mut self, ui: &mut Ui, s: &mut Settings) {
        let mode = s.mode;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut s.mode, Mode::Relay, "4f processor");
            ui.selectable_value(&mut s.mode, Mode::Experiment, "Experiments");
            ui.selectable_value(&mut s.mode, Mode::Train, "Bench");
        });
        if mode != s.mode {
            self.panel = Pane::Mask;
            self.animate = false;
            self.display = Default::default();
            if s.mode != Mode::Relay {
                self.display.focus = View::Output;
            }
        }
    }

    fn relay_tabs(&mut self, ui: &mut Ui, s: &Settings) {
        let title = if s.object_mask.is_clear() {
            "Draw input"
        } else {
            "Draw input · on"
        };
        if ui
            .selectable_value(&mut self.panel, Pane::Object, title)
            .on_hover_text("Paint an amplitude or phase transparency directly on the input")
            .clicked()
        {
            self.display.focus = View::Input;
        }
        if ui
            .selectable_value(&mut self.panel, Pane::Explore, "Frequencies")
            .on_hover_text("Check the contribution of a region without changing the mask")
            .clicked()
        {
            self.open_frequencies();
        }
        ui.selectable_value(&mut self.panel, Pane::Design, "Design phase")
            .on_hover_text("Draw a detector image and find a phase-only plate that produces it.");
    }

    fn navigation(&mut self, ui: &mut Ui, s: &mut Settings) {
        self.mode_picker(ui, s);
        let relay = s.mode == Mode::Relay;
        let native = relay && (s.input.photo() || s.input.map());
        let available = match self.panel {
            Pane::Native => native,
            Pane::Object | Pane::Explore | Pane::Design => relay,
            _ => true,
        };
        if !available {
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
            if relay {
                self.relay_tabs(ui, s);
                ui.add_enabled_ui(native, |ui| {
                    ui.selectable_value(&mut self.panel, Pane::Native, "Render")
                        .on_hover_text("Render at the original photograph size")
                        .on_disabled_hover_text(
                            "Load a Photo or Stokes map input to enable full-resolution rendering.",
                        );
                });
            }
        });
        if self.panel != Pane::Design {
            self.design.cancel();
        }
        if self.panel != Pane::Explore {
            self.frequency.suspend();
            if self.display.focus.contribution() {
                self.display.focus = View::Output;
            }
        }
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
        self.navigation(ui, &mut project.wave);
        let relay = project.wave.mode == Mode::Relay;
        ui.separator();
        ui.push_id(self.panel as u8, |ui| match self.panel {
            Pane::Mask if project.wave.mode == Mode::Train => self.train_controls(ui, project),
            Pane::Mask if !relay => self.experiment_controls(ui, project),
            Pane::Optics if !relay => self.beam(ui, &mut project.wave),
            Pane::Mask => self.mask(ui, project, item, save),
            Pane::Object => self.object.controls(ui, &mut project.wave),
            Pane::Explore => self.explore_controls(ui, project, save, assets),
            Pane::Design => self.design_controls(ui, project, photo, item, assets, save),
            Pane::Light => self.light(ui, project, photo, item, assets),
            Pane::Optics => self.optics(ui, project),
            Pane::Measure => self.measure(ui, project, save, assets),
            Pane::Native => self
                .native
                .controls(ui, project, assets, save, &mut self.studio),
        });
        ui.separator();
        self.studio.resume(ui);
        self.sampling(ui, project);
    }

    fn mask_preset(&self, ui: &mut Ui, m: &mut Mask) {
        let picker_label = ui.strong("Fourier plane");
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
    }

    fn mask(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        item: Option<&crate::ClipItem>,
        save: &mut ToolExport,
    ) {
        let s = &mut p.wave;
        self.tutorial(ui, s, p.nm);
        let nm = s.reference_nm(p.nm);
        if s.input.independent() || s.jones_relay() {
            self.pupil_pattern(ui, s, nm);
        }
        if s.patch.is_some() && !s.input.independent() {
            self.patch_controls(ui, s);
            ui.separator();
        }
        let offer_patch = s.patch.is_none() && s.coherence() > 0.;
        let preset_name = s.mask.preset.name().to_owned();
        super::super::section(
            ui,
            "wave-mask-section",
            "Mask & filter",
            &preset_name,
            s.mask.preset != Preset::Clear,
            true,
            |ui| {
                let m = &mut s.mask;
                self.mask_preset(ui, m);
                if offer_patch {
                    ui.weak("Drag a box in Input to find repeated textures.");
                }
                let units = Units::picker(ui, &mut self.spatial, s.relay, nm);
                mask_fields(ui, m, units);
                self.mask_presets(ui, s);
                ui.collapsing("Mask files", |ui| {
                    self.mask_files(ui, s, save);
                });
                ui.collapsing("Image mask", |ui| {
                    self.image_controls(ui, s, item, nm, units)
                });
                if self.editor.tool == editor::Tool::Plate
                    && (s.image_plate.is_none() || s.image_mask == ImageMask::Off)
                {
                    self.editor.tool = editor::Tool::Inspect;
                }
                ui.separator();
                self.editor.controls(ui, &mut s.mask, units, false);
            },
        );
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
        if s.mode == Mode::Relay {
            self.relay_light(ui, s, project.nm);
        }
        if s.input != Input::Complex {
            wavelengths(ui, s);
        }
        ui.weak("A photo supplies no measured optical phase or new viewpoint.");
    }

    fn relay_light(&mut self, ui: &mut Ui, s: &mut Settings, nm: f64) {
        if !s.input.independent() {
            polarized::illumination(ui, s);
            illumination::controls(ui, s, nm);
        }
        ensemble::controls(ui, s);
        if s.input.independent() || s.jones_relay() {
            polarized::controls(ui, s, nm);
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
            if s.mode == Mode::Relay && !s.jones_relay() {
                ui.add(Slider::new(&mut s.analyzer, -90.0..=90.).text("Project Jones °"));
                ui.weak("The scalar relay takes the field projected onto this axis.");
            }
        }
    }

    fn sampling(&self, ui: &mut Ui, project: &mut Project) {
        let s = &mut project.wave;
        let summary = format!(
            "{}² · {:.2} mm · {:.0} nm",
            s.samples * s.padding,
            s.width_mm,
            s.reference_nm(project.nm)
        );
        super::super::section(
            ui,
            "wave-sampling",
            "Sampling",
            &summary,
            false,
            false,
            |ui| {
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
            },
        );
    }

    fn optics(&mut self, ui: &mut Ui, project: &mut Project) {
        let s = &mut project.wave;
        let model_label = match s.relay.model {
            Model::Ideal => "Ideal FFT",
            Model::Fresnel => "Fresnel",
            Model::Angular => "Angular",
            Model::BandLimited => "Band-limited",
        };
        let nm = s.reference_nm(project.nm);
        let mag = s.relay.magnification(nm);
        let general = s.relay.model != Model::Ideal;
        super::super::section(
            ui,
            "wave-relay-model",
            "Relay model",
            &format!("{model_label} · {mag:+.2}×"),
            general,
            true,
            |ui| {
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
                ui.weak(if general {
                    "Explicit free-space steps through finite paraxial lenses. The mask is at its actual axial position."
                } else {
                    "Infinite thin lenses at the exact focal distances. The image inverts in both axes."
                });
                ui.label(format!("Signed magnification {mag:+.3}×"));
            },
        );
        for (i, l) in s.relay.lenses.iter_mut().enumerate() {
            super::super::section(
                ui,
                ("wave-lens", i),
                &format!("Lens {}", i + 1),
                &format!("{:.1} mm", l.focal_mm),
                false,
                true,
                |ui| {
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
                },
            );
        }
        if general && ui.button("Balance sampling for lens 1").clicked() {
            let n = (s.samples * s.padding) as f64;
            s.width_mm = (s.relay.lenses[0].focal(nm) * nm * 1e-6 / n).sqrt() * s.samples as f64;
        }
        ui.separator();
        self.link_controls(ui, project);
    }

    fn measure(&mut self, ui: &mut Ui, project: &Project, save: &mut ToolExport, assets: &Assets) {
        let s = &project.wave;
        let Some(result) = self.job.result.as_ref() else {
            ui.label("Waiting for a field.");
            return;
        };
        if self.display.focus.fourier() && result.tile(View::Filtered).is_some() {
            self.display.mask_side(ui);
        }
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
        if view != View::PupilAxes
            && let Some(at) = self.display.profile.draw(ui, result, view, data, index)
        {
            self.display.sample = Some((view, at));
        }
        ui.add_enabled_ui(self.job.current(project,assets), |ui| {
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

impl display::Display {
    fn mask_side(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (view, label) in [(View::Log, "Before mask"), (View::Filtered, "After mask")] {
                let selected = self.focus.plane() == view.plane();
                if ui.selectable_label(selected, label).clicked() {
                    self.focus = view;
                    self.spectrum = view;
                }
            }
        });
    }
}

fn throughput(ui: &mut Ui, r: &ResultSet, i: usize) {
    let before = r.observed(Plane::Spectrum, i)[0];
    if before > 0. {
        let after = r.observed(Plane::Filtered, i)[0];
        ui.monospace(format!("Local I  {before:.4e} → {after:.4e}"));
        ui.label(format!("Mask transmits {:.3}% here", 100. * after / before));
    } else {
        ui.weak("No incident light here");
    }
}

fn coordinates(ui: &mut Ui, view: View, i: usize, g: Grid, s: &Settings) {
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
}

fn detector_sample(ui: &mut Ui, r: &ResultSet, view: View, i: usize) {
    if view == View::Difference {
        if let Some(delta) = r.difference.get(i) {
            ui.monospace(format!("|ΔI| {delta:.6}"));
        }
        return;
    }
    if let Some(error) = &r.uncertainty {
        error.readout(
            ui,
            i,
            r.observed(Plane::Output, i)[0],
            view == View::SamplingError,
        );
    }
    if let Some(intensity) = r.detected.get(i) {
        ui.label(format!("Detected I {intensity:.6}"));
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
    coordinates(ui, view, i, g, s);
    if view.fourier() {
        throughput(ui, r, i);
    }
    if view == View::PupilAxes
        && let Some(pupil) = r.patterned
    {
        polarized::local_axis(ui, pupil.axes(data.field())(i));
        return;
    }
    if view.plane() == Plane::Output {
        detector_sample(ui, r, view, i);
        if matches!(view, View::SamplingError | View::Difference) {
            return;
        }
    }
    if matches!(data.as_ref(), process::Data::Jones(_)) && r.has_phase(view) {
        ui.weak(if r.p_component {
            "P component"
        } else {
            "S component"
        });
    }
    describe_sample(ui, r, view, v, g);
    if matches!(data.as_ref(), process::Data::Jones(_)) || r.output_light.is_some() {
        polarized::beam_state(ui, r, view.plane(), i);
    }
}

fn formula_hint(ui: &mut Ui) {
    ui.weak("x, y, r in mm · theta in radians · nm for wavelength. Use sin, cos, exp, atan2, sqrt, min, max, clamp and ^.");
}

fn preset(m: &mut Mask, pitch: f64) {
    m.center_mm = [0.; 2];
    m.pair_origin_mm = [0.; 2];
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
    if matches!(m.preset, Preset::Notch | Preset::Isolate) {
        ui.collapsing("Midpoint of pair", |ui| {
            units.coordinate(ui, &mut m.pair_origin_mm);
        });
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
        (self.vector
            || self.coherent
            || matches!(view.plane(), Plane::Mask | Plane::Transparency | Plane::Otf))
            && view.plane() != Plane::Psf
            && view != View::PupilAxes
            && !matches!(view, View::Difference | View::SamplingError)
            && (view.plane() != Plane::Output || self.coherent)
    }
    pub(super) fn exportable_plane(&self, view: View) -> bool {
        self.has_phase(view)
            && !(self.axis_drawing() && view.plane() == Plane::Mask)
            && !matches!(view.plane(), Plane::Otf | Plane::Spatial)
            && (self.vector
                || self.coherent
                || matches!(view.plane(), Plane::Mask | Plane::Transparency))
    }
}

fn describe_sample(ui: &mut Ui, r: &ResultSet, view: View, v: C, g: Grid) {
    match view.plane() {
        Plane::Mask if r.axis_drawing() => {
            ui.monospace(format!("Amplitude {:.5}", v.norm()));
            if v.norm_sqr() > 1e-24 {
                ui.label(format!("Axis offset {:+.2}°", 0.5 * v.arg().to_degrees()));
            }
        }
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
