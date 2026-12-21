//! Compare like partials of two attacks. The loudest peak need not be
//! the fundamental, so leave the recorded target under the player's control.
use super::*;

pub(super) fn partials(bins: &[f32], step: f32, offset: f32) -> Vec<f32> {
    // Reject small ripples, especially around loud low-frequency peaks.
    let mut peaks = spectrum::local_peaks(bins, step)
        .take_while(|&(hz, _)| hz <= 600.)
        .filter(|&(hz, db)| hz >= 25. && db + offset > -100.)
        .collect::<Vec<_>>();
    peaks.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
    let Some(&(_, top)) = peaks.first() else {
        return Vec::new();
    };
    let mut choices = Vec::new();
    for (hz, db) in peaks {
        if db < top - 20. || choices.len() == 5 {
            break;
        }
        if choices
            .iter()
            .all(|other: &f32| (hz - other).abs() > step * 2.)
        {
            choices.push(hz);
        }
    }
    choices
}

impl Hit {
    fn body_peak(&self, id: usize, nominal: f32) -> Option<f32> {
        // A hit stays visible as a comparison after tuning edits. Don't
        // apply its correction a second time or to a different drum.
        if self.id != id || self.wave.len() < HIT_SAMPLES || (self.tuning - nominal).abs() > 0.1 {
            return None;
        }
        self.partials
            .iter()
            .copied()
            .find(|&hz| (0.76..=1.27).contains(&(hz / nominal)))
    }
}

fn proposed(id: usize, p: Piece, ratio: f32) -> Result<[f32; 2], &'static str> {
    let mut next = p;
    next.transpose(id, p.pitch(id) * ratio);
    for side in 0..=usize::from(p.two_heads(id)) {
        let want = p.edge[side] * ratio;
        if !(35.0..=600.).contains(&want) {
            return Err("Outside the tuning controls");
        }
        let guide = tension::Guide::new(&p, id, side);
        if (0..p.lugs).any(|n| guide.extreme_at(next.tap(side, n))) {
            return Err(if side == 0 {
                "Extreme batter tension"
            } else {
                "Extreme resonant tension"
            });
        }
    }
    if !p.two_heads(id) {
        next.edge[1] = p.edge[1];
    }
    Ok(next.edge)
}

use crate::BackgroundJobs;
use little_clip_core::jobs::task::Task;
use std::sync::atomic::AtomicBool;

pub(super) struct Fit {
    piece: Piece,
    trial: Trial,
    hz: f32,
    job: Task<Piece>,
}

fn probe(kit: &Kit, play: Play, plan: &mut meter::Plan) -> Option<f32> {
    let id = play.selected;
    let nominal = kit.pieces[id].pitch(id);
    let mut trial = Hit {
        id,
        tuning: nominal,
        // Only tensioned heads have a tuning target. Ring check also
        // auditions constructed plates through the coupled renderer.
        wave: sound::trial_strike(kit, play, None),
        ..Hit::default()
    };
    trial.measure(plan);
    trial.body_peak(id, nominal)
}

