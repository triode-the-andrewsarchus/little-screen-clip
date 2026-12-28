//! Linux reports a 512-byte sector in diskstats and a 1024-byte block in
//! partitions, independently of the physical sector size. Only the named
//! table is read. Verified sysfs links are metadata-only navigation targets.
use super::{Document, Fact, Relation, Value, invalid};
use crate::system::model::{BlockMetric, BlockRecord, IoSample, Outcome, rate, sample_ms};
use little_clip_core::{
    file_inventory::format_size,
    kernel_interface::{Filesystem, Kind, MountIdentity},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
};

const ROWS: usize = 192;
pub(in crate::system) const IO: &str = "/proc/diskstats";
pub(in crate::system) const PARTITIONS: &str = "/proc/partitions";

fn number<T: std::str::FromStr>(token: &str) -> io::Result<T> {
    token.parse().map_err(|_| invalid())
}

fn column(row: &[&str], idx: usize) -> io::Result<u64> {
    number(row.get(idx).ok_or_else(invalid)?)
}

fn bytes(row: &[&str], idx: usize, scale: u64) -> io::Result<u64> {
    column(row, idx)?.checked_mul(scale).ok_or_else(invalid)
}

fn record(line: &str, activity: bool, now: u64) -> io::Result<BlockRecord> {
    let fields: Vec<_> = line.split_whitespace().take(20).collect();
    let [major, minor, third, tail @ ..] = fields.as_slice() else {
        return Err(invalid());
    };
    let device = (number(major)?, number(minor)?);
    let (name, metric) = if activity {
        let io = IoSample {
            reads: column(tail, 0)?,
            read_bytes: bytes(tail, 2, 512)?,
            writes: column(tail, 4)?,
            written_bytes: bytes(tail, 6, 512)?,
            pending: column(tail, 8)?,
            sample_ms: now,
            per_second: None,
        };
        (*third, BlockMetric::Io(io))
    } else {
        let [name] = tail else {
            return Err(invalid());
        };
        (*name, BlockMetric::Capacity(bytes(&fields, 2, 1024)?))
    };
    if name.len() > 128 || name.contains(['/', '\0']) || name.chars().any(char::is_control) {
        return Err(invalid());
    }
    Ok(BlockRecord {
        device,
        name: name.to_owned(),
        metric,
    })
}

impl BlockRecord {
    pub(in crate::system) fn sysfs(&self) -> PathBuf {
        let (major, minor) = self.device;
        PathBuf::from(format!("/sys/dev/block/{major}:{minor}"))
    }

    pub(in crate::system) fn key(&self) -> String {
        let (major, minor) = self.device;
        format!("{} · {major}:{minor}", self.name)
    }

    fn summary(&self) -> String {
        match &self.metric {
            BlockMetric::Capacity(size) => format_size(*size),
            // Field comparisons use counters throughout the observation. Rates
            // are an additional reading shown by the chart and row detail.
            BlockMetric::Io(io) => format!(
                "{} read · {} written · {} in flight",
                format_size(io.read_bytes),
                format_size(io.written_bytes),
                io.pending
            ),
        }
    }
}

pub(super) fn decode(path: &str, text: &str) -> io::Result<Vec<Fact>> {
    let activity = path == IO;
    let now = sample_ms();
    let mut seen = BTreeSet::new();
    let mut facts = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        if !activity
            && line
                .split_whitespace()
                .eq(["major", "minor", "#blocks", "name"])
        {
            continue;
        }
        if facts.len() == ROWS {
            facts.push(Fact::failure(
                "Block inventory",
                path.into(),
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!("First {ROWS} rows shown"),
                ),
            ));
            break;
        }
        let row = record(line, activity, now)?;
        if !seen.insert(row.device) {
            return Err(invalid());
        }
        let mut fact = Fact::text(row.key(), row.summary(), path.into());
        fact.origin = if activity {
            "procfs diskstats · 512-byte sectors"
        } else {
            "procfs partitions · 1024-byte blocks"
        }
        .into();
        fact.raw = Some(line.trim().into());
        fact.semantic = Some(Value::Block(Box::new(row)));
        facts.push(fact);
    }
    facts.insert(
        0,
        Fact::counter(
            "Block rows",
            seen.len() as u64,
            Path::new(path),
            "procfs block inventory",
        ),
    );
    Ok(facts)
}

