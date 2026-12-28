//! CPU time is already accounted for in user, nice, system, idle, iowait,
//! IRQ, softirq and steal. Adding the two guest fields would double count.
use super::{Document, Fact, Value, invalid};
use crate::system::buses::parse_number;
use crate::system::model::{CpuTime, Outcome};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
    str::SplitWhitespace,
};

const STAT: &str = "/proc/stat";
const LIMIT: usize = 512;

#[derive(Clone, Copy)]
pub(in crate::system) struct Shares {
    busy: f64,
    pub user: f64,
    pub kernel: f64,
    pub wait: f64,
    pub stolen: f64,
    pub idle: f64,
}

impl Shares {
    pub fn from_ticks(ticks: &[u64; 8]) -> Option<Self> {
        // Combine ticks before scaling. Adding rounded user and kernel
        // percentages can put a fully busy CPU on either side of 100%.
        let [user, nice, system, idle, wait, irq, softirq, stolen] = ticks.map(u128::from);
        let user = user + nice;
        let kernel = system + irq + softirq;
        let busy = user + kernel;
        let total = busy + idle + wait + stolen;
        if total == 0 {
            return None;
        }
        let percent = |part: u128| {
            if part == total {
                100.0
            } else {
                // One non-busy tick can be below floating-point resolution.
                ((part * 100) as f64 / total as f64).min(100.0_f64.next_down())
            }
        };
        Some(Self {
            busy: percent(busy),
            user: percent(user),
            kernel: percent(kernel),
            wait: percent(wait),
            stolen: percent(stolen),
            idle: percent(idle),
        })
    }

    pub fn busy(self) -> f64 {
        self.busy
    }
}

fn counter(fields: &mut SplitWhitespace<'_>) -> io::Result<u64> {
    fields
        .next()
        .filter(|raw| !raw.starts_with('+'))
        .and_then(|raw| raw.parse().ok())
        .ok_or_else(invalid)
}

fn cpu(suffix: &str, mut fields: SplitWhitespace<'_>) -> io::Result<CpuTime> {
    let number = match suffix {
        "" => None,
        id => Some(parse_number(id).ok_or_else(invalid)?),
    };
    let mut ticks = [0; 8];
    for tick in &mut ticks {
        *tick = counter(&mut fields)?;
    }
    Ok(CpuTime {
        number,
        ticks,
        interval: None,
    })
}

fn cpu_fact(row: CpuTime, line: &str) -> Fact {
    let label = row
        .number
        .map_or_else(|| "CPU time".into(), |n| format!("CPU {n} · time"));
    let display = Shares::from_ticks(&row.ticks).map_or_else(
        || "No accounted time".into(),
        |s| format!("{:.1}% executing since boot", s.busy()),
    );
    let mut fact = Fact::text(label, display, STAT.into());
    fact.raw = Some(line.into());
    fact.origin =
        "procfs CPU ticks · user, nice, system, idle, I/O wait, IRQ, softirq, steal".into();
    fact.semantic = Some(Value::CpuTime(Box::new(row)));
    fact
}

