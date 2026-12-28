//! Passive CPU topology, cache sharing and policy observations from sysfs.
#[cfg(target_arch = "x86_64")]
mod identification;
mod maps;
#[cfg(any(test, feature = "ui"))]
mod ui;
use super::{
    Document, Relation,
    attributes::{self, Context, Family},
    collector::Reads,
    model::{Fact, Outcome, Value},
};
use serde::{Deserialize, Serialize};
use std::{io, path::Path};
#[cfg(any(test, feature = "ui"))]
pub use ui::{inspector, paint};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cpu {
    pub role: String,
    pub summary: String,
    pub bins: Vec<maps::Bin>,
    pub memberships: Vec<String>,
    pub focus: Option<usize>,
    pub coverage: Outcome,
    pub retained: bool,
}
struct Member {
    label: String,
    ranges: Option<Vec<(u32, u32)>>,
}
use super::buses::parse_numbered as numbered;

pub(super) const ROOT: &str = "/sys/devices/system/cpu";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Root,
    Logical(u32),
    Topology(u32),
    CacheRoot(u32),
    Cache(u32),
    FrequencyRoot,
    Policy,
}

pub(super) fn group(path: &Path, root: &Path) -> Option<Group> {
    use super::identity::MountIdentity;

    let path = path.canonicalize().ok()?;
    let ancestor = path
        .ancestors()
        .take(4)
        .find(|candidate| super::boot_firmware::same_object(candidate, root))?;
    let hierarchy = MountIdentity::directory(ancestor).ok()?;
    let selected = MountIdentity::directory(&path).ok()?;
    if hierarchy != selected && !hierarchy.same_hierarchy_mount(selected) {
        return None;
    }
    let relative = path
        .strip_prefix(ancestor)
        .ok()?
        .iter()
        .map(|name| name.to_str())
        .collect::<Option<Vec<_>>>()?;
    match relative.as_slice() {
        [] => Some(Group::Root),
        ["cpufreq"] => Some(Group::FrequencyRoot),
        ["cpufreq", policy] if numbered(policy, "policy").is_some() => Some(Group::Policy),
        [cpu] => numbered(cpu, "cpu").map(Group::Logical),
        [cpu, "topology"] => numbered(cpu, "cpu").map(Group::Topology),
        [cpu, "cache"] => numbered(cpu, "cpu").map(Group::CacheRoot),
        [cpu, "cpufreq"] if numbered(cpu, "cpu").is_some() => Some(Group::Policy),
        [cpu, "cache", index] if numbered(index, "index").is_some() => {
            numbered(cpu, "cpu").map(Group::Cache)
        }
        _ => None,
    }
}