pub(in crate::system) fn records(doc: &Document) -> impl Iterator<Item = &BlockRecord> {
    doc.facts.iter().filter_map(|f| match &f.semantic {
        Some(Value::Block(row)) if f.outcome == Outcome::Observed && !f.retained => {
            Some(row.as_ref())
        }
        _ => None,
    })
}

pub(super) fn link(doc: &mut Document) {
    let Ok(sysroot) = MountIdentity::directory(Path::new("/sys")) else {
        return;
    };
    let links: Vec<_> = records(doc)
        .filter_map(|row| {
            // Never form a navigation path from a report-supplied name.
            let rel = Relation::new(row.key(), row.sysfs());
            let ctx = rel.context?;
            let sysfs = Kind::Kernel {
                filesystem: Filesystem::Sysfs,
            };
            if !rel.directory || ctx.kind != sysfs || !ctx.object.same_hierarchy_mount(sysroot) {
                return None;
            }
            let resolved = std::fs::canonicalize(&rel.target).ok()?;
            if !resolved.starts_with("/sys/devices") || resolved.file_name()? != row.name.as_str() {
                return None;
            }
            rel.verify_metadata().ok()?;
            Some(rel)
        })
        .collect();
    doc.relations.extend(links);
}

impl IoSample {
    fn rates(&self, old: &Self) -> Option<(u64, u64)> {
        let ms = self.sample_ms.checked_sub(old.sample_ms)?;
        if self.reads < old.reads || self.writes < old.writes {
            return None;
        }
        Some((
            rate(self.read_bytes, old.read_bytes, ms)?,
            rate(self.written_bytes, old.written_bytes, ms)?,
        ))
    }
}

fn links(doc: &Document) -> BTreeMap<&Path, &Relation> {
    doc.relations
        .iter()
        .filter(|r| {
            r.identity.is_some() && r.context.is_some() && r.target.starts_with("/sys/dev/block")
        })
        .map(|r| (r.target.as_path(), r))
        .collect()
}

