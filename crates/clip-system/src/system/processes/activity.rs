//! Per-process counters and a bounded sample of open descriptor types.
//! File names, endpoints, command lines and descriptor contents stay private.
use super::{Document, Fact, Relation, stat};
use crate::system::{
    model::{Outcome, Value},
    proc_reports,
};
use little_clip_core::{file_inventory::format_size, kernel_interface};
use rustix::time::{ClockId, clock_gettime};
use std::{
    io::{self, Read},
    os::{fd::AsRawFd, unix::fs::FileTypeExt},
    path::Path,
};

pub(super) fn counters(doc: &mut Document, process: &stat::Stat) {
    let path = doc.path.join("stat");
    let data = &process.activity;
    let hz = rustix::param::clock_ticks_per_second() as f64;
    let boot = clock_gettime(ClockId::Boottime);
    let seconds = boot.tv_sec as f64 + boot.tv_nsec as f64 / 1e9;
    let age = seconds - process.start as f64 / hz;
    if age.is_finite() && age >= 0.0 {
        let mut fact = seconds_fact("Elapsed time", age, &path, process.start.to_string());
        fact.origin = "procfs start tick and boot clock".into();
        doc.facts.push(fact);
    }
    for (label, ticks) in [
        ("User CPU time", data.user),
        ("Kernel CPU time", data.system),
    ] {
        if let Some(ticks) = ticks.filter(|_| hz > 0.0) {
            let value = ticks as f64 / hz;
            doc.facts
                .push(seconds_fact(label, value, &path, ticks.to_string()));
        }
    }
    for (label, number) in [
        ("Virtual size", data.virtual_bytes),
        (
            "Resident memory",
            data.resident_pages
                .and_then(|pages| pages.checked_mul(rustix::param::page_size() as u64)),
        ),
        ("Minor faults", data.minor_faults),
        ("Major faults", data.major_faults),
    ] {
        if let Some(n) = number {
            let mut fact = Fact::counter(label, n, &path, "procfs stat");
            if label == "Resident memory" {
                fact.raw = data.resident_pages.map(|pages| format!("{pages} pages"));
                fact.origin = "procfs stat · approximate resident set".into();
                fact.value = Some(format_size(n));
            } else if label == "Virtual size" {
                fact.value = Some(format_size(n));
            }
            doc.facts.push(fact);
        }
    }
    if let Some(number) = data.last_cpu {
        doc.facts
            .push(Fact::text("Last CPU", number.to_string(), path.clone()));
    }
    if let Some(nice) = data.nice {
        doc.facts
            .push(Fact::text("Nice value", nice.to_string(), path));
    }
}

fn seconds_fact(label: &str, seconds: f64, path: &Path, ticks: String) -> Fact {
    let display = if seconds < 60.0 {
        format!("{seconds:.2} s")
    } else {
        proc_reports::elapsed(seconds as u64)
    };
    let mut fact = Fact::text(label, display, path.to_owned());
    fact.raw = Some(format!("{ticks} ticks"));
    fact.semantic = Some(Value::Measurement {
        value: seconds,
        unit: "s".into(),
    });
    fact.origin = "procfs stat · clock ticks".into();
    fact
}

pub(in crate::system) fn cpu_usage(doc: &Document, old: &Document) -> Option<Fact> {
    let seconds = |doc: &Document, label| match &doc.observed_fact(label)?.semantic {
        Some(Value::Measurement { value, unit }) if unit == "s" => Some(*value),
        _ => None,
    };
    let delta = |label| {
        let amount = seconds(doc, label)? - seconds(old, label)?;
        (amount >= 0.0 && amount.is_finite()).then_some(amount)
    };
    let dt = delta("Elapsed time")?;
    if !(0.1..=15.0).contains(&dt) {
        return None;
    }
    let busy = delta("User CPU time")? + delta("Kernel CPU time")?;
    let usage = busy / dt * 100.0;
    if !usage.is_finite() {
        return None;
    }
    let mut fact = Fact::text("CPU usage", format!("{usage:.1}%"), doc.path.join("stat"));
    fact.raw = Some(format!("{busy:.3} s CPU over {dt:.3} s elapsed"));
    fact.semantic = Some(Value::Measurement {
        value: usage,
        unit: "% of one CPU".into(),
    });
    fact.origin = "process CPU time difference · one logical CPU = 100%".into();
    Some(fact)
}

const FD_LIMIT: usize = 128;
const FD_NAMES: [&str; 6] = [
    "Files",
    "Directories",
    "Sockets",
    "Pipes",
    "Devices",
    "Other",
];

fn descriptor_class(kind: std::fs::FileType) -> usize {
    if kind.is_file() {
        0
    } else if kind.is_dir() {
        1
    } else if kind.is_socket() {
        2
    } else if kind.is_fifo() {
        3
    } else if kind.is_char_device() || kind.is_block_device() {
        4
    } else {
        5
    }
}

