//! A single, in-memory reference point for an open inspector. Partial refreshes
//! can contribute good fields, but never turn missing observations into changes.
use super::{Document, Fact, Outcome, Section, Value};
use crate::system::{attributes::decimal, identity};
use little_clip_core::file_inventory::format_size;
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
};

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub struct Field {
    pub source: PathBuf,
    origin: String,
    pub label: String,
}

impl From<&Fact> for Field {
    fn from(fact: &Fact) -> Self {
        Self {
            source: fact.source.clone(),
            origin: fact.origin.clone(),
            label: fact.label.clone(),
        }
    }
}

/// Holds a single metric, without retaining whole observations.
pub struct Trend {
    pub field: Field,
    pub samples: VecDeque<Sample>,
    pub unavailable: bool,
    unit: Option<String>,
    interrupted: bool,
}

pub struct Sample {
    pub time: u64,
    pub value: f64,
    pub display: String,
    pub gap_before: bool,
}

/// Preserve the distinction between integral counters and scaled measurements.
/// Integers outside the consecutive range of f64 would lose small changes.
fn numeric(fact: &Fact) -> Option<(f64, Option<&str>)> {
    match fact.semantic.as_ref()? {
        Value::Integer(n) if n.unsigned_abs() <= 1 << 53 => Some((*n as f64, None)),
        Value::Measurement { value, unit } if value.is_finite() => Some((*value, Some(unit))),
        _ => None,
    }
}

impl Trend {
    fn start(fact: &Fact) -> Option<Self> {
        let (_, unit) = numeric(fact)?;
        let mut trend = Self {
            field: Field::from(fact),
            samples: VecDeque::new(),
            unit: unit.map(str::to_owned),
            unavailable: false,
            interrupted: false,
        };
        trend.observe(Some(fact));
        Some(trend)
    }

    fn observe(&mut self, next: Option<&Fact>) {
        let point = next.and_then(|fact| {
            let (value, unit) = numeric(fact)?;
            (unit == self.unit.as_deref()).then_some((fact, value))
        });
        let Some((fact, value)) = point else {
            self.unavailable = true;
            self.interrupted = true;
            return;
        };
        if let Some(last) = self.samples.back() {
            if fact.observed_ms == last.time {
                return;
            }
            if fact.observed_ms < last.time {
                // A wall-clock adjustment invalidates the horizontal scale.
                self.samples.clear();
            }
        }
        if self.samples.len() == 60 {
            self.samples.pop_front();
        }
        self.samples.push_back(Sample {
            time: fact.observed_ms,
            value,
            display: fact.display_value().to_owned(),
            gap_before: std::mem::take(&mut self.interrupted),
        });
        self.unavailable = false;
    }
}

/// Preserve a readable reference without retaining the original document.
pub struct Change {
    pub before: String,
    pub difference: Option<String>,
}

enum Quantity {
    Count(u64),
    Bytes(u64),
    Measurement(f64, String),
}