pub(super) fn interval(doc: &mut Document, old: &Document) {
    let previous = links(old);
    let stable: BTreeSet<_> = links(doc)
        .iter()
        .filter_map(|(path, link)| {
            let last = previous.get(path)?;
            (link.context == last.context && link.identity == last.identity)
                .then(|| path.to_path_buf())
        })
        .collect();
    let before: BTreeMap<_, _> = records(old).map(|r| (r.device, r)).collect();
    for fact in doc
        .facts
        .iter_mut()
        .filter(|f| !f.retained && f.outcome == Outcome::Observed)
    {
        let Some(Value::Block(row)) = &mut fact.semantic else {
            continue;
        };
        if !stable.contains(&row.sysfs()) {
            continue;
        }
        let Some(prev) = before.get(&row.device).filter(|old| old.name == row.name) else {
            continue;
        };
        if let (BlockMetric::Io(current), BlockMetric::Io(old)) = (&mut row.metric, &prev.metric) {
            current.per_second = current.rates(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::retained_provenance_fixture;

    const TEXT: &str =
        "8 0 diskA 2 3 10 1 5 2 70 4 3 12 17\n8 1 diskA1 2 3 10 1 5 2 10 4 2 12 17\n";

    #[test]
    fn capacities_and_activity_use_distinct_units_without_summing_partitions() {
        let fields = decode(PARTITIONS, "major minor  #blocks  name\n\n8 0 diskA\n");
        assert!(fields.is_err());
        let fields = decode(
            PARTITIONS,
            "major minor  #blocks  name\n\n8 0 512 diskA\n8 1 16 diskA1\n",
        )
        .unwrap();
        assert_eq!(fields[0].display_value(), "2");
        assert_eq!(fields[1].display_value(), "512.0 KiB");
        assert_eq!(fields[2].display_value(), "16.0 KiB");
        let fields = decode(IO, TEXT).unwrap();
        assert_eq!(
            fields[1].display_value(),
            "5.0 KiB read · 35.0 KiB written · 3 in flight"
        );
        for bad in [
            TEXT.repeat(2),
            TEXT.replace("10 1", "-2 1"),
            TEXT.replace("diskA", "a/b"),
            TEXT.replace("10 1", "18446744073709551615 1"),
            "8 0 diskA 0 0".into(),
        ] {
            assert!(decode(IO, &bad).is_err());
        }
    }

    #[test]
    fn oversized_table_keeps_whole_records_and_marks_the_omission() {
        let rows: String = (0..ROWS + 7)
            .map(|i| format!("8 {i} 10 vol{i}\n"))
            .collect();
        let fields = decode(PARTITIONS, &rows).unwrap();
        assert_eq!(fields[0].display_value(), ROWS.to_string());
        assert_eq!(fields.len(), ROWS + 2);
        let omitted = fields.last().unwrap();
        assert_eq!(omitted.outcome, Outcome::Truncated);
        assert!(omitted.error.as_deref().unwrap().contains("rows shown"));
    }

    fn sample() -> Document {
        let mut doc = retained_provenance_fixture();
        doc.path = IO.into();
        doc.facts = decode(IO, TEXT).unwrap();
        doc.stamp_fact_generations();
        let mut rel = Relation::new("clock fixture", "/proc/uptime".into());
        rel.target = "/sys/dev/block/8:0".into();
        doc.relations = vec![rel];
        doc
    }

    fn rates(fact: &Fact) -> Option<(u64, u64)> {
        let Value::Block(row) = fact.semantic.as_ref()? else {
            return None;
        };
        let BlockMetric::Io(io) = &row.metric else {
            return None;
        };
        io.per_second
    }

    #[test]
    fn an_idle_disk_does_not_change_just_because_a_second_sample_arrived() {
        let old = sample();
        let mut current = old.clone();
        let mut changes = crate::system::overview::Comparison::start(&old);
        let Some(Value::Block(row)) = &mut current.facts[1].semantic else {
            unreachable!()
        };
        let BlockMetric::Io(io) = &mut row.metric else {
            unreachable!()
        };
        io.sample_ms += 1000;
        interval(&mut current, &old);
        changes.refresh(&old, &current);
        assert_eq!(rates(&current.facts[1]), Some((0, 0)));
        assert_eq!(changes.compared, current.facts.len());
        assert!(changes.earlier.is_empty());
    }

    #[test]
    fn interval_requires_exact_identity_valid_counters_and_adjacent_time() {
        let old = sample();
        let mut current = old.clone();
        for f in &mut current.facts {
            if let Some(Value::Block(row)) = &mut f.semantic
                && let BlockMetric::Io(io) = &mut row.metric
            {
                io.sample_ms += 2000;
                io.read_bytes += 32768;
                io.written_bytes += 8192;
                io.pending = 0; // a gauge may legitimately decrease
                f.value = Some(row.summary());
            }
        }
        let mut valid = current.clone();
        interval(&mut valid, &old);
        assert_eq!(
            valid.facts[1].display_value(),
            "37.0 KiB read · 43.0 KiB written · 0 in flight"
        );
        assert_eq!(rates(&valid.facts[1]), Some((16384, 4096)));
        assert!(rates(&valid.facts[2]).is_none());
        for index in 0..8 {
            let mut invalid = current.clone();
            let Some(Value::Block(row)) = &mut invalid.facts[1].semantic else {
                unreachable!()
            };
            let BlockMetric::Io(io) = &mut row.metric else {
                unreachable!()
            };
            match index {
                0 => io.sample_ms += 60000,
                1 => io.read_bytes = 0,
                2 => io.writes = 0,
                3 => row.name = "reused".into(),
                4 => invalid.relations[0].identity.as_mut().unwrap().push(0),
                5 => invalid.relations[0].context = None,
                6 => invalid.facts[1].retained = true,
                _ => invalid.relations.clear(),
            }
            interval(&mut invalid, &old);
            assert!(rates(&invalid.facts[1]).is_none());
        }
    }
}