pub(super) fn directory_group(
    sys: &Path,
    kind: little_clip_core::kernel_interface::Kind,
) -> Option<(Option<std::path::PathBuf>, String)> {
    use little_clip_core::kernel_interface::{Filesystem, Kind};
    let name = sys.file_name()?.to_str()?;
    if Context::discover(sys).family != Family::Cpu {
        return None;
    }
    let number = numbered(name, "cpu")?;
    let role = match kind {
        Kind::Character { major: 202, minor } if minor == number => "MSR interface (unopened)",
        Kind::Character { major: 203, minor } if minor == number => "CPUID interface (unopened)",
        Kind::Kernel {
            filesystem: Filesystem::DeviceNodes,
        } => "Logical CPU directory",
        _ => return None,
    };
    Some((Some(sys.into()), role.into()))
}
fn observe(
    document: &mut Document,
    reads: &mut Reads,
    root: &Path,
    path: &Path,
    name: &str,
) -> Option<Fact> {
    let rule = attributes::cpu_rule(path, root, name)?;
    Some(reads.observe(document, path, &rule))
}
fn membership(
    document: &mut Document,
    reads: &mut Reads,
    root: &Path,
    path: &Path,
    name: &str,
) -> Member {
    let fact = observe(document, reads, root, path, name);
    let label = fact
        .as_ref()
        .map_or_else(|| name.into(), |fact| fact.label.clone());
    let ranges = fact.and_then(|fact| match fact.semantic {
        Some(Value::CpuList(ranges)) if fact.outcome == Outcome::Observed => Some(ranges),
        _ => None,
    });
    Member { label, ranges }
}
fn root_sets(document: &mut Document, reads: &mut Reads, root: &Path) -> Vec<Member> {
    [
        "online",
        "present",
        "possible",
        "offline",
        "isolated",
        "nohz_full",
    ]
    .map(|name| membership(document, reads, root, root, name))
    .into()
}
/// Keep the selected mask first among additional sets. These fields were
/// already accepted by the attribute or topology collector.
fn include_masks(document: &Document, members: &mut Vec<Member>) -> Option<usize> {
    let selected = document.facts.iter().find(|fact| {
        fact.source == document.path
            && fact.outcome == Outcome::Observed
            && !fact.retained
            && matches!(fact.semantic, Some(Value::CpuList(_)))
    });
    let related = ["Package CPUs", "Policy CPUs", "Affected CPUs"]
        .into_iter()
        .filter_map(|key| document.observed_fact(key));
    for fact in selected.into_iter().chain(related) {
        if let Some(Value::CpuList(ranges)) = &fact.semantic
            && !members.iter().any(|member| member.label == fact.label)
        {
            members.push(Member {
                label: fact.label.clone(),
                ranges: Some(ranges.clone()),
            });
        }
    }
    let label = &selected?.label;
    members.iter().position(|member| &member.label == label)
}

