//! A single strike, recorded before spill, strip EQ and faders. The audio
//! callback only queues scalar samples. Plotting and FFTs run here.
use super::super::spectrum;
use super::*;
use little_clip_core::engineering::analysis::SpectrumWindow;
use sound::{HIT_SAMPLES, Reading, Trace};
mod decay;
mod matching;
mod pair;
mod reference;
mod resonance;
use voice::RATE;

// Keep only the plotted frequencies and strengths. Holding a full Voice
// here would also pin the cymbal mesh, contacts and microphone projections.
#[derive(Default)]
pub(super) struct Resonances {
    input: Option<(usize, Piece, u64)>,
    bars: Vec<(f32, f32)>,
}

impl Resonances {
    pub fn bars(
        &mut self,
        id: usize,
        piece: Piece,
        plate: Option<&std::sync::Arc<surface::construction::Solution>>,
    ) -> &[(f32, f32)] {
        let serial = plate.map_or(0, |s| s.serial);
        let piece = plate.map_or(piece, |s| s.voicing(piece));
        if !self
            .input
            .as_ref()
            .is_some_and(|(i, p, old)| *i == id && *old == serial && piece.same_construction(p))
        {
            let voice = voice::Voice::built(id, piece, plate.cloned());
            self.bars.clear();
            self.bars.extend(voice.modes());
            self.input = Some((id, piece, serial));
        }
        &self.bars
    }
}

// A strike from rest depends on the contact and pickup, not the running
// pattern, output protection, or any controls downstream of the close pair.
#[derive(PartialEq)]
struct Trial {
    id: usize,
    action: Action,
    angle: f32,
    grip: u8,
    direct: Option<ClosePath>,
}

#[derive(PartialEq)]
struct ClosePath {
    bounds: placement::Bounds,
    position: [f32; 2],
    stand: placement::Stand,
    surfaces: (
        acoustics::Quality,
        [acoustics::Material; 6],
        Option<acoustics::Rug>,
    ),
}

impl Trial {
    fn new(k: &Kit, play: &Play) -> Self {
        let id = play.selected;
        Self {
            id,
            action: play.repeat(),
            angle: play.angle[id],
            grip: play.grips[id],
            direct: (!play.bypass_mics).then(|| ClosePath {
                bounds: placement::Bounds::new(k),
                position: k.positions.0[id],
                stand: k.placement.stands[id],
                surfaces: k.space.treatment.surfaces(),
            }),
        }
    }
}

#[derive(Default, Clone)]
struct Hit {
    instrument: Option<&'static str>,
    raw: bool,
    tuning: f32,
    partials: Vec<f32>,
    target: usize,
    id: usize,
    serial: u32,
    recording: Option<reference::Recording>,
    wave: Vec<f32>,
    // Preserve sound beyond the FFT window for listening, including
    // the remainder of a short strike between powers of two.
    sustain: Vec<f32>,
    pair: Vec<[f32; 2]>,
    tail: decay::Tail,
    contact: Vec<f32>,
    bins: Vec<f32>,
    peak: Option<(f32, f32)>,
    amplitude: f32,
}

impl Hit {
    fn extend(&mut self, id: usize, serial: u32, tick: u32, sample: f32) {
        if self.id == id
            && self.serial == serial
            && self.wave.len() + self.sustain.len() + 1 == tick as usize
        {
            self.sustain.push(sample);
        }
    }