fn descriptors(root: &Path) -> io::Result<Vec<Fact>> {
    let path = root.join("fd");
    let dir = proc_reports::pin_proc(&path)?;
    if !dir.metadata()?.is_dir() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let entries = std::fs::read_dir(format!("/proc/self/fd/{}", dir.as_raw_fd()))?;
    let mut counts = [0_u64; FD_NAMES.len()];
    let mut missed = 0;
    let mut truncated = false;
    for (i, entry) in entries.take(FD_LIMIT + 1).enumerate() {
        if i == FD_LIMIT {
            truncated = true;
            break;
        }
        let result = entry
            .and_then(|e| kernel_interface::pin(&e.path(), true))
            .and_then(|p| p.metadata());
        if let Ok(meta) = result {
            counts[descriptor_class(meta.file_type())] += 1;
        } else {
            missed += 1;
        }
    }
    Ok(descriptor_counts(&path, counts, truncated, missed))
}

fn descriptor_counts(
    path: &Path,
    counts: [u64; FD_NAMES.len()],
    truncated: bool,
    missed: usize,
) -> Vec<Fact> {
    let origin = "descriptor metadata sample";
    let mut facts = vec![Fact::counter(
        "Open descriptors",
        counts.iter().sum(),
        path,
        origin,
    )];
    for (label, n) in FD_NAMES.into_iter().zip(counts) {
        if n > 0 {
            facts.push(Fact::counter(label, n, path, origin));
        }
    }
    // Every category is a lower bound when any entry was skipped. A partial
    // sample must never become a point on a trend or a comparable change.
    if truncated || missed > 0 {
        for fact in &mut facts {
            fact.outcome = Outcome::Truncated;
            if let Some(value) = &mut fact.value {
                value.insert(0, '≥');
            }
        }
        facts[0].error = Some(format!(
            "Checked up to {FD_LIMIT} entries · {missed} inaccessible or gone"
        ));
    }
    facts
}

/// The kernel's list can change during the read and covers only this thread.
/// Verify each reported edge. Never infer that an empty list proves no children.
fn children(doc: &Document, parent: &stat::Stat) -> io::Result<(Vec<Relation>, Fact)> {
    let path = doc
        .path
        .join("task")
        .join(parent.pid.to_string())
        .join("children");
    let pinned = proc_reports::pin_proc(&path)?;
    let mut pids = String::new();
    let size = crate::system::collector::open_kernel_attribute(
        &pinned,
        kernel_interface::Filesystem::Proc,
    )?
    .take(4096)
    .read_to_string(&mut pids)?;
    if size == 4096 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let mut targets = Vec::new();
    let mut skipped = 0;
    for token in pids.split_whitespace().take(13) {
        let pid = token
            .parse::<u32>()
            .map_err(|_| io::ErrorKind::InvalidData)?;
        if targets.len() >= 12 {
            skipped += 1;
            break;
        }
        if let Some(link) = child_link(doc, parent, pid) {
            targets.push(link);
        } else {
            skipped += 1;
        }
    }
    let mut fact = Fact::counter(
        "Child links",
        targets.len() as u64,
        &path,
        "leader thread · verified parent and start ticks",
    );
    if skipped != 0 {
        fact.outcome = Outcome::Truncated;
    }
    Ok((targets, fact))
}

fn child_link(doc: &Document, parent: &stat::Stat, pid: u32) -> Option<Relation> {
    if pid == parent.pid || pid == 0 {
        return None;
    }
    let mut link = Relation::new("Child process", doc.path.with_file_name(pid.to_string()));
    if !link.directory
        || link.context?.kind != doc.kind
        || !link
            .context?
            .object
            .same_hierarchy_mount(doc.interface_context?.object)
    {
        return None;
    }
    let child = stat::read(&link.target).ok()?;
    if child.pid != pid
        || child.parent as i64 != i64::from(parent.pid)
        || child.start < parent.start
    {
        return None;
    }
    link.verify_metadata().ok()?;
    link.label = format!("Child process · {} (PID {pid})", child.name);
    link.process_start = Some(child.start);
    Some(link)
}

