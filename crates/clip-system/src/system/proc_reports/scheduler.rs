//! CPU time is already accounted for in user, nice, system, idle, iowait,
//! IRQ, softirq and steal. Adding the two guest fields would double count.
use super::{Document, Fact, Value, invalid};
use crate::system::model::{CpuTime, Outcome};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};

const STAT: &str = "/proc/stat";
const LIMIT: usize = 512;

#[derive(Clone, Copy)]
pub(in crate::system) struct Shares {
    pub user: f64,
    pub kernel: f64,
    pub wait: f64,
    pub stolen: f64,
    pub idle: f64,
}

impl Shares {
    pub fn from_ticks(ticks: &[u64; 8]) -> Option<Self> {
        let [user, nice, system, idle, wait, irq, softirq, stolen] = ticks.map(|n| n as f64);
        let total: f64 = ticks.iter().map(|&n| n as f64).sum();
        if total == 0.0 {
            return None;
        }
        let scale = 100.0 / total;
        Some(Self {
            user: (user + nice) * scale,
            kernel: (system + irq + softirq) * scale,
            wait: wait * scale,
            stolen: stolen * scale,
            idle: idle * scale,
        })
    }

    pub fn busy(self) -> f64 {
        self.user + self.kernel
    }
}

fn cpu(number: Option<u32>, line: &str) -> io::Result<Fact> {
    let mut ticks = [0; 8];
    let mut fields = line.split_whitespace().skip(1);
    for tick in &mut ticks {
        *tick = fields
            .next()
            .ok_or_else(invalid)?
            .parse()
            .map_err(|_| invalid())?;
    }
    let label = number.map_or_else(|| "CPU time".into(), |n| format!("CPU {n} · time"));
    let display = Shares::from_ticks(&ticks).map_or_else(
        || "No accounted time".into(),
        |s| format!("{:.1}% executing since boot", s.busy()),
    );
    let mut fact = Fact::text(label, display, STAT.into());
    fact.raw = Some(line.into());
    fact.origin =
        "procfs CPU ticks · user, nice, system, idle, I/O wait, IRQ, softirq, steal".into();
    fact.semantic = Some(Value::CpuTime(Box::new(CpuTime {
        number,
        ticks,
        interval: None,
    })));
    Ok(fact)
}

pub(super) fn decode(text: &str) -> io::Result<Vec<Fact>> {
    let mut ids = BTreeSet::new();
    let mut rows = Vec::new();
    let mut counts = BTreeMap::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(key) = fields.next() else {
            continue;
        };
        if let Some(suffix) = key.strip_prefix("cpu") {
            let number = if suffix.is_empty() {
                None
            } else {
                Some(suffix.parse::<u32>().map_err(|_| invalid())?)
            };
            if !ids.insert(number) {
                return Err(invalid());
            }
            if ids.len() <= LIMIT + 1 || number.is_none() {
                rows.push(cpu(number, line)?);
            }
            continue;
        }
        let label = match key {
            "ctxt" => "Context switches",
            "processes" => "Tasks created",
            "procs_running" => "Runnable tasks",
            "procs_blocked" => "Waiting for I/O",
            "intr" => "Interrupts",
            "softirq" => "Soft interrupts",
            _ => continue,
        };
        let value = fields
            .next()
            .ok_or_else(invalid)?
            .parse::<u64>()
            .map_err(|_| invalid())?;
        if counts.insert(label, (key, value)).is_some() {
            return Err(invalid());
        }
    }
    if !ids.contains(&None) {
        return Err(invalid());
    }
    let source = Path::new(STAT);
    let mut facts = vec![Fact::counter(
        "CPU rows",
        ids.len() as u64 - 1,
        source,
        "procfs CPU rows",
    )];
    if ids.len() > LIMIT + 1 {
        facts.push(Fact::failure(
            "Per-CPU breakdown",
            source.into(),
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("Showing up to {LIMIT} logical CPUs"),
            ),
        ));
    }
    for (label, (key, n)) in counts {
        facts.push(Fact::counter(
            label,
            n,
            source,
            &format!("procfs stat · {key}"),
        ));
    }
    facts.extend(rows);
    Ok(facts)
}

pub(in crate::system) fn times(doc: &Document) -> impl Iterator<Item = &CpuTime> {
    doc.facts.iter().filter_map(|f| match &f.semantic {
        Some(Value::CpuTime(row)) if !f.retained && f.outcome == Outcome::Observed => {
            Some(row.as_ref())
        }
        _ => None,
    })
}

fn difference(new: &[u64; 8], old: &[u64; 8]) -> Option<[u64; 8]> {
    let mut ticks = [0; 8];
    for (i, n) in ticks.iter_mut().enumerate() {
        *n = new[i].checked_sub(old[i])?;
    }
    ticks.iter().any(|n| *n != 0).then_some(ticks)
}