    fn measure(&mut self, plan: &mut meter::Plan) {
        // Keep quiet captures clear of the transform's numerical floor.
        // Restore absolute levels before storing any measurement.
        self.amplitude = self.wave.iter().map(|v| v.abs()).fold(0., f32::max);
        let divisor = self.amplitude.clamp(1e-5, 1.);
        let samples = self.wave.iter().map(|&v| [v / divisor; 2]).collect();
        let bins = plan.measure(&samples, 1);
        let offset = db(divisor);
        self.peak = spectrum::strongest_peak(&bins, RATE / plan.settings.size as f32)
            .map(|(hz, peak)| (hz, peak + offset))
            .filter(|&(_, peak)| peak > -110.);
        if self.wave.len() >= HIT_SAMPLES {
            self.partials = matching::partials(&bins, RATE / plan.settings.size as f32, offset);
        }
        self.bins = spectrum_row(&bins, RATE as u32);
        for level in &mut self.bins {
            *level += offset;
        }
    }
    fn label(&self) -> &str {
        self.recording
            .as_ref()
            .map_or(self.instrument.unwrap_or(NAMES[self.id]), |r| &r.label)
    }
    fn summary(&self) -> String {
        let source = match (&self.recording, self.raw) {
            (Some(_), _) => "",
            (None, true) => "Raw · ",
            (None, false) => "Mics · ",
        };
        if self.bins.is_empty() {
            return format!("{source}Collecting attack…");
        }
        let Some((hz, level)) = self.peak else {
            return format!("{source}No audible peak");
        };
        format!("{source}{hz:.1} Hz  ·  {level:.1} dBFS")
    }
}

#[derive(Default)]
pub(super) struct Comparison {
    current: Option<Hit>,
    pinned: Option<Hit>,
    pending: Hit,
    show_decay: bool,
    rings: resonance::Check,
    pair_window: pair::Window,
    match_peaks: bool,
    reference: reference::Reference,
    tuner: matching::Tuner,
    follow_pin: bool,
    plans: [Option<meter::Plan>; 5],
}

impl Comparison {
    pub(super) fn stop(&mut self) {
        self.reference.stop();
        self.rings.cancel();
        self.tuner.fit = None;
        self.follow_pin = false;
        self.pending = Hit::default();
    }
    pub(super) fn overlay(&mut self, ui: &Ui, area: Rect, focused: bool) {
        if !focused || !self.rings.visible {
            self.rings.cancel();
        }
        if self.reference.hovering {
            crate::tools::file_input::drop_overlay(ui, area, "Compare a drum recording in Focus");
        }
    }
    pub(super) fn collect(&mut self, id: usize, audio: &mut Audio) {
        while let Some(r) = audio.trace.as_mut().and_then(|q| q.pop().ok()) {
            match r {
                // MIDI can switch pieces after the UI reads its selection.
                // Keep the leading edge of the next piece for the next frame.
                Trace::Attack(attack) => self.ingest(attack),
                Trace::Sustain {
                    id,
                    serial,
                    tick,
                    sample,
                } => {
                    self.extend_audio(id, serial, tick, sample);
                }
                Trace::Level {
                    id: piece,
                    serial,
                    block,
                    rms,
                } => self.level(piece, serial, block, rms),
            }
        }
        if self.current.as_ref().is_some_and(|hit| hit.id != id) {
            self.current = None;
        }
        self.preview(id);
    }

    // Fast pad changes can end an attack before the full 171 ms window.
    // Show the longest complete FFT window available, then refine it.
    fn preview(&mut self, id: usize) {
        let h = &self.pending;
        if h.id != id || h.wave.is_empty() {
            return;
        }
        // A second hit on the same pad must replace the first contact
        // curve immediately, even before its first FFT window is ready.
        if h.wave.len() < 1024 {
            self.current = Some(h.clone());
        } else if !self.current.as_ref().is_some_and(|hit| {
            hit.serial == h.serial && !hit.bins.is_empty() && hit.wave.len() * 2 > h.wave.len()
        }) {
            self.publish(self.pending.clone());
        }
    }

    fn level(&mut self, id: usize, serial: u32, block: usize, rms: f32) {
        if self.pending.id == id && self.pending.serial == serial && !self.pending.wave.is_empty() {
            self.pending.tail.append(block, rms);
        }
        if let Some(hit) = &mut self.current
            && hit.id == id
            && hit.serial == serial
        {
            hit.tail.append(block, rms);
            if self.follow_pin
                && let Some(pin) = &mut self.pinned
            {
                pin.tail.append(block, rms);
            }
        }
    }

    fn extend_audio(&mut self, id: usize, serial: u32, tick: u32, sample: f32) {
        if let Some(hit) = &mut self.current {
            hit.extend(id, serial, tick, sample);
        }
        if self.follow_pin
            && let Some(pin) = &mut self.pinned
        {
            pin.extend(id, serial, tick, sample);
        }
    }