pub(super) fn collect(
    document: &mut Document,
    sys: &Path,
    root: &Path,
    reads: &mut Reads,
    checkpoint: &mut dyn FnMut(&Document),
) {
    let Some(group) = group(sys, root) else {
        return;
    };
    let mut members = root_sets(document, reads, root);
    let root_count = members.len();
    let (logical, summary) = match group {
        Group::Cache(id) => {
            observe_group(document, reads, root, sys);
            members.push(membership(document, reads, root, sys, "shared_cpu_list"));
            let summary = format!(
                "L{} · {} · {}",
                value(document, "Cache level"),
                value(document, "Cache type"),
                value(document, "Cache size")
            );
            (Some(id), summary)
        }
        Group::Policy => {
            observe_group(document, reads, root, sys);
            members.push(membership(document, reads, root, sys, "related_cpus"));
            let summary = format!(
                "{} · {} · {}",
                sys.file_name().unwrap_or_default().to_string_lossy(),
                value(document, "Governor"),
                value(document, "Requested/current policy frequency")
            );
            (None, summary)
        }
        Group::Logical(id) | Group::Topology(id) | Group::CacheRoot(id) => {
            let summary = logical_cpu(document, reads, root, id, &mut members, checkpoint);
            (Some(id), summary)
        }
        Group::Root | Group::FrequencyRoot => {
            inventory(document, sys);
            (None, String::new())
        }
    };
    let default_focus = (members.len() > root_count).then_some(root_count);
    let requested_focus = include_masks(document, &mut members);
    // Include every observed mask, including reserved/offline IDs beyond the
    // possible set and useful sets whose other domain attributes were denied.
    let domain = attributes::merge_cpu_ranges(
        members
            .iter()
            .filter_map(|member| member.ranges.as_ref())
            .flat_map(|ranges| ranges.iter().copied())
            .collect(),
    );
    let bins = maps::bins(&domain, &members, logical);
    let coverage = document
        .facts
        .iter()
        .filter(|fact| fact.source.starts_with(root))
        .find(|fact| !matches!(fact.outcome, Outcome::Observed | Outcome::Missing))
        .map_or_else(
            || {
                if bins.is_empty() {
                    Outcome::Missing
                } else {
                    Outcome::Observed
                }
            },
            |fact| fact.outcome.clone(),
        );
    let mut data = Cpu {
        role: role(group).into(),
        summary,
        bins,
        memberships: members.into_iter().map(|member| member.label).collect(),
        focus: requested_focus.or(default_focus),
        coverage,
        retained: false,
    };
    if let Some(index) = requested_focus {
        data.summary = format!(
            "{} · {} reported CPU IDs",
            data.memberships[index],
            count_label(data.count(index))
        );
    } else if group == Group::Root {
        data.summary = format!(
            "{} online · {} present · {} possible logical CPUs",
            count_label(data.count(0)),
            count_label(data.count(1)),
            count_label(data.count(2))
        );
    } else if group == Group::FrequencyRoot {
        let count = document
            .relations
            .iter()
            .filter(|r| r.label == "Frequency policy")
            .count();
        data.summary = format!("{count} observed frequency policies · system CPU membership");
    }
    if document.interface_directory
        && matches!(
            document.kind,
            little_clip_core::kernel_interface::Kind::Kernel {
                filesystem: little_clip_core::kernel_interface::Filesystem::Sysfs
            }
        )
    {
        document.title.clone_from(&data.role);
    }
    document.cpu = Some(data);
    document.facts.push(Fact::text("CPU interpretation","Topology IDs and sibling sets are kernel-reported and can have architecture defaults. Policy frequency can be a requested P-state; it is not a guaranteed instantaneous hardware clock. No CPUID or MSR device is opened.",sys.into()));
    checkpoint(document);
}
fn count_label(count: Option<u32>) -> String {
    count.map_or_else(|| "unavailable".into(), |count| count.to_string())
}
fn role(group: Group) -> &'static str {
    match group {
        Group::Cache(_) => "CPU cache",
        Group::Policy => "CPU frequency policy",
        Group::Logical(_) | Group::Topology(_) | Group::CacheRoot(_) => "Logical CPU topology",
        Group::Root => "CPU topology",
        Group::FrequencyRoot => "CPU frequency policies",
    }
}
fn value<'a>(document: &'a Document, label: &str) -> &'a str {
    document
        .facts
        .iter()
        .find(|fact| fact.label == label && fact.outcome == Outcome::Observed)
        .and_then(|fact| fact.value.as_deref())
        .unwrap_or("unavailable")
}
fn logical_cpu(
    document: &mut Document,
    reads: &mut Reads,
    root: &Path,
    id: u32,
    members: &mut Vec<Member>,
    checkpoint: &mut dyn FnMut(&Document),
) -> String {
    let cpu = root.join(format!("cpu{id}"));
    #[cfg(target_arch = "x86_64")]
    identification::collect(document, &cpu, id);
    let topology = cpu.join("topology");
    for name in [
        "physical_package_id",
        "core_id",
        "die_id",
        "cluster_id",
        "core_cpus_list",
        "package_cpus_list",
        "core_siblings_list",
    ] {
        observe(document, reads, root, &topology, name);
    }
    let mut smt = membership(document, reads, root, &topology, "core_cpus_list");
    if smt.ranges.is_none() {
        smt = membership(document, reads, root, &topology, "thread_siblings_list");
    }
    members.push(smt);
    document
        .relations
        .push(Relation::new("CPU topology", topology));
    let policy = cpu.join("cpufreq");
    if let Ok(target) = policy.canonicalize()
        && group(&target, root) == Some(Group::Policy)
    {
        document
            .relations
            .push(Relation::new("Frequency policy", target.clone()));
        observe_group(document, reads, root, &target);
    }
    checkpoint(document);
    caches(document, reads, root, &cpu.join("cache"), checkpoint);
    inventory(document, &cpu);
    let status = members[0]
        .ranges
        .as_ref()
        .map_or("online status unavailable", |ranges| {
            if ranges
                .iter()
                .any(|(first, last)| (*first..=*last).contains(&id))
            {
                "Online"
            } else {
                "Offline in observed online set"
            }
        });
    format!(
        "cpu{id} · Package {} · Core {} · {status} · {}",
        value(document, "Package"),
        value(document, "Core"),
        value(document, "Requested/current policy frequency")
    )
}
fn observe_group(document: &mut Document, reads: &mut Reads, root: &Path, sys: &Path) {
    for rule in attributes::cpu_rules(sys, root) {
        reads.observe(document, sys, &rule);
    }
}
fn caches(
    document: &mut Document,
    reads: &mut Reads,
    root: &Path,
    cache: &Path,
    checkpoint: &mut dyn FnMut(&Document),
) {
    let entries = match std::fs::read_dir(cache) {
        Ok(entries) => entries,
        Err(error) => {
            document
                .facts
                .push(Fact::failure("Cache inventory", cache.into(), error));
            return;
        }
    };
    let (paths, coverage) = super::buses::select_children(
        entries,
        |entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| numbered(name, "index").is_some())
        },
        8,
    );
    if coverage != Outcome::Observed {
        document.facts.push(Fact::failure(
            "Cache inventory",
            cache.into(),
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Cache inventory incomplete or capped",
            ),
        ));
    }
    for path in paths {
        if !matches!(group(&path, root), Some(Group::Cache(_))) {
            continue;
        }
        document
            .relations
            .push(Relation::new("CPU cache", path.clone()));
        // Preserve units, source and observation provenance for each index.
        let index = path.file_name().unwrap_or_default().to_string_lossy();
        for rule in attributes::cpu_rules(&path, root) {
            let mut fact = reads.fact(&path, &rule);
            if fact.outcome != Outcome::Missing {
                fact.label = format!("{index} · {}", fact.label);
                document.facts.push(fact);
            }
        }
        checkpoint(document);
    }
}
fn inventory(document: &mut Document, root: &Path) {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) => {
            document.facts.push(Fact::failure(
                "CPU relationship inventory",
                root.into(),
                error,
            ));
            return;
        }
    };
    let mut candidates = Vec::new();
    for (index, entry) in entries.enumerate().take(257) {
        if index == 256 {
            document.facts.push(Fact::failure(
                "CPU relationship inventory",
                root.into(),
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "CPU inventory capped at 256 entries",
                ),
            ));
            break;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                document.facts.push(Fact::failure(
                    "CPU relationship inventory",
                    root.into(),
                    error,
                ));
                continue;
            }
        };
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let label = if numbered(&name, "cpu").is_some() {
            "Logical CPU"
        } else if numbered(&name, "node").is_some() {
            "NUMA node"
        } else if numbered(&name, "policy").is_some() {
            "Frequency policy"
        } else if name == "cpufreq" {
            "Frequency policies"
        } else {
            continue;
        };
        candidates.push((entry.path(), label));
    }
    // Keep numerically adjacent CPUs and policies together. Sort before
    // the display cap so low-numbered registrations stay reachable.
    candidates.sort_by(|(a, _), (b, _)| {
        little_clip_core::natural_sort::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy())
    });
    for (path, label) in candidates {
        if document.relations.len() >= 96 {
            document.facts.push(Fact::failure(
                "CPU relationship inventory",
                root.into(),
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "CPU relationship display capped at 96 links",
                ),
            ));
            break;
        }
        match path.canonicalize() {
            Ok(target) => document.relations.push(Relation::new(label, target)),
            Err(error) => document.facts.push(Fact::failure(label, path, error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    #[test]
    fn related_cpus_and_policies_follow_numeric_order() {
        let (root, mut doc, _) = fixture();
        doc.relations.clear();
        for name in ["cpu11", "cpu4", "policy22", "policy2"] {
            std::fs::create_dir(root.path().join(name)).unwrap();
        }
        inventory(&mut doc, root.path());
        let names: Vec<_> = doc
            .relations
            .iter()
            .map(|r| r.target.file_name().unwrap().to_string_lossy())
            .collect();
        assert_eq!(names, ["cpu4", "cpu11", "policy2", "policy22"]);
    }

    fn fixture() -> (tempfile::TempDir, Document, Reads) {
        let root = tempfile::tempdir().unwrap();
        let cpu = root.path().join("cpu/cpu3");
        std::fs::create_dir_all(cpu.join("topology")).unwrap();
        std::fs::create_dir_all(cpu.join("cpufreq")).unwrap();
        std::fs::create_dir_all(cpu.join("cache/index0")).unwrap();
        let subsystem = root.path().join("bus/cpu");
        std::fs::create_dir_all(&subsystem).unwrap();
        std::os::unix::fs::symlink(&subsystem, cpu.join("subsystem")).unwrap();
        let mut document = super::super::worker::interface(Path::new("/proc/uptime")).unwrap();
        document.path = cpu.clone();
        document.interface_directory = true;
        document.kind = little_clip_core::kernel_interface::Kind::Kernel {
            filesystem: little_clip_core::kernel_interface::Filesystem::Sysfs,
        };
        document.facts.clear();
        let mut values = BTreeMap::new();
        for (name, value) in [
            ("online", "3"),
            ("possible", "3,9"),
            ("present", "3,9"),
            ("offline", "9"),
            ("isolated", ""),
            ("nohz_full", ""),
            ("cpu3/topology/physical_package_id", "0"),
            ("cpu3/topology/core_id", "7"),
            ("cpu3/topology/core_cpus_list", "3,9"),
            ("cpu3/topology/package_cpus_list", "3,9"),
            ("cpu3/cpufreq/scaling_cur_freq", "4200000"),
            ("cpu3/cpufreq/scaling_governor", "schedutil"),
            ("cpu3/cpufreq/related_cpus", "3 9"),
            ("cpu3/cpufreq/affected_cpus", "3"),
            ("cpu3/cache/index0/level", "1"),
            ("cpu3/cache/index0/type", "Data"),
            ("cpu3/cache/index0/size", "48K"),
            ("cpu3/cache/index0/shared_cpu_list", "3,9"),
        ] {
            values.insert(
                root.path().join("cpu").join(name),
                value.as_bytes().to_vec(),
            );
        }
        (root, document, Reads::fixture(values))
    }
    #[test]
    fn logical_cpu_uses_root_online_set_and_policy_without_low_level_device_reads() {
        let (temp, mut document, mut reads) = fixture();
        let path = document.path.clone();
        collect(
            &mut document,
            &path,
            &temp.path().join("cpu"),
            &mut reads,
            &mut |_| {},
        );
        assert_eq!(document.title, "Logical CPU topology");
        let cache = path.join("cache/index0");
        let size = document.observed_attribute(&cache, "size").unwrap();
        assert_eq!(size.label, "index0 · Cache size");
        assert_eq!(
            size.semantic,
            Some(Value::Measurement {
                value: 49152.0,
                unit: "bytes".into()
            })
        );
        let data = document.cpu.unwrap();
        assert!(
            data.summary
                .contains("cpu3 · Package 0 · Core 7 · Online · 4.2 GHz")
        );
        assert_eq!(data.bins.len(), 2);
        assert!(data.bins[0].selected);
        assert_eq!(data.count(0), Some(1));
        assert_eq!(data.count(6), Some(2));
        assert_eq!(data.focus, Some(6));
        assert_eq!(
            &data.memberships[7..],
            ["Package CPUs", "Policy CPUs", "Affected CPUs"]
        );
        assert_eq!(data.count(9), Some(1));
        assert!(
            reads
                .attempts()
                .all(|path| !path.to_string_lossy().contains("/dev/")
                    && !path.ends_with("msr")
                    && !path.ends_with("cpuid"))
        );
    }
    #[test]
    fn selected_policy_mask_stays_focused_without_duplicating_related_sets() {
        let (temp, mut document, mut reads) = fixture();
        let root = temp.path().join("cpu");
        let policy = document.path.join("cpufreq");
        document.interface_directory = false;
        for (name, label, count) in [
            ("affected_cpus", "Affected CPUs", 1),
            ("related_cpus", "Policy CPUs", 2),
        ] {
            document.path = policy.join(name);
            observe(&mut document, &mut reads, &root, &policy, name).unwrap();
            collect(&mut document, &policy, &root, &mut reads, &mut |_| {});
            let cpu = document.cpu.as_ref().unwrap();
            let focus = cpu.focus.unwrap();
            assert_eq!(cpu.memberships[focus], label);
            assert_eq!(cpu.count(focus), Some(count));
            assert_eq!(&cpu.memberships[6..], ["Policy CPUs", "Affected CPUs"]);
        }
    }

    #[test]
    fn whitespace_policy_cpu_lists_are_typed_and_missing_masks_stay_unknown() {
        let (temp, mut document, mut reads) = fixture();
        let root = temp.path().join("cpu");
        let path = document.path.join("cpufreq");
        let member = membership(&mut document, &mut reads, &root, &path, "related_cpus");
        assert_eq!(member.ranges, Some(vec![(3, 3), (9, 9)]));
        let missing = membership(&mut document, &mut reads, &root, &path, "possible");
        assert!(missing.ranges.is_none());
    }
    #[test]
    fn masks_outside_the_possible_domain_and_unknown_memberships_are_preserved() {
        let (_root, mut document, mut reads) = fixture();
        let root = document.path.parent().unwrap().to_path_buf();
        let mut offline = Fact::text("Offline CPUs", "1000", root.join("offline"));
        offline.semantic = Some(Value::CpuList(vec![(1000, 1000)]));
        document.facts.push(offline);
        document.facts.push(Fact::failure(
            "Isolated CPUs",
            root.join("isolated"),
            io::Error::from(io::ErrorKind::PermissionDenied),
        ));
        let path = document.path.clone();
        collect(&mut document, &path, &root, &mut reads, &mut |_| {});
        let data = document.cpu.unwrap();
        assert_eq!(
            data.bins.iter().map(|bin| bin.first).collect::<Vec<_>>(),
            vec![3, 9, 1000]
        );
        assert_eq!(data.bins[2].counts[2], Some(0));
        assert_eq!(data.bins[2].counts[3], Some(1));
        assert_eq!(data.bins[2].counts[4], None);
        assert_eq!(data.coverage, Outcome::PermissionDenied);
    }
    #[test]
    fn cpu_groups_require_the_known_root_and_documented_positions() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("cpu");
        for (relative, expected) in [
            ("", Some(Group::Root)),
            ("cpu3/cache/index0", Some(Group::Cache(3))),
            ("cpufreq/policy3", Some(Group::Policy)),
            ("cpufreq", Some(Group::FrequencyRoot)),
            ("cpu3/subgroup/cache/index0", None),
            ("cpu3/cache/data", None),
            ("cpu3/policy3", None),
            ("uncore/cache/index0", None),
        ] {
            let path = root.join(relative);
            std::fs::create_dir_all(&path).unwrap();
            assert_eq!(group(&path, &root), expected, "{relative}");
        }
        let lookalike = temp.path().join("elsewhere/cpu");
        let index = lookalike.join("cpu3/cache/index0");
        std::fs::create_dir_all(&index).unwrap();
        let subsystem = temp.path().join("bus/cpu");
        std::fs::create_dir_all(&subsystem).unwrap();
        std::os::unix::fs::symlink(&subsystem, lookalike.join("cpu3/subsystem")).unwrap();
        let context = Context::discover(&index);
        assert_eq!(context.family, Family::Cpu);
        assert!(attributes::rule(&context, "size").is_none());
        let alias = root.join("cpu3/cache/index9");
        std::os::unix::fs::symlink(&index, &alias).unwrap();
        let policy_alias = root.join("cpu3/cpufreq");
        std::os::unix::fs::symlink(root.join("cpufreq/policy3"), &policy_alias).unwrap();
        assert_eq!(group(&policy_alias, &root), Some(Group::Policy));
        for path in [&lookalike, &index, &alias] {
            assert!(group(path, &root).is_none());
            assert!(attributes::cpu_rules(path, &root).is_empty());
        }
    }
}