pub(super) fn decode(text: &str) -> io::Result<Vec<Fact>> {
    let mut ids = BTreeSet::new();
    let mut aggregate = None;
    let mut rows = Vec::new();
    let mut counts = BTreeMap::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(key) = fields.next() else {
            continue;
        };
        if let Some(suffix) = key.strip_prefix("cpu") {
            let row = cpu(suffix, fields)?;
            if !ids.insert(row.number) {
                return Err(invalid());
            }
            if row.number.is_none() {
                aggregate = Some(cpu_fact(row, line));
            } else if rows.len() < LIMIT {
                rows.push(cpu_fact(row, line));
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
        let value = counter(&mut fields)?;
        if counts.insert(label, (key, value)).is_some() {
            return Err(invalid());
        }
    }
    let aggregate = aggregate.ok_or_else(invalid)?;
    let logical_cpus = ids.len() - 1;
    let source = Path::new(STAT);
    let mut facts = vec![Fact::counter(
        "CPU rows",
        logical_cpus as u64,
        source,
        "procfs CPU rows",
    )];
    if logical_cpus > rows.len() {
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
    facts.push(aggregate);
    facts.extend(rows);
    Ok(facts)
}

fn current(fact: &Fact, generation: u64) -> bool {
    !fact.retained
        && fact.outcome == Outcome::Observed
        && fact.observed_generation == Some(generation)
        && fact.source == Path::new(STAT)
}

pub(in crate::system) fn times(doc: &Document) -> impl Iterator<Item = &CpuTime> {
    doc.facts.iter().filter_map(|f| match &f.semantic {
        Some(Value::CpuTime(row)) if current(f, doc.generation) => Some(row.as_ref()),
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
    for f in doc.facts.iter_mut().filter(|f| current(f, doc.generation)) {
        let Some(Value::CpuTime(row)) = &mut f.semantic else {
            continue;
        };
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
    fn only_fully_busy_cpus_reach_one_hundred_percent() {
        assert!(Shares::from_ticks(&[0; 8]).is_none());
        for ticks in [
            [1, 0, 5, 0, 0, 0, 0, 0],
            [u64::MAX, 1, u64::MAX, 0, 0, 1, 1, 0],
        ] {
            let shares = Shares::from_ticks(&ticks).unwrap();
            assert_eq!(shares.busy(), 100.0);
            #[cfg(feature = "ui")]
            assert_eq!(
                crate::system::overview::readouts::percentage(shares.busy() / 100.0),
                "100%"
            );
        }
        for counter in [3, 4, 7] {
            let mut ticks = [u64::MAX, 0, 5, 0, 0, 0, 0, 0];
            ticks[counter] = 1;
            let busy = Shares::from_ticks(&ticks).unwrap().busy();
            assert!(busy > 99.0 && busy < 100.0);
            #[cfg(feature = "ui")]
            assert_eq!(
                crate::system::overview::readouts::percentage(busy / 100.0),
                ">99%"
            );
        }
    }

    #[test]
    fn late_aggregate_has_a_separate_slot_and_hidden_rows_still_require_valid_ticks() {
        use std::fmt::Write;
        let mut text = String::new();
        for id in 0..=LIMIT {
            writeln!(text, "cpu{id} 1 2 3 4 5 6 7 8").unwrap();
        }
        text.push_str("cpu 2 4 6 8 10 12 14 16\n");
        let facts = decode(&text).unwrap();
        assert_eq!(facts[0].semantic, Some(Value::Integer((LIMIT + 1) as i128)));
        assert_eq!(facts[1].outcome, Outcome::Truncated);
        let mut rows = facts.iter().filter_map(|f| match &f.semantic {
            Some(Value::CpuTime(row)) => Some(row.number),
            _ => None,
        });
        assert_eq!(rows.next(), Some(None));
        assert!(rows.eq((0..LIMIT as u32).map(Some)));
        text.push_str("cpu99999 1 2 3\n");
        assert!(decode(&text).is_err());
    }

    #[test]
    fn guest_columns_are_not_counted_twice_and_reset_wait_time_invalidates_interval() {
        let text = "cpu 10 5 8 55 8 3 4 7 99 44\ncpu34 10 5 8 55 8 3 4 7 99 44\nctxt 512\nprocs_blocked 0\n";
        let mut doc = crate::system::retained_provenance_fixture();
        doc.facts = decode(text).unwrap();
        doc.stamp_fact_generations();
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
        now.stamp_fact_generations();
        let mut mismatched = now.clone();
        mismatched
            .facts
            .iter_mut()
            .find(|f| f.label == "CPU time")
            .unwrap()
            .observed_generation = Some(doc.generation - 1);
        interval(&mut mismatched, &doc);
        assert!(mismatched.observed_fact("CPU busy").is_none());
        assert!(times(&mismatched).all(|r| r.number.is_some()));
        interval(&mut now, &doc);
        assert_eq!(
            now.observed_fact("CPU busy").unwrap().display_value(),
            "80.0%"
        );
        assert_eq!(times(&now).nth(1).unwrap().number, Some(34));
        now.facts = decode(&text.replace("55 8", "79 7")).unwrap();
        now.stamp_fact_generations();
        interval(&mut now, &doc);
        assert!(now.observed_fact("CPU busy").is_none());
        assert!(times(&now).all(|r| r.interval.is_none()));
        for invalid in [
            text.repeat(2),
            text.replace("cpu ", "cpu34 "),
            text.replace("cpu34 ", "cpu+34 "),
            text.replace("ctxt 512", "ctxt +512"),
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
    use egui_kittest::kittest::Queryable;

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
            let mut h = overview::testing::dashboard(
                &doc,
                egui::vec2(width, 1000.),
                None,
                Default::default(),
            );
            h.run();
            h.get_by_label("CPU 41 · — busy");
            h.get_by_label("CPU 4 · 30% busy").click();
            h.run();
            assert_eq!(h.state().query, "CPU 4 · time");
        }
    }
}