// Try the existing wires first. The loudest of two coupled peaks can
// switch sides abruptly, leaving a gap that head tuning alone can't span.
fn refine(
    mut kit: Kit,
    play: Play,
    hz: f32,
    guess: [f32; 2],
    wires: bool,
    cancel: &AtomicBool,
) -> Piece {
    let id = play.selected;
    let mut plan = meter::Plan::new(meter::Transform {
        size: HIT_SAMPLES,
        window: SpectrumWindow::Hann,
    });
    let original = kit.pieces[id];
    let mut best = Piece {
        edge: guess,
        ..original
    };
    let mut error = f32::INFINITY;
    let steps = if wires && id == SNARE && original.wires_engaged() {
        &[0., -0.15, 0.15, -0.30, 0.30][..]
    } else {
        &[0.][..]
    };
    for &offset in steps {
        let mut trial = Piece {
            edge: guess,
            wire_tension: original.wire_tension + offset,
            ..original
        };
        let mut previous = f32::INFINITY;
        for _ in 0..5 {
            if cancel.load(Relaxed) {
                return best;
            }
            if offset != 0. && !(0.22..=trial.wire_knee()).contains(&trial.wire_tension) {
                break;
            }
            kit.pieces[id] = trial;
            let Some(body) = probe(&kit, play, &mut plan) else {
                break;
            };
            let delta = (body - hz).abs();
            if delta < error {
                best = trial;
                error = delta;
                if error < 0.5 {
                    return best;
                }
            }
            if delta >= previous {
                break;
            }
            previous = delta;
            let Ok(next) = proposed(id, trial, hz / body) else {
                break;
            };
            trial.edge = next;
        }
    }
    best
}

impl Fit {
    fn active(&self, play: Play, kit: &Kit, hz: f32) -> bool {
        self.hz == hz
            && self.piece == kit.pieces[play.selected]
            && self.trial == Trial::new(kit, &play)
    }
}

impl Comparison {
    pub(super) fn match_controls(&mut self, ui: &mut Ui, play: Play, kit: &mut Kit) -> bool {
        let id = play.selected;
        let Some(source) = self.pinned.as_mut().filter(|h| {
            kit.pieces[id].build.is_none() && !metal(kit.role(id)) && !h.partials.is_empty()
        }) else {
            self.tuner.fit = None;
            return false;
        };
        let piece = kit.pieces[id];
        let nominal = piece.pitch(id);
        let measured = self.current.as_ref().and_then(|h| h.body_peak(id, nominal));
        ui.horizontal_wrapped(|ui| {
            ui.label("Target partial").on_hover_text("Low peaks from the gold trace, strongest first. Pick the tone you want to match by ear.");
            for (i, hz) in source.partials.iter().enumerate() {
                ui.selectable_value(&mut source.target, i, format!("{hz:.1} Hz"));
            }
            ui.separator();
            let hz = source.partials[source.target];
            let ratio = hz / measured.unwrap_or(nominal);
            let difference = 1200. * ratio.log2();
            let from = if measured.is_some() { "Last hit" } else { "Nominal" };
            ui.label(format!("{from}  {:.1} Hz", measured.unwrap_or(nominal)));
            ui.colored_label(trace_color(ui, GOLD), format!("{difference:+.0} cents"));
            self.tuner.button(ui, kit, play, hz, ratio)
        }).inner
    }
}

#[derive(Default)]
pub(super) struct Tuner {
    pub(super) fit: Option<Fit>,
    fit_wires: bool,
    error: Option<String>,
}