impl Quantity {
    fn from_fact(fact: &Fact) -> Option<Self> {
        match fact.semantic.as_ref()? {
            Value::Measurement { value, unit } if value.is_finite() => {
                Some(Self::Measurement(*value, unit.clone()))
            }
            Value::Integer(n) => {
                let n = u64::try_from(*n).ok()?;
                // Integers also represent device numbers, identifiers and
                // packed flags. Only subtract known counts and byte sizes.
                let count = fact.origin.starts_with("procfs ")
                    || fact.origin == "descriptor metadata sample";
                if count && fact.display_value() == n.to_string() {
                    Some(Self::Count(n))
                } else if fact.display_value() == format_size(n) {
                    Some(Self::Bytes(n))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn difference(&self, fact: &Fact) -> Option<String> {
        match (self, Self::from_fact(fact)?) {
            (Self::Bytes(a), Self::Bytes(b)) => {
                let sign = if b > *a { "+" } else { "-" };
                Some(format!("{sign}{}", format_size(a.abs_diff(b))))
            }
            (Self::Count(a), Self::Count(b)) => {
                Some(format!("{:+}", i128::from(b) - i128::from(*a)))
            }
            (Self::Measurement(a, unit), Self::Measurement(b, next)) if unit == &next => {
                let delta = b - a;
                if !delta.is_finite() || delta.abs() < 0.000001 {
                    return None;
                }
                let sign = if delta > 0. { "+" } else { "-" };
                let suffix = if unit == "%" { "pp" } else { unit };
                Some(format!("{sign}{} {suffix}", decimal(delta.abs())))
            }
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct Comparison {
    baseline: BTreeMap<Field, (String, Option<Quantity>)>,
    pub since_ms: Option<u64>,
    pub compared: usize,
    /// Earlier display values keyed by their row in the *current* document.
    pub earlier: BTreeMap<usize, Change>,
    /// Only unambiguous numeric readings in the current document are eligible.
    pub numeric_rows: Vec<usize>,
    pub trend: Option<Trend>,
    /// Up to two short overview traces, independent of the user's chosen series.
    pub(in crate::system) recent: Vec<Trend>,
}

fn readings(doc: &Document) -> BTreeMap<Field, (usize, &str)> {
    let mut fields = BTreeMap::new();
    for (index, fact) in doc.facts.iter().enumerate() {
        if fact.retained
            || fact.outcome != Outcome::Observed
            || fact.observed_generation != Some(doc.generation)
            || matches!(fact.section(), Section::Notes | Section::Processes)
        {
            continue;
        }
        if let Some(value) = fact.value.as_deref() {
            let key = Field::from(fact);
            // Two observations of the same field cannot be paired reliably.
            fields
                .entry(key)
                .and_modify(|slot| *slot = None)
                .or_insert(Some((index, value)));
        }
    }
    fields
        .into_iter()
        .filter_map(|(k, v)| Some((k, v?)))
        .collect()
}

impl Comparison {
    pub fn start(doc: &Document) -> Self {
        if doc.generation == 0 || !doc.namespace.known() || doc.observation_context().is_none() {
            return Self::default();
        }
        let fields = readings(doc);
        let numeric_rows = numeric_rows(doc, &fields);
        let baseline = fields
            .into_iter()
            .map(|(key, (index, value))| {
                (
                    key,
                    (value.to_owned(), Quantity::from_fact(&doc.facts[index])),
                )
            })
            .collect();
        let mut comparison = Self {
            baseline,
            numeric_rows,
            since_ms: Some(doc.observed_ms),
            ..Self::default()
        };
        comparison.start_traces(doc);
        comparison
    }

    fn start_traces(&mut self, doc: &Document) {
        if let Some(data) = &doc.telemetry {
            for fact in data.sensor_fields(doc, &self.numeric_rows) {
                if self.recent.len() >= 2 {
                    break;
                }
                if !self.recent.iter().any(|t| t.field.source == fact.source)
                    && let Some(trace) = Trend::start(fact)
                {
                    self.recent.push(trace);
                }
            }
            return;
        }
        let labels: &[&str] = if doc.observed_fact("Process start tick").is_some() {
            &["CPU usage", "Resident memory"]
        } else {
            match doc.path.to_str() {
                Some("/proc/stat") => &["CPU busy"],
                Some("/proc/meminfo") => &["Available RAM"],
                Some("/proc/loadavg") => &["1 minute", "Runnable tasks"],
                Some("/proc/pressure/cpu" | "/proc/pressure/memory" | "/proc/pressure/io") => {
                    &["Some · 10 s"]
                }
                _ => return,
            }
        };
        for &key in labels {
            if self.recent.iter().any(|t| t.field.label == key) {
                continue;
            }
            let mut matches = self
                .numeric_rows
                .iter()
                .map(|&i| &doc.facts[i])
                .filter(|fact| fact.label == key);
            if let (Some(fact), None) = (matches.next(), matches.next())
                && let Some(trace) = Trend::start(fact)
            {
                self.recent.push(trace);
            }
        }
    }

    pub fn reset_reference(&mut self, doc: &Document) {
        let recent = std::mem::take(&mut self.recent);
        let trend = self.trend.take();
        *self = Self::start(doc);
        self.trend = trend;
        self.recent = recent;
    }

    pub fn track(&mut self, doc: &Document, index: usize) {
        if !self.numeric_rows.contains(&index) {
            return;
        }
        let Some(fact) = doc.facts.get(index) else {
            return;
        };
        self.trend = Trend::start(fact);
    }

    /// A pause or navigation is a break, even if the next value is unchanged.
    pub fn interrupt(&mut self) {
        for trend in self.recent.iter_mut().chain(&mut self.trend) {
            trend.interrupted = true;
        }
    }

    pub fn refresh(&mut self, previous: &Document, current: &Document) {
        if self.baseline.is_empty()
            || previous.path != current.path
            || previous.generation != current.generation
            || !identity::same_interface(previous, current)
            || !identity::same_observation(previous, current)
            || previous.observed_raw("Process start tick")
                != current.observed_raw("Process start tick")
        {
            *self = Self::start(current);
            return;
        }
        self.earlier.clear();
        self.compared = 0;
        let fields = readings(current);
        self.numeric_rows = numeric_rows(current, &fields);
        for trend in self.recent.iter_mut().chain(&mut self.trend) {
            let next = fields
                .get(&trend.field)
                .map(|(index, _)| &current.facts[*index]);
            trend.observe(next);
        }
        self.start_traces(current);
        for (key, (index, value)) in fields {
            if let Some((old, amount)) = self.baseline.get(&key) {
                self.compared += 1;
                if old != value {
                    let difference = amount
                        .as_ref()
                        .and_then(|a| a.difference(&current.facts[index]));
                    self.earlier.insert(
                        index,
                        Change {
                            before: old.clone(),
                            difference,
                        },
                    );
                }
            }
        }
    }
}

fn numeric_rows(doc: &Document, fields: &BTreeMap<Field, (usize, &str)>) -> Vec<usize> {
    let mut rows: Vec<_> = fields
        .values()
        .map(|(i, _)| *i)
        .filter(|&i| numeric(&doc.facts[i]).is_some())
        .collect();
    rows.sort_unstable();
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{model::Fact, retained_provenance_fixture};

    #[test]
    fn signed_changes_use_exact_counts_byte_units_and_percentage_points() {
        let count = |n| {
            Fact::counter(
                "Runnable",
                n,
                std::path::Path::new("/proc/loadavg"),
                "procfs task counts",
            )
        };
        let large = count(u64::MAX);
        let value = Quantity::from_fact(&large).unwrap();
        assert_eq!(
            value.difference(&count(u64::MAX - 3)).as_deref(),
            Some("-3")
        );
        let mut id = count(2);
        id.origin = "metadata".into();
        assert!(Quantity::from_fact(&id).is_none());
        let mut bytes = count(2048);
        bytes.value = Some("2.0 KiB".into());
        assert_eq!(
            Quantity::Bytes(1024).difference(&bytes).as_deref(),
            Some("+1.0 KiB")
        );
        assert!(value.difference(&bytes).is_none());
        let mut busy = count(0);
        busy.semantic = Some(Value::Measurement {
            value: 12.25,
            unit: "%".into(),
        });
        assert_eq!(
            Quantity::Measurement(11., "%".into())
                .difference(&busy)
                .as_deref(),
            Some("+1.25 pp")
        );
        assert!(
            Quantity::Measurement(11., "W".into())
                .difference(&busy)
                .is_none()
        );
    }

    #[test]
    fn compares_by_source_and_label_across_reordering_and_excludes_gaps_and_duplicates() {
        let mut doc = retained_provenance_fixture();
        doc.facts = ["Available RAM", "Free RAM", "Total RAM", "Dirty pages"]
            .map(|label| Fact::text(label, "2 KiB", "/proc/meminfo".into()))
            .to_vec();
        doc.stamp_fact_generations();
        let mut comparison = Comparison::start(&doc);
        let mut next = doc.clone();
        next.facts.reverse();
        for fact in &mut next.facts {
            fact.value = Some("1 KiB".into());
        }
        next.facts[0].retained = true;
        next.facts[1].outcome = Outcome::PermissionDenied;
        next.facts.push(next.facts[2].clone());
        comparison.refresh(&doc, &next);
        assert_eq!(comparison.compared, 1);
        assert_eq!(comparison.earlier.len(), 1);
        assert_eq!(comparison.earlier[&3].before, "2 KiB");
        assert!(comparison.earlier[&3].difference.is_none());
        comparison.refresh(&next, &doc);
        assert!(comparison.earlier.is_empty());
        assert_eq!(comparison.compared, 4);
    }

    #[test]
    fn tracking_is_bounded_and_interruptions_do_not_join_unrelated_samples() {
        let mut doc = retained_provenance_fixture();
        let mut sensor = Fact::text("Sensor", "12 °C", "/sys/example/temp".into());
        sensor.semantic = Some(Value::Measurement {
            value: 12.0,
            unit: "°C".into(),
        });
        sensor.observed_ms = 1_000;
        doc.facts = vec![
            sensor,
            Fact::text("Label", "12", "/sys/example/name".into()),
        ];
        doc.stamp_fact_generations();
        let mut reference = Comparison::start(&doc);
        assert_eq!(reference.numeric_rows, [0]);
        reference.track(&doc, 0);
        let mut next = doc.clone();
        next.facts.swap(0, 1);
        // Replayed cached values must not add points.
        reference.refresh(&doc, &next);
        assert_eq!(reference.trend.as_ref().unwrap().samples.len(), 1);
        next.facts[1].retained = true;
        next.facts[1].observed_ms = 2_000;
        reference.refresh(&doc, &next);
        assert!(reference.trend.as_ref().unwrap().unavailable);
        next.facts[1].retained = false;
        next.facts[1].semantic = Some(Value::Measurement {
            value: 11.0,
            unit: "V".into(),
        });
        reference.refresh(&doc, &next);
        assert!(reference.trend.as_ref().unwrap().unavailable);
        next.facts[1].semantic = Some(Value::Measurement {
            value: 11.0,
            unit: "°C".into(),
        });
        reference.refresh(&doc, &next);
        reference.reset_reference(&next);
        assert!(reference.trend.as_ref().unwrap().samples[1].gap_before);
        for i in 3..=62 {
            next.facts[1].observed_ms = i * 1_000;
            reference.refresh(&doc, &next);
        }
        let samples = &reference.trend.as_ref().unwrap().samples;
        assert_eq!(samples.len(), 60);
        assert_eq!(samples[0].time, 3_000);
        assert!(!samples[1].gap_before);
        reference.interrupt();
        next.facts[1].observed_ms += 9_000;
        reference.refresh(&doc, &next);
        assert!(
            reference
                .trend
                .as_ref()
                .unwrap()
                .samples
                .back()
                .unwrap()
                .gap_before
        );
        next.generation += 1;
        reference.refresh(&doc, &next);
        assert!(reference.trend.is_none());
    }

    #[test]
    fn a_changed_lifetime_or_unknown_namespace_restarts_the_comparison() {
        let mut doc = retained_provenance_fixture();
        doc.facts = vec![Fact::text(
            "Process start tick",
            "90",
            "/proc/42/stat".into(),
        )];
        doc.stamp_fact_generations();
        let mut next = doc.clone();
        let mut comparison = Comparison::start(&doc);
        next.facts[0].raw = Some("91".into());
        next.facts[0].value = Some("91".into());
        next.observed_ms += 50;
        comparison.refresh(&doc, &next);
        assert_eq!(comparison.since_ms, Some(next.observed_ms));
        assert_eq!(comparison.compared, 0);
        next.namespace.pid = None;
        comparison.refresh(&doc, &next);
        assert!(comparison.since_ms.is_none());
        assert!(comparison.earlier.is_empty());
    }
}
