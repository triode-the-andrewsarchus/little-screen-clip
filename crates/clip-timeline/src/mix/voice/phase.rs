//! Seek into a bend without starting it at the original pitch. On a linear
//! pitch ramp, successive playback speeds form a geometric progression.
//! Summing segments between changes avoids a preroll proportional to duration.
use super::{Bank, Clock, Context, Sequence, Voice, Voices, Window};

fn sum_steps(first: f64, last: f64, count: i64) -> Result<f64, String> {
    if ![first, last].iter().all(|n| (1e-9..=1024.).contains(n)) {
        return Err("Sample pitch is outside the playable range".into());
    }
    if count == 1 || first == last {
        return Ok(count as f64 * first);
    }
    let log = (last / first).ln() / (count - 1) as f64;
    if log == 0. {
        return Ok(first * count as f64);
    }
    Ok(first * (log * count as f64).exp_m1() / log.exp_m1())
}

impl Voice {
    fn changes(
        &self,
        ctx: &Context<'_>,
        at: i64,
        changes: &[crate::Point],
        master: &[crate::Point],
    ) -> Vec<i64> {
        let n = &ctx.seq.notes[self.note];
        let mut cuts = vec![self.start, at];
        let mut split = |beat: f64| {
            let frame = (ctx.clock.seconds(beat) * ctx.w.rate).ceil() as i64;
            if self.start < frame && frame < at {
                cuts.push(frame);
            }
        };
        // Non-integral attacks can fall just before the first bend point.
        split(n.beat);
        split(n.end());
        let release = ctx.bends.release(n);
        split(release);
        for events in [changes, master] {
            let a = events.partition_point(|p| p.time <= n.beat);
            for p in events[a..].iter().take_while(|p| p.time < release) {
                split(p.time);
            }
        }
        for p in &n.sustained {
            split(n.end() + p.after);
        }
        for p in &n.pitch.points {
            split(n.beat + n.length * p.time);
        }
        let tempos = &ctx.clock.changes;
        for p in tempos[tempos.partition_point(|p| p.beat <= n.beat)..]
            .iter()
            .take_while(|p| p.beat < n.end())
        {
            split(p.beat);
        }
        cuts.sort_unstable();
        cuts.dedup();
        cuts
    }
    pub(super) fn position_at(&self, ctx: &Context<'_>, at: i64, rate: f64) -> Result<f64, String> {
        if at <= self.start {
            return Ok(0.);
        }
        let n = &ctx.seq.notes[self.note];
        let layer = self.layer.map(|i| &ctx.seq.layers[i]);
        let step = |frame: i64| ctx.step(n, ctx.clock.beat(frame as f64 / ctx.w.rate), layer, rate);
        let changes = ctx.bends.breakpoints(n.channel);
        let master = if ctx.seq.mpe && n.channel != 0 {
            ctx.bends.breakpoints(0)
        } else {
            &[]
        };
        if n.pitch.points.len() < 2
            && n.sustained.is_empty()
            && changes.is_empty()
            && master.is_empty()
        {
            let v = step(self.start);
            return sum_steps(v, v, at - self.start);
        }
        let cuts = self.changes(ctx, at, changes, master);
        let mut phase = 0.;
        for pair in cuts.windows(2) {
            let count = pair[1] - pair[0];
            let pieces = if n.pitch.shape == crate::Shape::Log {
                count.min(64)
            } else {
                1
            };
            for i in 0..pieces {
                let a = pair[0] + count * i / pieces;
                let z = pair[0] + count * (i + 1) / pieces;
                phase += sum_steps(step(a), step(z - 1), z - a)?;
            }
        }
        Ok(phase)
    }
}

impl Voices {
    /// Only unchoked, one-shot voices can outlast the document. Until
    /// release, consume the actual bend path. Then hold its final pitch.
    pub(in crate::mix) fn tails(
        &self,
        s: &Sequence,
        media: &Bank,
        clock: &Clock,
        w: Window,
    ) -> Result<i64, String> {
        let ctx = Context {
            seq: s,
            clock,
            bends: &self.bends,
            w,
        };
        let mut end = 0;
        for v in self.pending.iter().filter(|v| v.stop == i64::MAX) {
            let Some(layer) = v.layer.map(|i| &s.layers[i]) else {
                continue;
            };
            let n = &s.notes[v.note];
            let source = &media[&layer.source];
            let rate = source.rate as f64;
            let release = self.bends.release(n);
            let gate = (clock.seconds(release) * w.rate).ceil() as i64;
            let step = ctx.step(n, release, Some(layer), rate);
            let remaining = source.frames() as f64 - v.position_at(&ctx, gate, rate)?;
            if remaining <= 1e-7 {
                continue;
            }
            let duration = remaining / step;
            if !duration.is_finite() || duration > crate::MAX_TIME * w.rate {
                return Err("A one-shot sample has an excessive pitch-shifted duration".into());
            }
            end = end.max(gate + (duration - 1e-8).ceil() as i64);
        }
        Ok(end)
    }
}