pub(super) fn resources(doc: &mut Document, selected: &stat::Stat) {
    let descriptors = descriptors(&doc.path);
    let children = children(doc, selected);
    if !stat::read(&doc.path)
        .is_ok_and(|current| (current.pid, current.start) == (selected.pid, selected.start))
    {
        doc.facts.push(Fact::failure(
            "Process resources",
            doc.path.clone(),
            io::ErrorKind::NotFound.into(),
        ));
        return;
    }
    match descriptors {
        Ok(facts) => doc.facts.extend(facts),
        Err(error) => doc.facts.push(Fact::failure(
            "Open descriptors",
            doc.path.join("fd"),
            error,
        )),
    }
    match children {
        Ok((links, fact)) => {
            doc.facts.push(fact);
            doc.relations.extend(links);
        }
        Err(error) => doc.facts.push(Fact::failure(
            "Child links",
            doc.path.join(format!("task/{}/children", selected.pid)),
            error,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::worker;

    fn snapshot(elapsed: f64, user: f64, kernel: f64) -> Document {
        let mut doc = worker::interface(Path::new("/proc/uptime")).unwrap();
        doc.path = "/proc/123".into();
        let source = doc.path.join("stat");
        doc.generation = 5;
        doc.facts = vec![
            Fact::text("Process start tick", "501", source.clone()),
            seconds_fact("Elapsed time", elapsed, &source, "501".into()),
            seconds_fact("User CPU time", user, &source, "123".into()),
            seconds_fact("Kernel CPU time", kernel, &source, "321".into()),
        ];
        doc.stamp_fact_generations();
        doc
    }

    #[test]
    fn process_percent_uses_one_cpu_as_the_unit_and_never_pairs_incompatible_samples() {
        let old = snapshot(35.0, 4.0, 3.0);
        let fresh = snapshot(37.0, 6.0, 4.0);
        let mut result = fresh.clone();
        crate::system::cache::interval(&mut result, &old);
        let cpu = result.observed_fact("CPU usage").unwrap();
        assert_eq!(cpu.value.as_deref(), Some("150.0%"));
        assert_eq!(cpu.observed_generation, Some(5));
        for mut invalid in [
            snapshot(34.0, 5.0, 6.0),
            snapshot(35.0, 4.0, 4.0),
            snapshot(55.0, 5.0, 6.0),
            snapshot(37.0, 2.0, 12.0),
        ] {
            crate::system::cache::interval(&mut invalid, &old);
            assert!(invalid.observed_fact("CPU usage").is_none());
        }
        for n in 0..5 {
            let mut invalid = fresh.clone();
            match n {
                0 => invalid.facts[0].raw = Some("502".into()),
                1 => invalid.facts[2].retained = true,
                2 => invalid.generation = 6,
                3 => invalid.namespace.pid = None,
                _ => invalid.last_error = Some("Observation lost".into()),
            }
            crate::system::cache::interval(&mut invalid, &old);
            assert!(invalid.observed_fact("CPU usage").is_none());
        }
    }

    #[test]
    fn partial_counts_stay_visible_but_out_of_changes_and_tracking() {
        use crate::system::overview::Comparison;
        let mut doc = snapshot(35., 4., 3.);
        let path = doc.path.join("fd");
        doc.facts = descriptor_counts(&path, [45, 0, 18, 2, 1, 0], false, 0);
        doc.stamp_fact_generations();
        let mut comparison = Comparison::start(&doc);
        let socket = doc.facts.iter().position(|f| f.label == "Sockets").unwrap();
        assert!(comparison.numeric_rows.contains(&socket));
        comparison.track(&doc, socket);
        for (capped, missed) in [(true, 0), (false, 2)] {
            let mut partial = doc.clone();
            partial.facts = descriptor_counts(&path, [21, 0, 1, 2, 1, 0], capped, missed);
            partial.stamp_fact_generations();
            assert_eq!(partial.facts[socket].display_value(), "≥1");
            assert!(
                partial
                    .facts
                    .iter()
                    .all(|f| f.outcome == Outcome::Truncated)
            );
            comparison.refresh(&doc, &partial);
            assert!(comparison.earlier.is_empty());
            assert!(comparison.numeric_rows.is_empty());
            assert!(comparison.trend.as_ref().unwrap().unavailable);
        }
    }

    #[test]
    fn descriptors_report_types_without_file_names_or_target_contents() {
        let marker = tempfile::Builder::new()
            .prefix("fd-content-stays-private-")
            .tempfile()
            .unwrap();
        let root = Path::new("/proc").join(std::process::id().to_string());
        let records = descriptors(&root).unwrap();
        assert_eq!(records[0].label, "Open descriptors");
        let json = serde_json::to_string(&records).unwrap();
        assert!(!json.contains("fd-content-stays-private"));
        assert!(!json.contains(&marker.path().to_string_lossy().to_string()));
        assert!(descriptors(marker.path().parent().unwrap()).is_err());
        if records[0].outcome == Outcome::Observed {
            assert!(records.iter().any(|f| f.label == "Files"));
        }
    }

    #[test]
    fn replacement_process_never_receives_old_descriptor_counts_or_child_links() {
        let root = Path::new("/proc").join(std::process::id().to_string());
        let mut doc = worker::interface(&root).unwrap();
        let mut stale = stat::read(&root).unwrap();
        stale.start = stale.start.wrapping_add(1);
        resources(&mut doc, &stale);
        assert!(doc.observed_fact("Open descriptors").is_none());
        assert!(doc.relations.iter().all(|r| r.process_start.is_none()));
        assert!(
            doc.facts
                .iter()
                .any(|f| f.label == "Process resources" && f.outcome == Outcome::Missing)
        );
    }
}
