//! Alias-coalesced snapshot ownership; a request never duplicates an in-flight read.
use super::{
    Document,
    identity::{Key, observation_identity},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{
        Arc, Condvar, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshPolicy {
    Row,
    Inspector,
    Manual,
}
impl RefreshPolicy {
    fn freshness(self) -> Duration {
        match self {
            Self::Row => Duration::from_secs(5),
            Self::Inspector => Duration::from_secs(1),
            Self::Manual => Duration::ZERO,
        }
    }
}
#[derive(Clone)]
struct Snapshot {
    document: Arc<Document>,
    // procfs may recreate an evicted report inode with a new ctime. Keep the
    // admission O_PATH descriptor alive with the cached reading so refreshes
    // do not lose the baseline or chart. Never reuse it to read a payload.
    _report_pin: Option<Arc<std::fs::File>>,
    received: Instant,
    policy: RefreshPolicy,
}
#[derive(Default)]
struct State {
    ready: BTreeMap<Key, Snapshot>,
    loading: BTreeSet<Key>,
}
static STATE: LazyLock<(Mutex<State>, Condvar)> =
    LazyLock::new(|| (Mutex::new(State::default()), Condvar::new()));
pub fn collect(path: &Path, token: &AtomicBool) -> Result<Document, String> {
    collect_for(path, token, RefreshPolicy::Manual)
}
pub fn collect_for(
    path: &Path,
    token: &AtomicBool,
    policy: RefreshPolicy,
) -> Result<Document, String> {
    observe(path, token, policy).map(|document| (*document).clone())
}
pub fn preview(path: &Path, token: &AtomicBool) -> Result<Arc<Document>, String> {
    observe(path, token, RefreshPolicy::Row)
}
fn request_key(path: &Path) -> Result<(Key, Document, Option<std::fs::File>), String> {
    let (interface, pin) = super::worker::interface_with_report_pin(path)?;
    let key = Key::for_document(&interface);
    Ok((key, interface, pin))
}
/// A rich object title applies across aliases. Preserve access-specific
/// names (for example CPUID) and never borrow a generic node's name or number.
fn shares_title(interface: &Document, observation: &Document) -> bool {
    use super::worker::interface_title;
    let Some(object) = interface.shared_object() else {
        return false;
    };
    observation.shared_object() == Some(object)
        && interface.kernel_context == observation.kernel_context
        && observation.topology.as_ref().is_some_and(|t| !t.retained)
        && interface.title == interface_title(interface.kind, interface.interface_directory)
        && observation.title != interface_title(observation.kind, observation.interface_directory)
}

fn compose(mut interface: Document, observation: &Document) -> Arc<Document> {
    if interface.path == observation.path || shares_title(&interface, observation) {
        interface.title = observation.title.clone();
    }
    interface.facts.extend(
        observation
            .facts
            .iter()
            .filter(|fact| !fact.interface)
            .cloned(),
    );
    interface.facts.sort_by_key(|fact| fact.interface);
    interface
        .kernel_identity
        .clone_from(&observation.kernel_identity);
    interface.kernel_context = observation.kernel_context;
    for relation in &observation.relations {
        if !interface
            .relations
            .iter()
            .any(|current| current.target == relation.target)
        {
            interface.relations.push(relation.clone());
        }
    }
    super::console::describe(&mut interface);
    super::pseudo::describe(&mut interface);
    interface.observed_ms = observation.observed_ms;
    interface.event_revision = observation.event_revision;
    interface.generation = observation.generation;
    interface.last_error = observation.last_error.clone();
    interface.storage = observation.storage.clone();
    interface.topology = observation.topology.clone();
    // The worker's access-specific policies are filtered out above. Rebuild
    // them for the requesting node only after restoring its registrations.
    super::vfio::unmapped(&mut interface);
    super::clock_watchdog::unmapped(&mut interface);
    interface.telemetry = observation
        .telemetry
        .as_ref()
        .and_then(|data| super::telemetry::assemble(&interface, data.kind, &data.root));
    if interface.interface_directory
        && let Some(data) = &interface.telemetry
    {
        interface.title = data.role.clone();
    }
    interface.cpu = observation.cpu.clone();
    interface.numa = observation.numa.clone();
    if interface.interface_directory
        && matches!(
            interface.kind,
            little_clip_core::kernel_interface::Kind::Kernel {
                filesystem: little_clip_core::kernel_interface::Filesystem::Sysfs
            }
        )
        && let Some(cpu) = &interface.cpu
    {
        interface.title = cpu.role.clone();
    }
    if let Some(storage) = &interface.storage {
        interface.title = format!("{} · {}", storage.class, storage.name);
    }
    super::processes::attach(&mut interface);
    interface.stamp_fact_generations();
    Arc::new(interface)
}
fn reusable_static(snapshot: &Snapshot, fingerprint: &[u64]) -> bool {
    snapshot.document.namespace.known()
        && snapshot.document.observation_context().is_some()
        && observation_identity(&snapshot.document) == fingerprint
        && kernel_current(&snapshot.document)
        && !snapshot.document.invalidated()
}
fn valid(
    snapshot: &Snapshot,
    fingerprint: &[u64],
    entered: Instant,
    policy: RefreshPolicy,
) -> bool {
    reusable_static(snapshot, fingerprint)
        && (policy != RefreshPolicy::Manual || snapshot.policy == RefreshPolicy::Manual)
        && (snapshot.received >= entered || snapshot.received.elapsed() < policy.freshness())
}
fn kernel_current(document: &Document) -> bool {
    let Some(expected) = &document.kernel_identity else {
        return true;
    };
    let Some(path) = document
        .relations
        .iter()
        .find(|r| r.label == "Kernel object")
        .map(|r| &r.target)
    else {
        return false;
    };
    let Ok(file) = little_clip_core::kernel_interface::pin(path, true) else {
        return false;
    };
    file.metadata()
        .is_ok_and(|stat| super::identity::fingerprint(&stat) == *expected)
        && super::identity::ObjectContext::pinned(&file).ok() == document.kernel_context
        && document.kernel_context.is_some()
}

/// Only successive accepted observations of the same interface and object
/// lifetime may contribute an interval. Do this before retaining failed reads.
pub(super) fn interval(doc: &mut Document, old: &Document) {
    if doc.path != old.path
        || doc.generation == 0
        || doc.generation != old.generation
        || !doc.namespace.known()
        || doc.last_error.is_some()
        || old.last_error.is_some()
        || !super::identity::same_observation(doc, old)
        || !super::identity::same_interface(doc, old)
    {
        return;
    }
    if doc.observed_fact("Interface name").is_some() {
        super::network::interval(doc, old);
    } else {
        super::proc_reports::interval(doc, old);
    }
}

/// Preserve a failed attempt only across a revalidated, unchanged lifetime.
fn retained_failure(
    mut current: Document,
    previous: &Document,
    error: &str,
) -> Option<Arc<Document>> {
    if !current.namespace.known()
        || Key::for_document(&current) != Key::for_document(previous)
        || observation_identity(&current) != observation_identity(previous)
        || !kernel_current(previous)
        || previous.invalidated()
    {
        return None;
    }
    current.event_revision = super::events::revision();
    super::identity::stamp(&mut current);
    if current.generation != previous.generation {
        return None;
    }
    current.last_error = Some(error.into());
    current.observed_ms = previous.observed_ms;
    if current.path == previous.path {
        current.title = previous.title.clone();
    }
    let kind = if error.contains("timed out") {
        std::io::ErrorKind::TimedOut
    } else {
        std::io::ErrorKind::Other
    };
    current.facts.push(super::Fact::failure(
        "Collection completion",
        current.path.clone(),
        std::io::Error::new(kind, error),
    ));
    current.retain_failed_values(previous);
    Some(Arc::new(current))
}

fn observe(
    path: &Path,
    token: &AtomicBool,
    policy: RefreshPolicy,
) -> Result<Arc<Document>, String> {
    observe_with(path, token, policy, super::worker::collect)
}
fn observe_with(
    path: &Path,
    token: &AtomicBool,
    policy: RefreshPolicy,
    collector: impl FnOnce(&Path, &AtomicBool, Option<&Document>) -> Result<Document, String>,
) -> Result<Arc<Document>, String> {
    let (key, interface, report_pin) = request_key(path)?;
    let caller = super::worker::pin_caller_proc(path, &interface)?;
    let fingerprint = observation_identity(&interface).to_vec();
    let entered = Instant::now();
    let (lock, changed) = &*STATE;
    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if token.load(Ordering::Relaxed) {
            return Err("System observation cancelled".into());
        }
        if let Some(snapshot) = state
            .ready
            .get(&key)
            .filter(|s| valid(s, &fingerprint, entered, policy))
        {
            let document = snapshot.document.clone();
            drop(state);
            // A shared observation may have waited while the requested alias changed.
            if caller.is_some() {
                super::worker::verify_current(path, &interface)?;
            }
            return Ok(compose(interface, &document));
        }
        if !state.loading.contains(&key) {
            break;
        }
        if entered.elapsed() > Duration::from_secs(2) {
            return Err("Shared observation timed out".into());
        }
        state = changed
            .wait_timeout(state, Duration::from_millis(20))
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    state.loading.insert(key.clone());
    let previous = state.ready.get(&key).cloned();
    drop(state);
    // Rechecking the mounted object can involve filesystem I/O. A previous
    // snapshot remains pinned by its Arc while other keys use the cache.
    let seed = previous
        .as_ref()
        .filter(|snapshot| {
            policy != RefreshPolicy::Manual && reusable_static(snapshot, &fingerprint)
        })
        .map(|snapshot| snapshot.document.as_ref());
    let previous = previous.as_ref().map(|snapshot| snapshot.document.as_ref());
    let target = if caller.is_some() {
        &interface.path
    } else {
        path
    };
    let result = collector(target, token, seed).and_then(|document| {
        if caller.is_some() {
            super::worker::verify_current(path, &interface)?;
        }
        accept(&interface, document, previous)
    });
    let result = result.or_else(|error| {
        let retained = if token.load(Ordering::Relaxed) {
            None
        } else {
            previous.and_then(|old| {
                request_key(path)
                    .ok()
                    .and_then(|(_, current, _)| retained_failure(current, old, &error))
            })
        };
        retained.ok_or(error)
    });
    let observation = finish(key, policy, token, report_pin, result)?;
    Ok(compose(interface, &observation))
}

fn accept(
    interface: &Document,
    mut document: Document,
    previous: Option<&Document>,
) -> Result<Arc<Document>, String> {
    if !super::identity::same_interface(&document, interface)
        || !super::identity::same_observation(&document, interface)
    {
        return Err("Object changed after request admission".into());
    }
    if let Some(previous) = previous {
        interval(&mut document, previous);
        document.retain_failed_values(previous);
    }
    Ok(Arc::new(document))
}

/// All completions retire the loading key and wake coalesced requests. Only a
/// successful, uncancelled result can replace the last accepted observation.
fn finish(
    key: Key,
    policy: RefreshPolicy,
    token: &AtomicBool,
    report_pin: Option<std::fs::File>,
    result: Result<Arc<Document>, String>,
) -> Result<Arc<Document>, String> {
    let (lock, changed) = &*STATE;
    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
    state.loading.remove(&key);
    let result = if token.load(Ordering::Relaxed) {
        Err("System observation cancelled".into())
    } else {
        result
    };
    if let Ok(document) = &result {
        state.ready.insert(
            key,
            Snapshot {
                document: document.clone(),
                _report_pin: report_pin.map(Arc::new),
                received: Instant::now(),
                policy,
            },
        );
        while state.ready.len() > 256 {
            let oldest = state
                .ready
                .iter()
                .min_by_key(|(_, snapshot)| snapshot.received)
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                state.ready.remove(&oldest);
            }
        }
    }
    changed.notify_all();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{Relation, identity::Namespace, model::Fact};
    use little_clip_core::kernel_interface::{Filesystem, Kind};
    use std::path::PathBuf;

    #[test]
    fn only_named_reports_keep_a_metadata_pin_until_snapshot_eviction() {
        use rustix::fs::{OFlags, fcntl_getfl};

        for path in [
            "/proc",
            "/proc/self/status",
            "/proc/sys/kernel/hostname",
            "/sys",
        ] {
            assert!(request_key(Path::new(path)).unwrap().2.is_none(), "{path}");
        }

        let path = Path::new("/proc/loadavg");
        let doc = observe_with(
            path,
            &AtomicBool::new(false),
            RefreshPolicy::Inspector,
            |target, _, _| {
                let mut doc = super::super::worker::interface(target)?;
                super::super::identity::stamp(&mut doc);
                Ok(doc)
            },
        )
        .unwrap();
        let snapshot = STATE
            .0
            .lock()
            .unwrap()
            .ready
            .remove(&Key::for_document(&doc))
            .unwrap();
        let handle = snapshot._report_pin.as_ref().unwrap();
        assert!(fcntl_getfl(handle.as_ref()).unwrap().contains(OFlags::PATH));
        assert_eq!(
            super::super::identity::fingerprint(&handle.metadata().unwrap()),
            doc.identity
        );
        let weak = Arc::downgrade(handle);
        drop(snapshot);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn caller_proc_aliases_dispatch_the_admitted_pid_and_tid() {
        let root = tempfile::tempdir().unwrap();
        let alias = root.path().join("task");
        std::os::unix::fs::symlink("/proc/thread-self", &alias).unwrap();
        for path in [
            Path::new("/proc/self"),
            Path::new("/proc/self/status"),
            Path::new("/proc/thread-self"),
            Path::new("/proc/thread-self/status"),
            &alias,
        ] {
            let expected = path.canonicalize().unwrap();
            let observed = observe_with(
                path,
                &AtomicBool::new(false),
                RefreshPolicy::Manual,
                |target, _, _| {
                    assert_eq!(target, expected);
                    super::super::worker::interface(target)
                },
            )
            .unwrap();
            assert_eq!(observed.path, expected);
        }
    }

    #[test]
    fn changed_caller_alias_rejects_a_result_for_the_original_target() {
        let directory = tempfile::tempdir().unwrap();
        let alias = directory.path().join("task");
        std::os::unix::fs::symlink("/proc/thread-self/status", &alias).unwrap();
        let (key, ..) = request_key(&alias).unwrap();
        let result = observe_with(
            &alias,
            &AtomicBool::new(false),
            RefreshPolicy::Manual,
            |target, _, _| {
                assert_eq!(target, key.path);
                std::fs::remove_file(&alias).unwrap();
                std::os::unix::fs::symlink("/proc/uptime", &alias).unwrap();
                super::super::worker::interface(target)
            },
        );
        assert!(
            result
                .unwrap_err()
                .contains("changed before result acceptance")
        );
        let state = STATE.0.lock().unwrap();
        assert!(!state.loading.contains(&key));
        assert!(!state.ready.contains_key(&key));
    }

    #[test]
    fn cancelled_collector_cannot_publish_a_successful_snapshot_or_strand_loading() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("source");
        std::fs::write(&path, b"metadata fixture").unwrap();
        let token = AtomicBool::new(false);
        let (key, ..) = request_key(&path).unwrap();
        let cancelled_completion =
            |path: &Path, token: &AtomicBool, _: Option<&Document>| -> Result<Document, String> {
                let mut document = super::super::worker::interface(path)?;
                document.title = "Cancelled metadata".into();
                document.event_revision = super::super::events::revision();
                super::super::identity::stamp(&mut document);
                token.store(true, Ordering::Relaxed);
                Ok(document)
            };
        let rejected = observe_with(&path, &token, RefreshPolicy::Manual, cancelled_completion);
        assert!(rejected.unwrap_err().contains("cancelled"));
        {
            let state = STATE.0.lock().unwrap();
            assert!(!state.ready.contains_key(&key));
            assert!(!state.loading.contains(&key));
        }
        token.store(false, Ordering::Relaxed);
        let accepted = observe_with(&path, &token, RefreshPolicy::Manual, |path, _, _| {
            let mut document = super::super::worker::interface(path)?;
            document.title = "Accepted metadata".into();
            document.event_revision = super::super::events::revision();
            super::super::identity::stamp(&mut document);
            Ok(document)
        })
        .unwrap();
        assert_eq!(accepted.path, path);
        let published = {
            let state = STATE.0.lock().unwrap();
            assert!(!state.loading.contains(&key));
            state.ready[&key].document.clone()
        };
        assert!(observe_with(&path, &token, RefreshPolicy::Manual, cancelled_completion).is_err());
        {
            let state = STATE.0.lock().unwrap();
            assert!(Arc::ptr_eq(&state.ready[&key].document, &published));
            assert!(!state.loading.contains(&key));
        }
        token.store(false, Ordering::Relaxed);
        let alias = root.path().join("alias");
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        let reused = observe_with(&alias, &token, RefreshPolicy::Row, |_, _, _| {
            panic!("the last accepted snapshot must remain reusable")
        })
        .unwrap();
        assert_eq!(reused.title, "Accepted metadata");
    }

    #[test]
    fn cache_preserves_complete_failure_without_presenting_a_new_successful_observation() {
        // Each test thread has a distinct proc object; this reads metadata only.
        let path = PathBuf::from(format!("/proc/self/task/{}/stat", unsafe {
            libc::gettid()
        }));
        let token = AtomicBool::new(false);
        let first = observe_with(&path, &token, RefreshPolicy::Manual, |path, _, _| {
            let mut document = super::super::worker::interface(path)?;
            document.event_revision = super::super::events::revision();
            document.observed_ms = 100;
            document.facts.push(Fact::text(
                "Snapshot",
                "captured value",
                document.path.clone(),
            ));
            super::super::identity::stamp(&mut document);
            Ok(document)
        })
        .unwrap();
        assert_ne!(first.generation, 0);
        assert!(
            first
                .facts
                .iter()
                .all(|fact| fact.observed_generation == Some(first.generation))
        );
        let failed = observe_with(&path, &token, RefreshPolicy::Manual, |_, _, seed| {
            assert!(seed.is_none());
            Err("Collector timed out".into())
        })
        .unwrap();
        assert_eq!(failed.observed_ms, first.observed_ms);
        assert_eq!(failed.generation, first.generation);
        let fact = failed
            .facts
            .iter()
            .find(|fact| fact.label == "Snapshot")
            .unwrap();
        assert!(fact.retained);
        assert_eq!(fact.observed_generation, Some(first.generation));
        assert_eq!(fact.value.as_deref(), Some("captured value"));
        assert_eq!(fact.outcome, super::super::model::Outcome::TimedOut);
        let cached = observe_with(&path, &token, RefreshPolicy::Row, |_, _, _| {
            panic!("a bounded fresh failure snapshot should be shared")
        })
        .unwrap();
        assert_eq!(cached.last_error, failed.last_error);
        assert!(
            cached
                .facts
                .iter()
                .all(|fact| fact.observed_generation == Some(first.generation))
        );
        let (key, ..) = request_key(&path).unwrap();
        STATE.0.lock().unwrap().ready.remove(&key);
    }

    fn retained_fixture() -> (tempfile::TempDir, Document, Document) {
        let root = tempfile::tempdir().unwrap();
        let mut previous = super::super::worker::interface(Path::new("/proc/uptime")).unwrap();
        previous.path = root.path().join("observation");
        previous.event_revision = super::super::events::revision();
        previous.observed_ms = 100;
        super::super::identity::stamp(&mut previous);
        let current = previous.clone();
        let mut fact = Fact::text("Temperature", "42 °C", previous.path.join("temp1_input"));
        fact.origin = "documented sysfs attribute".into();
        fact.observed_ms = 73;
        previous.facts.push(fact);
        (root, previous, current)
    }

    #[test]
    fn complete_failure_retains_last_value_and_age_with_the_latest_failure_status() {
        let (_root, previous, current) = retained_fixture();
        let retained = retained_failure(current, &previous, "Collector timed out").unwrap();
        let fact = retained
            .facts
            .iter()
            .find(|fact| fact.label == "Temperature")
            .unwrap();
        assert_eq!(fact.value.as_deref(), Some("42 °C"));
        assert_eq!(fact.observed_ms, 73);
        assert!(fact.retained);
        assert_eq!(fact.outcome, super::super::model::Outcome::TimedOut);
        assert_eq!(retained.observed_ms, 100);
        assert_eq!(retained.generation, previous.generation);
        assert_eq!(retained.last_error.as_deref(), Some("Collector timed out"));
        assert!(retained.summary().contains("last observation"));
    }

    #[test]
    fn complete_failure_does_not_retain_across_changed_or_unknown_namespace_or_identity() {
        let (_root, previous, current) = retained_fixture();
        for variant in 0..5 {
            let mut changed = current.clone();
            match variant {
                0 => changed.namespace.network = None,
                1 => changed.namespace.network = Some(changed.namespace.network.unwrap() + 1),
                2 => changed.namespace.cgroup = None,
                3 => changed.namespace.cgroup = Some(changed.namespace.cgroup.unwrap() + 1),
                _ => changed.identity[1] += 1,
            }
            assert!(retained_failure(changed, &previous, "Collector failed").is_none());
        }
    }

    #[test]
    fn complete_failure_does_not_guess_continuity_when_disk_sequence_cannot_be_revalidated() {
        let (_root, mut previous, current) = retained_fixture();
        previous.facts.push(Fact::text(
            "Disk sequence",
            "10",
            previous.path.join("diskseq"),
        ));
        super::super::identity::stamp(&mut previous);
        assert!(retained_failure(current, &previous, "Collector failed").is_none());
    }

    fn policy_snapshot(path: &str, received: Instant, policy: RefreshPolicy) -> Snapshot {
        let mut document = interface(path, Kind::Character { major: 1, minor: 3 }, false);
        document.kernel_identity = None;
        document.event_revision = super::super::events::revision();
        Snapshot {
            document: Arc::new(document),
            _report_pin: None,
            received,
            policy,
        }
    }

    #[test]
    fn automatic_inspector_reads_expired_measurements_before_row_cache_expires() {
        let entered = Instant::now();
        let snapshot = policy_snapshot(
            "/fixture/policy",
            entered - Duration::from_secs(2),
            RefreshPolicy::Row,
        );
        let fingerprint = snapshot.document.identity.clone();
        assert!(reusable_static(&snapshot, &fingerprint));
        assert!(valid(&snapshot, &fingerprint, entered, RefreshPolicy::Row));
        assert!(!valid(
            &snapshot,
            &fingerprint,
            entered,
            RefreshPolicy::Inspector
        ));
        assert!(!valid(
            &snapshot,
            &fingerprint,
            entered,
            RefreshPolicy::Manual
        ));
    }

    #[test]
    fn manual_refresh_does_not_coalesce_with_a_stable_seeded_automatic_completion() {
        let entered = Instant::now();
        let mut snapshot = policy_snapshot(
            "/fixture/coalescing",
            entered + Duration::from_millis(1),
            RefreshPolicy::Inspector,
        );
        let fingerprint = snapshot.document.identity.clone();
        assert!(valid(
            &snapshot,
            &fingerprint,
            entered,
            RefreshPolicy::Inspector
        ));
        assert!(!valid(
            &snapshot,
            &fingerprint,
            entered,
            RefreshPolicy::Manual
        ));
        snapshot.policy = RefreshPolicy::Manual;
        assert!(valid(
            &snapshot,
            &fingerprint,
            entered,
            RefreshPolicy::Manual
        ));
        assert!(valid(&snapshot, &fingerprint, entered, RefreshPolicy::Row));
    }

    fn interface(path: &str, kind: Kind, directory: bool) -> Document {
        Document {
            path: path.into(),
            interface_directory: directory,
            identity: vec![1, 2, 3, 4, 5],
            namespace: Namespace {
                mount: Some(1),
                pid: Some(2),
                network: Some(3),
                cgroup: Some(4),
            },
            kernel_identity: Some(vec![10, 20, 0, 30, 40]),
            interface_context: Some(super::super::identity::ObjectContext {
                object: super::super::identity::MountIdentity {
                    device: 1,
                    inode: 2,
                    mount: 100,
                },
                kind,
                file_type: if directory {
                    libc::S_IFDIR
                } else {
                    libc::S_IFREG
                },
            }),
            kernel_context: Some(super::super::identity::ObjectContext {
                object: super::super::identity::MountIdentity {
                    device: 10,
                    inode: 20,
                    mount: 200,
                },
                kind: Kind::Kernel {
                    filesystem: Filesystem::Sysfs,
                },
                file_type: libc::S_IFDIR,
            }),
            generation: 42,
            event_revision: 0,
            last_error: None,
            kind,
            title: "Interface".into(),
            observed_ms: 100,
            facts: vec![],
            storage: None,
            topology: None,
            cpu: None,
            telemetry: None,
            numa: None,
            relations: vec![Relation {
                label: "Kernel object".into(),
                target: "/sys/devices/fixture".into(),
                identity: Some(vec![10, 20, 0, 30, 40]),
                context: None,
                directory: true,
                system: true,
                process_start: None,
                loop_association: None,
                cgroup_hierarchy: None,
            }],
        }
    }

    #[test]
    fn unknown_mount_context_cannot_reuse_even_a_fresh_snapshot() {
        let entered = Instant::now();
        let mut snapshot = policy_snapshot("/fixture/unknown-context", entered, RefreshPolicy::Row);
        snapshot.document = Arc::new({
            let mut document = (*snapshot.document).clone();
            document.interface_context = None;
            document
        });
        assert!(!valid(
            &snapshot,
            &snapshot.document.identity,
            entered,
            RefreshPolicy::Row
        ));
    }

    #[test]
    fn changed_mount_context_completion_is_rejected_despite_unchanged_inode() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("backing");
        std::fs::write(&path, "ordinary backing data").unwrap();
        let result = observe_with(
            &path,
            &AtomicBool::new(false),
            RefreshPolicy::Manual,
            |path, _, _| {
                let mut document = super::super::worker::interface(path)?;
                document.interface_context.as_mut().unwrap().object.mount += 1;
                Ok(document)
            },
        );
        assert!(
            result
                .unwrap_err()
                .contains("Object changed after request admission")
        );
    }

    #[test]
    fn compose_restores_only_unregistered_device_policies() {
        use super::super::{buses::Topology, clock_watchdog, vfio};
        for (path, minor, label) in [
            ("/dev/vfio/vfio", 196, "VFIO registration"),
            ("/dev/watchdog", 130, "Watchdog observation policy"),
        ] {
            let kind = Kind::Character { major: 10, minor };
            let mut node = interface(path, kind, false);
            node.relations.clear();
            node.kernel_identity = None;
            node.kernel_context = None;
            let mut observation = node.clone();
            vfio::unmapped(&mut observation);
            clock_watchdog::unmapped(&mut observation);
            let result = compose(node.clone(), &observation);
            let policy = result.observed_fact(label).unwrap();
            assert!(policy.interface);
            assert_eq!(policy.source, node.path);
            assert_eq!(result.facts.iter().filter(|f| f.label == label).count(), 1);

            let registered = interface(path, kind, false);
            let mut observed = registered.clone();
            observed.topology = Some(Topology::new("Registered device", String::new()));
            assert!(
                compose(registered, &observed)
                    .observed_fact(label)
                    .is_none()
            );
        }
    }

    #[test]
    fn shared_clock_role_replaces_only_the_generic_title_on_matching_aliases() {
        use super::super::{buses::Topology, worker::interface_title};
        let mut node = interface(
            "/dev/fixture",
            Kind::Character {
                major: 244,
                minor: 1,
            },
            false,
        );
        node.title = interface_title(node.kind, false);
        let mut clock = interface(
            "/sys/devices/fixture",
            Kind::Kernel {
                filesystem: Filesystem::Sysfs,
            },
            true,
        );
        clock.title = "RTC clock metadata".into();
        clock.topology = Some(Topology::new("Clock/watchdog relationships", "rtc1".into()));
        assert_eq!(compose(node.clone(), &clock).title, "RTC clock metadata");
        clock.topology.as_mut().unwrap().retained = true;
        assert_eq!(
            compose(node.clone(), &clock).title,
            "Character device 244:1"
        );
        clock.topology.as_mut().unwrap().retained = false;
        clock.kernel_context.as_mut().unwrap().object.mount += 1;
        assert!(!shares_title(&node, &clock));
        clock.kernel_context = node.kernel_context;
        node.title = "Dedicated access role".into();
        assert_eq!(compose(node, &clock).title, "Dedicated access role");
    }

    #[test]
    fn shared_cpu_observations_keep_low_level_access_roles_separate() {
        use little_clip_core::kernel_interface::{Filesystem, Kind};
        let mut access = interface(
            "/dev/cpu/0/cpuid",
            Kind::Character {
                major: 203,
                minor: 0,
            },
            false,
        );
        access.title = "CPU CPUID access interface".into();
        access.cpu = Some(super::super::cpu::Cpu {
            role: "Logical CPU topology".into(),
            summary: "cpu0".into(),
            bins: Vec::new(),
            memberships: Vec::new(),
            focus: None,
            coverage: super::super::model::Outcome::Observed,
            retained: false,
        });
        let object = interface(
            "/sys/devices/fixture",
            Kind::Kernel {
                filesystem: Filesystem::Sysfs,
            },
            true,
        );
        let object = compose(object, &access);
        assert_eq!(object.title, "Logical CPU topology");
        let access = compose(access, &object);
        assert_eq!(access.title, "CPU CPUID access interface");
    }
    #[test]
    fn dev_and_sys_share_object_identity_but_attributes_are_independent() {
        let node = interface(
            "/dev/fixture",
            Kind::Character {
                major: 240,
                minor: 0,
            },
            false,
        );
        let object = interface(
            "/sys/devices/fixture",
            Kind::Kernel {
                filesystem: Filesystem::Sysfs,
            },
            true,
        );
        let attribute = interface(
            "/sys/devices/fixture/value",
            Kind::Kernel {
                filesystem: Filesystem::Sysfs,
            },
            false,
        );
        assert_eq!(node.shared_object(), object.shared_object());
        assert_eq!(observation_identity(&node), observation_identity(&object));
        assert!(attribute.shared_object().is_none());
        assert_eq!(observation_identity(&attribute), attribute.identity);
    }

    #[test]
    fn shared_observation_preserves_new_interface_metadata_and_source_provenance() {
        let mut object = interface(
            "/sys/devices/fixture",
            Kind::Kernel {
                filesystem: Filesystem::Sysfs,
            },
            true,
        );
        let mut sys_permissions = Fact::text("Permissions", "0444", object.path.clone());
        sys_permissions.interface = true;
        object.facts.push(sys_permissions);
        object.facts.push(Fact::text(
            "Product",
            "Example device",
            object.path.join("product"),
        ));
        let mut node = interface(
            "/dev/fixture",
            Kind::Character {
                major: 240,
                minor: 0,
            },
            false,
        );
        node.identity[1] = 999;
        node.kernel_identity = None;
        node.kernel_context = None;
        let interface_context = node.interface_context;
        let mut permissions = Fact::text("Permissions", "0600", node.path.clone());
        permissions.interface = true;
        node.facts.push(permissions);
        let combined = compose(node, &object);
        assert_eq!(combined.path, Path::new("/dev/fixture"));
        assert_eq!(combined.identity[1], 999);
        assert_eq!(combined.interface_context, interface_context);
        assert_eq!(combined.kernel_identity, object.kernel_identity);
        assert_eq!(
            combined.observation_context(),
            object.kernel_context.as_ref()
        );
        assert_eq!(
            combined
                .facts
                .iter()
                .filter(|fact| fact.label == "Permissions")
                .count(),
            1
        );
        assert_eq!(
            combined
                .facts
                .iter()
                .find(|fact| fact.label == "Permissions")
                .unwrap()
                .value
                .as_deref(),
            Some("0600")
        );
        assert_eq!(
            combined
                .facts
                .iter()
                .find(|fact| fact.label == "Product")
                .unwrap()
                .source,
            Path::new("/sys/devices/fixture/product")
        );
        let mut replacement = (*combined).clone();
        replacement.identity[1] = 1000;
        let recomposed = compose(replacement, &combined);
        assert_eq!(recomposed.identity[1], 1000);
    }

    #[test]
    fn failed_refresh_preserves_value_age_and_error_without_attaching_to_replacements() {
        use crate::system::model::Outcome;
        let mut previous = interface(
            "/sys/devices/fixture",
            Kind::Kernel {
                filesystem: Filesystem::Sysfs,
            },
            true,
        );
        let mut temperature = Fact::text("Temperature", "42 °C", previous.path.join("temp1_input"));
        temperature.origin = "documented sysfs attribute".into();
        temperature.observed_ms = 100;
        previous.facts.push(temperature);
        let mut refresh = previous.clone();
        refresh.observed_ms = 200;
        refresh.facts.clear();
        let mut denied = Fact::failure(
            "Temperature",
            previous.path.join("temp1_input"),
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "Access denied"),
        );
        denied.origin = "documented sysfs attribute".into();
        refresh.facts.push(denied);
        let mut replacement = refresh.clone();
        replacement.generation += 1;
        replacement.retain_failed_values(&previous);
        assert!(replacement.facts[0].value.is_none());
        refresh.retain_failed_values(&previous);
        let fact = &refresh.facts[0];
        assert_eq!(fact.value.as_deref(), Some("42 °C"));
        assert_eq!(fact.outcome, Outcome::PermissionDenied);
        assert_eq!(fact.observed_ms, 100);
        assert!(fact.retained);
        assert!(fact.error.as_ref().unwrap().contains("Access denied"));
        assert!(refresh.summary().contains("last observation"));
        let mut partial = previous.clone();
        partial.facts.clear();
        partial.last_error = Some("Collection timed out".into());
        partial.facts.push(Fact::failure(
            "Collection completion",
            partial.path.clone(),
            std::io::Error::new(std::io::ErrorKind::TimedOut, "Collection timed out"),
        ));
        partial.retain_failed_values(&previous);
        assert!(partial.facts.iter().any(|fact| fact.label == "Temperature"
            && fact.retained
            && fact.outcome == Outcome::TimedOut));
    }
}