    fn ingest(&mut self, r: Reading) {
        if r.tick == 1 {
            self.follow_pin = false;
            self.reference.player = None;
            if self.pending.id == r.id && r.serial == self.pending.serial.wrapping_add(1) {
                self.finish_hit();
            }
            let h = &mut self.pending;
            h.id = r.id;
            h.instrument = Some(r.instrument);
            h.serial = r.serial;
            h.raw = r.raw;
            h.tuning = r.tuning;
            h.wave.clear();
            h.pair.clear();
            h.amplitude = 0.;
            h.tail = decay::Tail::default();
            h.contact.clear();
        }
        // Pinning while the attack is still in progress freezes the plot,
        // but keep collecting the rest of this hit for playback.
        self.extend_audio(r.id, r.serial, r.tick, r.sample);
        let h = &mut self.pending;
        // A changed selection, dropped packet or retrigger must never
        // splice the end of one event onto the start of another.
        if h.id != r.id || h.serial != r.serial || h.wave.len() + 1 != r.tick as usize {
            return;
        }
        h.amplitude = h.amplitude.max(r.sample.abs());
        h.wave.push(r.sample);
        h.pair.push(r.pair);
        h.contact.push(r.force.max(0.));
        if r.end {
            self.finish_hit();
        }
    }
    fn finish_hit(&mut self) {
        // A roll can retrigger before the full window. Analyze a complete shorter
        // attack window and retain the actual length in the display.
        let len = self.pending.wave.len();
        if len < 1024 {
            return;
        }
        let hit = std::mem::take(&mut self.pending);
        self.publish(hit);
    }
    fn publish(&mut self, mut hit: Hit) {
        let order = hit.wave.len().ilog2() as usize;
        let fft = self.plans[order - 10].get_or_insert_with(|| {
            meter::Plan::new(meter::Transform {
                size: 1 << order,
                window: SpectrumWindow::Hann,
            })
        });
        hit.sustain = hit.wave.split_off(fft.settings.size);
        hit.measure(fft);
        self.current = Some(hit);
    }
    fn toolbar(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(
                self.current.as_ref().is_some_and(|h| !h.bins.is_empty()),
                egui::Button::new("Pin hit"),
            )
            .on_hover_text("Keep this strike in gold while adjusting the kit")
            .clicked()
        {
            self.tuner.fit = None;
            self.reference.stop();
            self.match_peaks = false;
            self.follow_pin = true;
            self.pinned.clone_from(&self.current);
        }
        self.reference.open_button(ui);
        if self.pinned.is_none() {
            ui.weak("or drop a recording to compare");
        }
    }
    fn pinned_bar(&mut self, ui: &mut Ui) {
        let Some(hit) = self.pinned.as_ref() else {
            return;
        };
        let label = hit.label();
        let summary = hit.summary();
        let rec = hit.recording.clone();
        let mut unpin = false;
        ui.horizontal_wrapped(|ui| {
            let name = egui::RichText::new(label).color(trace_color(ui, GOLD));
            ui.add_sized([150., 24.], egui::Label::new(name).truncate())
                .on_hover_text(label);
            ui.colored_label(trace_color(ui, GOLD), summary);
            if let Some(recording) = &rec {
                self.reference.channel(ui, recording);
            }
            if let Some(hit) = &self.pinned {
                self.reference.listen(ui, hit, true);
            }
            ui.checkbox(&mut self.match_peaks, "Match peaks")
                .on_hover_text(
                    "Scale each waveform and spectrum to its own peak. Readouts stay in dBFS.",
                );
            if ui.button("Unpin").clicked() {
                unpin = true;
            }
        });
        if unpin {
            self.reference.stop();
            self.tuner.fit = None;
            self.pinned = None;
            self.match_peaks = false;
            self.follow_pin = false;
        }
    }
    fn traces(&self) -> impl Iterator<Item = (&Hit, Color32)> {
        self.pinned
            .iter()
            .map(|h| (h, GOLD))
            .chain(self.current.iter().map(|h| (h, AQUA)))
    }
    fn contact_header(&self, ui: &mut Ui, n: usize) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Contact  ·  {:.2} ms", n as f32 * 1000. / RATE))
                .on_hover_text("Estimated normal force at the stick, brush or beater. Pedal and side-stick sounds have no tip impact.");
            if let Some(hit) = &self.current {
                let peak = hit.contact.iter().copied().fold(0., f32::max);
                let text = if peak > 0. {
                    let time = hit.contact.iter().filter(|&&x| x > 0.).count() as f32 * 1000. / RATE;
                    let impulse = hit.contact.iter().sum::<f32>() * 1000. / RATE;
                    format!("{}  ·  {time:.2} ms in contact  ·  {impulse:.1} mN·s", peak_force(peak))
                } else {
                    "No tip contact".to_string()
                };
                ui.colored_label(trace_color(ui, AQUA), text);
            }
        });
    }
    fn direct_plot(&mut self, ui: &mut Ui, h: f32, motion: &mut motion::Motion) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.show_decay,false,"Waveform").on_hover_text("Attack from the last strike. Bypass all mics switches the capture source for the next strike.");
            ui.selectable_value(&mut self.show_decay,true,"Decay").on_hover_text("Time since the strike to the last 10 ms block above each threshold, relative to the strongest block. ≥ marks an unfinished tail.");
            if self.show_decay {
                for (hit,ink) in self.traces() {
                    ui.colored_label(trace_color(ui,ink),hit.tail.summary());
                }
            } else if let Some(hit) = &self.current {
                let peak = hit.amplitude;
                ui.colored_label(trace_color(ui,AQUA),format!("{:.1} dBFS peak  ·  {:.0} ms", db(peak), hit.wave.len() as f32 * 1000. / RATE));
            }
        });
        if self.show_decay {
            self.decay_plot(ui, h);
        } else {
            self.timeline(ui, h, false, motion);
        }
    }
    fn timeline(&self, ui: &mut Ui, h: f32, force: bool, motion: &mut motion::Motion) {
        let samples: fn(&Hit) -> &[f32] = if force { |h| &h.contact } else { |h| &h.wave };
        // Resolve short hard-tip contacts without cutting off a soft
        // mallet or the tail of a pinned strike in a comparison.
        let n = if force {
            let last = self
                .traces()
                .filter_map(|(h, _)| h.contact.iter().rposition(|&f| f > 0.))
                .max()
                .unwrap_or(479);
            [24, 48, 96, 240, 480, 960, 2400, 4800, 9600, 16384]
                .into_iter()
                .find(|&end| end > last + 2)
                .unwrap_or(HIT_SAMPLES)
        } else {
            self.traces()
                .map(|(h, _)| h.wave.len())
                .max()
                .unwrap_or(HIT_SAMPLES)
                .max(2)
        };
        let max = self
            .traces()
            .flat_map(|(hit, _)| samples(hit))
            .map(|x| x.abs())
            .fold(1e-6, f32::max);
        if force {
            self.contact_header(ui, n);
        }
        let (rect, _) = graph(ui, h);
        let p = ui.painter_at(rect);
        let plot = rect.shrink(8.);
        let x = |i: usize| plot.left() + plot.width() * i as f32 / (n - 1) as f32;
        let base = if force {
            plot.bottom()
        } else {
            plot.center().y
        };
        let scale = plot.height() / max * if force { 1. } else { 0.5 };
        p.hline(plot.x_range(), base, (1., plot_grid(ui)));
        for (hit, ink) in self.traces() {
            let scale = if self.match_peaks && !force {
                0.5 * plot.height() / hit.amplitude.max(1e-6)
            } else {
                scale
            };
            if samples(hit).is_empty() {
                continue;
            }
            let points = samples(hit)
                .iter()
                .take(n)
                .enumerate()
                .map(|(i, v)| pos2(x(i), base - scale * v))
                .collect();
            p.add(egui::Shape::line(points, (1.3, trace_color(ui, ink))));
        }
        let tick = motion.tick(self.current.as_ref().map(|hit| hit.serial));
        if tick > 0 {
            let response = ui
                .interact(
                    rect,
                    ui.scope_id().with(("strike-time", force)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if let Some(pt) = response.interact_pointer_pos() {
                let sample = egui::remap_clamp(pt.x, plot.x_range(), 1.0..=n as f32);
                motion.seek(sample.round() as u32);
            }
        }
        if tick > 0 && tick <= n {
            p.vline(x(tick - 1), plot.y_range(), (1., ui.visuals().text_color()));
        }
    }
    pub(super) fn spectrum(&mut self, ui: &mut Ui, play: Play, kit: &mut Kit) -> bool {
        let id = play.selected;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Strongest partial").on_hover_text("Raw instrument or close mics before bleed and EQ, as selected at the strike. The graph shows dB relative to each peak when Match peaks is on.");

            if let Some(hit) = &self.current {
                ui.colored_label(trace_color(ui, AQUA), hit.summary());
                self.reference.listen(ui, hit, false);
            } else {
                ui.weak("Strike the surface or press Space");
            }
            ui.separator();
            self.toolbar(ui);
        });
        self.pinned_bar(ui);
        let audition = self.match_controls(ui, play, kit);
        let (r, res) = graph(ui, (ui.available_height() - 5.).max(125.));
        let p = ui.painter_at(r);
        let area = r.shrink2(vec2(38., 17.));
        let y = |v: f32| egui::remap_clamp(v, -96.0..=0., area.bottom()..=area.top());
        let label = |pt, anchor, t: String| {
            p.text(
                pt,
                anchor,
                t,
                FontId::monospace(12.),
                ui.visuals().weak_text_color(),
            );
        };
        for d in [-96, -72, -48, -24, 0] {
            let yy = y(d as f32);
            p.hline(area.x_range(), yy, (1., plot_grid(ui)));
            label(
                pos2(area.left() - 4., yy),
                Align2::RIGHT_CENTER,
                d.to_string(),
            );
        }
        for hz in [
            20f32, 50., 100., 200., 500., 1000., 2000., 5000., 10000., 20000.,
        ] {
            let x = area.left() + area.width() * (hz / 20.).log10() / 3.;
            p.vline(x, area.y_range(), (1., plot_grid(ui)));
            label(pos2(x, r.bottom()), Align2::CENTER_BOTTOM, format!("{hz}"));
        }
        for (hit, ink) in self.traces() {
            if hit.bins.is_empty() {
                continue;
            }
            let reference = if self.match_peaks {
                hit.peak.map_or(0., |(_, level)| level)
            } else {
                0.
            };
            let points = hit
                .bins
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    pos2(
                        area.left() + area.width() * (i as f32 + 0.5) / hit.bins.len() as f32,
                        y(v - reference),
                    )
                })
                .collect();
            p.add(egui::Shape::line(points, (1.5, trace_color(ui, ink))));
        }
        if kit.pieces[id].build.is_none()
            && !metal(kit.role(id))
            && let Some(hz) = self.pinned.as_ref().and_then(|h| h.partials.get(h.target))
        {
            let x = area.left() + area.width() * (hz / 20.).log10() / 3.;
            let color = trace_color(ui, GOLD);
            p.vline(x, area.y_range(), (1., color));
            p.circle_filled(pos2(x, area.top()), 4., color);
        }
        if let Some(pt) = res.hover_pos().filter(|p| area.contains(*p)) {
            p.vline(pt.x, area.y_range(), (1., ui.visuals().text_color()));
            let t = (pt.x - area.left()) / area.width();
            res.on_hover_ui(|ui| {
                ui.strong(format!("{:.1} Hz", spectrum::frequency(t)));
                for (hit, ink) in self.traces() {
                    if hit.bins.is_empty() {
                        continue;
                    }
                    let value = hit.bins[(t * (hit.bins.len() - 1) as f32).round() as usize];
                    ui.colored_label(
                        trace_color(ui, ink),
                        format!("{}   {value:.1} dBFS", hit.label()),
                    );
                }
            });
        }
        audition
    }
}

