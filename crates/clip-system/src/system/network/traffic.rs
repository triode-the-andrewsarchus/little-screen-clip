//! Interpret only counters included in a correlated link response. No polling,
//! extra messages or sysfs statistics reads are required.
use super::{Document, Fact, Link, Outcome, Path, Value};
use crate::system::model::{TrafficSample, rate, sample_ms};
use little_clip_core::{file_inventory::format_size, rtnetlink::Counter};

pub(in crate::system) const RX: &str = "Traffic received";
pub(in crate::system) const TX: &str = "Traffic sent";

pub(super) fn record(doc: &mut Document, root: &Path, link: &Link) {
    let Some((rx, tx)) = &link.counters else {
        return;
    };
    let time = sample_ms();
    for (label, counter) in [(RX, rx), (TX, tx)] {
        let Counter {
            bytes,
            packets,
            errors,
            dropped,
        } = *counter;
        let sample = TrafficSample {
            bytes,
            packets,
            errors,
            dropped,
            sample_ms: time,
            per_second: None,
        };
        let mut f = Fact::text(
            label,
            format!(
                "{} · {packets} packets · {errors} errors · {dropped} dropped",
                format_size(bytes)
            ),
            root.into(),
        );
        f.raw = Some(format!(
            "{bytes} bytes · {packets} packets · {errors} errors · {dropped} dropped"
        ));
        f.origin = "rtnetlink · IFLA_STATS64 · current namespace".into();
        f.semantic = Some(Value::Traffic(Box::new(sample)));
        doc.facts.push(f);
    }
}

pub(in crate::system) fn sample<'a>(doc: &'a Document, label: &str) -> Option<&'a TrafficSample> {
    let fact = doc.observed_fact(label)?;
    let Value::Traffic(data) = fact.semantic.as_ref()? else {
        return None;
    };
    (fact.observed_generation == Some(doc.generation)).then_some(data)
}

fn matching_interface(current: &Document, old: &Document) -> bool {
    ["Interface name", "Interface index", "MAC address"]
        .iter()
        .all(|label| {
            let Some(fact) = current.observed_fact(label) else {
                return false;
            };
            old.observed_fact(label).is_some_and(|prev| {
                fact.observed_generation == Some(current.generation)
                    && prev.observed_generation == Some(old.generation)
                    && prev.source == fact.source
                    && fact.raw.is_some()
                    && fact.raw == prev.raw
            })
        })
}

pub(in crate::system) fn interval(doc: &mut Document, old: &Document) {
    if !matching_interface(doc, old) {
        return;
    }
    for fact in doc.facts.iter_mut().filter(|f| {
        !f.retained
            && f.outcome == Outcome::Observed
            && f.observed_generation == Some(doc.generation)
    }) {
        let Some(Value::Traffic(now)) = &mut fact.semantic else {
            continue;
        };
        let Some(before) = sample(old, &fact.label) else {
            continue;
        };
        let Some(ms) = now.sample_ms.checked_sub(before.sample_ms) else {
            continue;
        };
        if now.packets >= before.packets
            && now.errors >= before.errors
            && now.dropped >= before.dropped
        {
            now.per_second = rate(now.bytes, before.bytes, ms);
        }
    }
}
