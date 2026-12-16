use super::*;
use std::num::{NonZeroU16, NonZeroU32};

impl State {
    pub(super) fn review(&mut self, ui: &mut Ui) {
        let Some(zone) = self.chosen else { return };
        let Some(s) = self.samples.get_mut(&zone) else {
            return;
        };
        let can_restore = self
            .backup
            .as_ref()
            .is_some_and(|s| (s.take.key, s.take.velocity) == zone);
        let before = (s.markers, s.raw);
        let mut restore = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Peak  {:.1} dBFS", 20. * s.peak.max(1e-6).log10()));
            if !Arc::ptr_eq(&s.original, &s.cleaned) {
                ui.checkbox(&mut s.raw, "Use original");
            }
            if self.player.as_ref().is_some_and(|p| !p.empty()) {
                if ui.button("Stop preview").clicked() {
                    self.player = None;
                }
            } else {
                let play = ui.button("Play").clicked();
                let looped = s.markers.sustain.is_some() && ui.button("Audition loop").clicked();
                if play || looped {
                    match s.play(looped) {
                        Ok(player) => self.player = Some(player),
                        Err(e) => self.error = e,
                    }
                }
            }
            super::super::history(ui, &mut s.undo, &mut s.markers);
            if ui.button("Auto markers").clicked() {
                s.markers = Markers {
                    start: s.take.start,
                    end: s.take.end,
                    sustain: s.take.sustain,
                    crossfade: 0,
                };
            }
            restore = can_restore && ui.button("Swap last take").clicked();
        });
        s.wave(ui);
        s.markers.edit(ui, s.original.len(), s.take.rate);
        if restore && let Some(previous) = &mut self.backup {
            std::mem::swap(s, previous);
        }
        if restore || before != (s.markers, s.raw) {
            s.dirty = true;
            self.player = None;
        }
    }
}
impl Markers {
    pub(super) fn clamp(&mut self) {
        self.sustain = self.sustain.and_then(|(a, b)| {
            let (a, b) = (a.max(self.start), b.min(self.end));
            (a + 1 < b).then_some((a, b))
        });
        self.crossfade = self.sustain.map_or(0, |(a, b)| {
            self.crossfade.min(a - self.start).min((b - a) / 2)
        });
    }
    fn edit(&mut self, ui: &mut Ui, length: usize, rate: u32) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Frames")
                .on_hover_text("Drag markers or enter sample positions");
            ui.add(
                DragValue::new(&mut self.start)
                    .min_size(number_size(ui, "In 8888888"))
                    .prefix("In ")
                    .range(0..=self.end - 2),
            );
            ui.add(
                DragValue::new(&mut self.end)
                    .min_size(number_size(ui, "Out 8888888"))
                    .prefix("Out ")
                    .range(self.start + 2..=length),
            );
            self.clamp();
            let mut on = self.sustain.is_some();
            if ui.checkbox(&mut on, "Loop").changed() {
                let length = self.end - self.start;
                let third = (length / 3).min((length - 2) / 2);
                self.sustain = on.then_some((self.start + third, self.end - third));
            }
            if let Some((a, b)) = &mut self.sustain {
                ui.add(
                    DragValue::new(a)
                        .min_size(number_size(ui, "Start 8888888"))
                        .prefix("Start ")
                        .range(self.start..=*b - 2),
                );
                ui.add(
                    DragValue::new(b)
                        .min_size(number_size(ui, "End 8888888"))
                        .prefix("End ")
                        .range(*a + 2..=self.end),
                );
                let max = (*a - self.start).min((*b - *a) / 2);
                let mut ms = self.crossfade as f32 * 1000. / rate as f32;
                if ui
                    .add(
                        DragValue::new(&mut ms)
                            .min_size(number_size(ui, "Blend 88888.8 ms"))
                            .speed(0.1)
                            .range(0.0..=max as f32 * 1000. / rate as f32)
                            .prefix("Blend ")
                            .suffix(" ms"),
                    )
                    .changed()
                {
                    self.crossfade = (ms * rate as f32 / 1000.).round() as usize;
                }
            }
            self.clamp();
        });
    }
}
impl Sample {
    pub(super) fn snapshot(&self) -> (Take, usize) {
        let mut t = self.take.clone();
        t.audio = if self.raw {
            self.original.clone()
        } else {
            self.cleaned.clone()
        };
        t.start = self.markers.start;
        t.end = self.markers.end;
        t.sustain = self.markers.sustain;
        (t, self.markers.crossfade)
    }
    fn play(&self, looped: bool) -> Result<rodio::Player, String> {
        let (t, n) = self.snapshot();
        let t = blend(t, n);
        let mut buffer = Vec::new();
        let mut append = |a, b| {
            buffer.extend(
                t.audio[a..b]
                    .iter()
                    .flat_map(|f: &[f32; 2]| f.iter().map(|x| x * 0.4)),
            )
        };
        if let Some((a, b)) = t.sustain.filter(|_| looped) {
            append(t.start, b);
            for _ in 0..(t.rate as usize * 3 / (b - a)).clamp(2, 512) {
                append(a, b);
            }
            append(b, t.end);
        } else {
            append(t.start, t.end);
        }
        let p = clip_studios::new_shared_audio_player().ok_or("No output device available")?;
        p.append(rodio::buffer::SamplesBuffer::new(
            NonZeroU16::new(2).unwrap(),
            NonZeroU32::new(t.rate).unwrap(),
            buffer,
        ));
        Ok(p)
    }
}
/// Fade the final loop samples toward the audio immediately before loop entry.
/// Both boundaries and stereo phase are preserved.
pub(super) fn blend(mut take: Take, n: usize) -> Take {
    if let Some((a, b)) = take.sustain
        && n > 0
    {
        let audio = Arc::make_mut(&mut take.audio);
        for j in 0..n {
            let t = (j + 1) as f32 / n as f32;
            let source = audio[a - n + j];
            for (out, input) in audio[b - n + j].iter_mut().zip(source) {
                *out = *out * (1. - t) + input * t;
            }
        }
    }
    take
}