impl Drums {
    pub(in crate::tools::live_audio) fn recording_drop(
        &mut self,
        path: Option<std::path::PathBuf>,
        hovering: bool,
    ) {
        self.analysis.reference.hovering = hovering;
        if let Some(path) = path {
            self.analysis.reference.load(Some(path));
        }
    }
    pub(super) fn receive_recording(&mut self, ui: &mut Ui) {
        if self.desk != Desk::Kit || self.drawer != BottomDrawer::Spectrum || self.pad_view.visible
        {
            self.analysis.tuner.fit = None;
            self.analysis.reference.player = None;
        }
        if let Some(hit) = self.analysis.reference.poll(ui) {
            self.analysis.reference.stop();
            self.analysis.tuner.fit = None;
            if !self
                .analysis
                .pinned
                .as_ref()
                .is_some_and(|pin| pin.recording.is_some())
            {
                self.analysis.match_peaks = true;
            }
            self.analysis.pinned = Some(hit);
            self.analysis.follow_pin = false;
            self.pad_view.visible = false;
            self.desk = Desk::Kit;
            self.drawer = BottomDrawer::Spectrum;
        }
    }
    pub(super) fn motion_drawer_view(&mut self, ui: &mut Ui, h: f32) {
        if ui.available_width() >= 760. {
            ui.columns(2, |cols| {
                self.closeup(&mut cols[0], h);
                let chart = (h * 0.5 - 32.).max(88.);
                if !self.motion.pedal_plot(&mut cols[1], chart) {
                    self.analysis
                        .timeline(&mut cols[1], chart, true, &mut self.motion);
                }
                self.analysis
                    .direct_plot(&mut cols[1], chart, &mut self.motion);
            });
        } else {
            self.closeup(ui, h);
        }
    }
    pub(super) fn ring_check_view(&mut self, ui: &mut Ui, h: f32) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Sympathetic ring check");
            ui.separator();
            value_slider(
                ui,
                "0.00",
                &mut self.kit.coupling,
                0.38,
                |v| {
                    egui::Slider::new(v, 0.0..=1.0)
                        .clamping(egui::SliderClamping::Edits)
                        .fixed_decimals(2)
                        .text("Sympathy")
                },
            )
            .on_hover_text("How strongly the vibrating instruments excite each other. Independent of microphone bleed.");
        });
        let kit = self.playing_kit();
        self.analysis.rings.show(
            ui,
            (h - 32.).max(140.),
            kit,
            self.play,
            self.builder.plates.clone(),
        );
    }
}