pub(super) fn interval(doc: &mut Document, old: &Document) {
    let previous: BTreeMap<_, _> = times(old).map(|row| (row.number, &row.ticks)).collect();
    let mut totals = None;
    for f in &mut doc.facts {
        let Some(Value::CpuTime(row)) = &mut f.semantic else {
            continue;
        };
        if f.retained || f.outcome != Outcome::Observed {
            continue;
        }
        row.interval = previous
            .get(&row.number)
            .and_then(|old| difference(&row.ticks, old));
        if row.number.is_none() {
            totals = row.interval.as_ref().and_then(Shares::from_ticks);
        }
    }
    if let Some(s) = totals {
        for (name, percent) in [
            ("CPU busy", s.busy()),
            ("User time", s.user),
            ("Kernel time", s.kernel),
            ("I/O wait", s.wait),
            ("Steal time", s.stolen),
            ("Idle time", s.idle),
        ] {
            let mut fact = Fact::text(name, format!("{percent:.1}%"), STAT.into());
            fact.origin = "procfs CPU ticks · interval share".into();
            fact.raw = Some(format!("{percent:.5}%"));
            fact.semantic = Some(Value::Measurement {
                value: percent,
                unit: "%".into(),
            });
            doc.facts.push(fact);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_columns_are_not_counted_twice_and_reset_wait_time_invalidates_interval() {
        let text = "cpu 10 5 8 55 8 3 4 7 99 44\ncpu34 10 5 8 55 8 3 4 7 99 44\nctxt 512\nprocs_blocked 0\n";
        let mut doc = crate::system::retained_provenance_fixture();
        doc.facts = decode(text).unwrap();
        let row = times(&doc).find(|c| c.number.is_none()).unwrap();
        let shares = Shares::from_ticks(&row.ticks).unwrap();
        assert_eq!(
            (
                shares.user,
                shares.kernel,
                shares.busy(),
                shares.wait,
                shares.stolen,
                shares.idle
            ),
            (15., 15., 30., 8., 7., 55.)
        );
        let mut now = doc.clone();
        now.facts = decode(&text.replace("10 5 8 55 8", "18 5 8 57 8")).unwrap();
        interval(&mut now, &doc);
        assert_eq!(
            now.observed_fact("CPU busy").unwrap().display_value(),
            "80.0%"
        );
        assert_eq!(times(&now).nth(1).unwrap().number, Some(34));
        now.facts = decode(&text.replace("55 8", "79 7")).unwrap();
        interval(&mut now, &doc);
        assert!(now.observed_fact("CPU busy").is_none());
        assert!(times(&now).all(|r| r.interval.is_none()));
        for invalid in [
            text.repeat(2),
            text.replace("cpu ", "cpu34 "),
            text.replace("10 5", "-1 2"),
            "cpu 1 2".to_owned(),
        ] {
            assert!(decode(&invalid).is_err());
        }
    }
}

#[cfg(all(test, feature = "ui"))]
mod ui_tests {
    use super::*;
    use crate::system::{overview, retained_provenance_fixture};
    use clip_ui::ui_appearance::{WorkbenchColors, palette_for_ui};
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn a_cpu_tile_filters_to_its_exact_row_and_accounting_breaks_at_a_gap() {
        let mut earlier = retained_provenance_fixture();
        earlier.path = STAT.into();
        earlier.facts = decode("cpu 8 2 40 120 0 0 0 0\ncpu4 1 0 1 2 0 0 0 0\n").unwrap();
        earlier.stamp_fact_generations();
        let mut doc = earlier.clone();
        doc.observed_ms += 1200;
        doc.facts =
            decode("cpu 10 4 41 125 0 0 0 0\ncpu4 3 0 2 9 0 0 0 0\ncpu41 1 0 1 0 0 0 0 0\n")
                .unwrap();
        doc.stamp_fact_generations();
        let mut stale = doc.clone();
        stale.observed_ms += 20000;
        crate::system::cache::interval(&mut stale, &earlier);
        assert!(stale.observed_fact("CPU busy").is_none());
        crate::system::cache::interval(&mut doc, &earlier);
        assert_eq!(
            doc.observed_fact("CPU busy").unwrap().display_value(),
            "50.0%"
        );
        for width in [285., 970.] {
            let mut h = Harness::builder()
                .with_size(egui::vec2(width, 1000.))
                .build_ui_state(
                    |ui, focus| {
                        let colors = WorkbenchColors::from_palette(palette_for_ui(ui));
                        assert!(overview::dashboard(
                            ui,
                            &doc,
                            colors,
                            focus,
                            &Default::default()
                        ));
                        assert!(ui.min_rect().width() <= width + 1.0, "{:?}", ui.min_rect());
                    },
                    overview::Focus::default(),
                );
            h.run();
            h.get_by_label("CPU 41 · — busy");
            h.get_by_label("CPU 4 · 30% busy").click();
            h.run();
            assert_eq!(h.state().query, "CPU 4 · time");
        }
    }
}