impl Tuner {
    fn button(&mut self, ui: &mut Ui, kit: &mut Kit, play: Play, hz: f32, ratio: f32) -> bool {
        let id = play.selected;
        let piece = kit.pieces[id];
        let hint =
            "Try nearby responsive strainer settings if head tuning misses. This changes the buzz.";
        if id == SNARE
            && piece.wires_engaged()
            && ui
                .checkbox(&mut self.fit_wires, "Include wires")
                .on_hover_text(hint)
                .changed()
        {
            self.fit = None;
        }
        if let Some(fit) = self.fit.take().filter(|fit| fit.active(play, kit, hz)) {
            match fit.job.poll() {
                Some(Ok(tuned)) => {
                    kit.pieces[id] = tuned;
                    return true;
                }
                Some(Err(e)) => self.error = Some(e.to_string()),
                None => {
                    if !ui.button("Cancel tuning").clicked() {
                        self.fit = Some(fit);
                        ui.ctx().request_repaint_after(Duration::from_millis(16));
                    }
                    return false;
                }
            }
        }
        if let Some(message) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
        let hint = "Test the current stroke from rest on this drum alone, then play it with the kit. Keeps the tuning interval and lug offsets.";
        match proposed(id, piece, ratio) {
            Ok(edge) => {
                if ui.button("Tune & strike").on_hover_text(hint).clicked() {
                    self.error = None;
                    let copy = *kit;
                    let wires = self.fit_wires;
                    let job = Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
                        refine(copy, play, hz, edge, wires, cancel)
                    });
                    self.fit = Some(Fit {
                        piece,
                        trial: Trial::new(kit, &play),
                        hz,
                        job,
                    });
                    ui.ctx().request_repaint();
                }
            }
            Err(reason) => {
                ui.colored_label(ui.visuals().warn_fg_color, reason);
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_trials_move_the_modeled_snare_toward_the_recorded_body_tone() {
        let play = Play::default();
        let mut kit = Kit::default();
        let p = kit.pieces[SNARE];
        let target = 172.6;
        let guess = proposed(SNARE, p, target / 196.9).unwrap();
        let fit = refine(kit, play, target, guess, true, &AtomicBool::default());
        let limited = refine(kit, play, target, guess, false, &AtomicBool::default());
        assert_eq!(limited.wire_tension, p.wire_tension);
        assert!((0.22..=fit.wire_knee()).contains(&fit.wire_tension));
        let mut measure = |piece| {
            kit.pieces[SNARE] = piece;
            probe(
                &kit,
                play,
                &mut meter::Plan::new(meter::Transform {
                    size: HIT_SAMPLES,
                    window: SpectrumWindow::Hann,
                }),
            )
            .unwrap()
        };
        let initial = measure(limited);
        let fitted = measure(fit);
        assert!(
            (fitted - target).abs() < (initial - target).abs(),
            "{initial} -> {fitted}"
        );
        assert!((fitted - target).abs() < 3., "{fitted}");
        assert_eq!(
            refine(kit, play, target, guess, true, &AtomicBool::new(true)).edge,
            guess
        );
    }

    #[test]
    fn target_choices_drop_ripple_and_track_the_last_tuning() {
        let mut bins = vec![-120.; 128];
        for (i, db) in [
            (1, -1.),
            (9, -73.),
            (18, -18.),
            (20, -9.),
            (38, -3.),
            (65, -1.),
        ] {
            bins[i] = db;
        }
        let choices = partials(&bins, 10., -2.);
        assert_eq!(choices, [380., 200.]);
        let hit = Hit {
            tuning: 185.,
            id: SNARE,
            partials: choices,
            wave: vec![0.; HIT_SAMPLES],
            ..Default::default()
        };
        assert_eq!(hit.body_peak(SNARE, 185.), Some(200.));
        assert_eq!(hit.body_peak(SNARE, 184.), None);
        assert_eq!(hit.body_peak(KICK, 185.), None);
        assert!(partials(&bins, 10., -100.).is_empty());
    }

    #[test]
    fn both_heads_move_together_and_the_tightest_lug_limits_the_match() {
        let mut piece = Kit::default().pieces[SNARE];
        piece.offsets[0][3] = -32;
        let original = piece.pitch(SNARE);
        let initial = piece.edge;
        piece.edge = proposed(SNARE, piece, 0.89).unwrap();
        assert!((piece.pitch(SNARE) / original - 0.89).abs() < 1e-5);
        assert!((piece.edge[1] / piece.edge[0] - initial[1] / initial[0]).abs() < 1e-5);
        let ratio = 398. / piece.edge[1];
        assert!(proposed(SNARE, piece, ratio).is_ok());
        piece.offsets[1][5] = 25;
        assert_eq!(
            proposed(SNARE, piece, ratio),
            Err("Extreme resonant tension")
        );
        let roto = Kit::default().pieces[ROTO];
        assert_eq!(proposed(ROTO, roto, 0.9).unwrap()[1], roto.edge[1]);
        assert!(proposed(ROTO, roto, 0.02).is_err());
    }
}