pub(super) fn peak_force(newtons: f32) -> String {
    if newtons < 1. {
        format!("≈ {:.0} mN peak", newtons * 1000.)
    } else {
        format!("≈ {newtons:.1} N peak")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resonance_chart_keeps_the_basis_for_mic_edits_and_updates_on_construction_changes() {
        let mut graph = Resonances::default();
        let mut p = Kit::default().pieces[SNARE];
        let bars = graph.bars(SNARE, p, None).to_vec();
        let angle = p.azimuth;
        p.move_top(62.);
        assert_eq!(graph.bars(SNARE, p, None), bars);
        assert_eq!(graph.input.unwrap().1.azimuth, angle);
        p.offsets[0][0] = 120;
        assert_ne!(graph.bars(SNARE, p, None), bars);
        let p = Kit::default().pieces[CRASH];
        let plain = graph.bars(CRASH, p, None).to_vec();
        let mut design = metalwork::Design::from_piece(p);
        design.top = metalwork::Template::Swiss.face();
        let plate = std::sync::Arc::new(
            surface::construction::Request::new(CRASH, p, design)
                .solve(&|| false)
                .unwrap(),
        );
        let actual = graph.bars(CRASH, p, Some(&plate));
        let v = voice::Voice::built(CRASH, plate.voicing(p), Some(plate.clone()));
        assert!(v.modes().eq(actual.iter().copied()));
        assert_ne!(actual, plain);
        assert_eq!(graph.bars(CRASH, p, None), plain);
    }

    #[test]
    fn the_reference_chart_only_shows_pieces_present_in_the_other_kit() {
        let mut drums = Drums::default();
        drums.copy_setup();
        drums.other.as_mut().unwrap().kit.present &= !(1 << RIDE);
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            drums.select(RIDE);
            drums.response(ui, 120.);
            assert!(drums.resonances[0].input.is_some());
            assert!(drums.resonances[1].input.is_none());
            drums.select(KICK);
            drums.response(ui, 120.);
            assert!(drums.resonances[1].input.is_some());
        });
        out.textures_delta.clear();
    }

    fn sine(serial: u32, tick: u32, hz: f32) -> Reading {
        Reading {
            instrument: NAMES[SNARE],
            raw: false,
            pair: [0.; 2],
            tuning: 180.,
            end: tick == HIT_SAMPLES as u32,
            id: SNARE,
            serial,
            tick,
            sample: 0.25 * (tick as f32 * std::f32::consts::TAU * hz / RATE).sin(),
            force: if tick == 30 { 75. } else { 0. },
        }
    }

    #[test]
    fn pin_during_attack_keeps_the_complete_strike_until_a_gap_or_retrigger() {
        let mut view = Comparison::default();
        let mut audio = Audio::default();
        let (mut tx, rx) = rtrb::RingBuffer::new(HIT_SAMPLES * 2);
        audio.trace = Some(rx);
        for tick in 1..=HIT_SAMPLES as u32 {
            let _ = tx.push(Trace::Attack(sine(12, tick, 230.)));
            if tick == 1200 || tick == 1580 {
                view.collect(SNARE, &mut audio);
            }
            if tick == 1580 {
                view.pinned.clone_from(&view.current);
                view.follow_pin = true;
            }
        }
        let sustain = |n| Trace::Sustain {
            serial: 12,
            id: SNARE,
            tick: HIT_SAMPLES as u32 + n,
            sample: n as f32,
        };
        for n in [1, 2, 4, 5] {
            let _ = tx.push(sustain(n));
        }
        view.collect(SNARE, &mut audio);
        let current = view.current.as_ref().unwrap();
        let pin = view.pinned.as_ref().unwrap();
        assert_eq!(current.sustain, [1., 2.]);
        assert_eq!(pin.wave.len(), 1024);
        assert!(
            pin.wave
                .iter()
                .chain(&pin.sustain)
                .eq(current.wave.iter().chain(&current.sustain))
        );
        view.ingest(sine(12, 1, 172.));
        view.extend_audio(SNARE, 12, HIT_SAMPLES as u32 + 3, 3.);
        assert_eq!(view.pinned.unwrap().sustain.last(), Some(&2.));
    }

    #[test]
    fn measured_tone_and_contact_are_independent_of_the_next_strike() {
        let mut view = Comparison::default();
        for tick in 1..=HIT_SAMPLES as u32 {
            view.ingest(sine(1, tick, 142.));
        }
        let h = view.current.as_ref().unwrap();
        assert_eq!(h.contact.len(), HIT_SAMPLES);
        assert_eq!(h.contact[29], 75.);
        let (hz, level) = h.peak.unwrap();
        assert!(
            (hz - 142.).abs() < 0.15 && (level + 12.).abs() < 0.25,
            "{hz} {level}"
        );
        view.pinned.clone_from(&view.current);
        for tick in 1..=HIT_SAMPLES as u32 {
            view.ingest(sine(2, tick, 267.));
        }
        assert_eq!(view.pinned.unwrap().peak, Some((hz, level)));
        assert!((view.current.unwrap().peak.unwrap().0 - 267.).abs() < 0.15);
    }

    #[test]
    fn following_midi_keeps_the_attack_when_ui_selection_catches_up_one_frame_later() {
        let mut view = Comparison::default();
        let (mut tx, rx) = rtrb::RingBuffer::new(HIT_SAMPLES);
        let mut audio = Audio::default();
        audio.trace = Some(rx);
        for tick in 1..=1560 {
            assert!(tx.push(Trace::Attack(sine(5, tick, 750.))).is_ok());
        }
        view.collect(KICK, &mut audio);
        assert!(view.current.is_none());
        view.collect(SNARE, &mut audio);
        let preview = view.current.as_ref().unwrap();
        assert_eq!(preview.wave.len(), 1024);
        assert_eq!(preview.contact[29], 75.);
        assert!((preview.peak.unwrap().0 - 750.).abs() < 1.);
        for tick in 1561..=HIT_SAMPLES as u32 {
            assert!(tx.push(Trace::Attack(sine(5, tick, 750.))).is_ok());
            if tick == 4096 {
                view.collect(SNARE, &mut audio);
                assert_eq!(view.current.as_ref().unwrap().wave.len(), 4096);
            }
        }
        view.collect(SNARE, &mut audio);
        assert_eq!(view.current.unwrap().wave.len(), HIT_SAMPLES);
    }

    #[test]
    fn extended_contact_window_includes_late_rebounds() {
        let mut view = Comparison::default();
        let end = 2 * HIT_SAMPLES as u32;
        for tick in 1..=end {
            let mut sample = sine(1, tick, 212.);
            sample.end = tick == end;
            if tick == 13824 {
                sample.force = 4.;
            }
            view.ingest(sample);
        }
        let hit = view.current.unwrap();
        assert_eq!(hit.contact[13823], 4.);
        assert_eq!(hit.wave.len(), end as usize);
        assert!((hit.peak.unwrap().0 - 212.).abs() < 0.15);
    }

    #[test]
    fn brush_contacts_are_kept_beyond_the_first_ten_milliseconds() {
        let mut view = Comparison::default();
        for tick in 1..=HIT_SAMPLES as u32 {
            let mut r = sine(1, tick, 180.);
            r.force = if tick <= 864 { 0.12 } else { 0. };
            view.ingest(r);
        }
        let h = view.current.unwrap();
        assert_eq!(h.contact.iter().rposition(|&f| f > 0.), Some(863));
    }

    #[test]
    fn retrigger_uses_a_short_complete_attack_instead_of_freezing_the_previous_hit() {
        let mut view = Comparison::default();
        for n in 1..=1560 {
            view.ingest(sine(5, n, 750.));
        }
        view.ingest(sine(6, 1, 125.));
        let hit = view.current.unwrap();
        assert_eq!(hit.serial, 5);
        assert_eq!(hit.wave.len(), 1024);
        assert!((hit.peak.unwrap().0 - 750.).abs() < 1.);
        assert_eq!(view.pending.wave.len(), 1);
    }

    #[test]
    fn soft_retrigger_replaces_the_previous_force_before_the_first_fft() {
        let mut view = Comparison::default();
        for n in 1..=HIT_SAMPLES as u32 {
            view.ingest(sine(5, n, 750.));
        }
        view.pinned.clone_from(&view.current);
        for tick in 1..=2200 {
            let mut reading = sine(6, tick, 375.);
            reading.force *= 0.3;
            view.ingest(reading);
            if matches!(tick, 1 | 36 | 1023 | 1024 | 2200) {
                view.preview(SNARE);
                let current = view.current.as_ref().unwrap();
                assert_eq!(current.serial, 6);
                if tick >= 30 {
                    assert_eq!(current.contact[29], 22.5);
                }
                assert_eq!(current.bins.is_empty(), tick < 1024);
            }
        }
        let hit = view.current.unwrap();
        assert_eq!(hit.wave.len(), 2048);
        assert!((hit.peak.unwrap().0 - 375.).abs() < 1.);
        assert_eq!(view.pinned.unwrap().contact[29], 75.);
    }

    #[test]
    fn missing_samples_or_serial_changes_discard_partial_windows() {
        let mut view = Comparison::default();
        for tick in 1..=HIT_SAMPLES as u32 {
            if tick != 21 {
                view.ingest(sine(1, tick, 200.));
            }
        }
        assert!(view.current.is_none());
        for tick in 1..=HIT_SAMPLES as u32 {
            view.ingest(sine(if tick < 300 { 2 } else { 3 }, tick, 200.));
        }
        assert!(view.current.is_none());
    }
}
