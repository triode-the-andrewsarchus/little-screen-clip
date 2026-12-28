//! nsfs identities and protected process entries use the accepted metadata only.
use super::{
    Document, Focus, PROCESS_TOPICS,
    peripherals::{branch, pairs},
    visual,
};
use crate::system::buses::parse_number;
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui};
use little_clip_core::kernel_interface::{Filesystem, Kind};

struct Namespace<'a> {
    descriptor: &'a str,
    inode: &'a str,
    title: &'static str,
    scope: &'static str,
    observer: Option<u64>,
}

impl<'a> Namespace<'a> {
    fn observed(doc: &'a Document) -> Option<Self> {
        let descriptor = doc.interface_fact("Namespace descriptor")?.display_value();
        let inode = doc.interface_fact("Namespace inode")?.display_value();
        // nsfs labels are opaque strings. Never use them to construct a path
        // or compare the observer with an unverified or stale inode.
        let (kind, suffix) = descriptor.split_once(":[")?;
        if suffix.strip_suffix(']')? != inode
            || inode.parse::<u64>().ok()? != *doc.identity.get(1)?
        {
            return None;
        }
        let view = &doc.namespace;
        let (title, scope, observer) = match kind {
            "mnt" => (
                "Mount namespace",
                "Mount points and filesystem layout",
                view.mount,
            ),
            "pid" => (
                "PID namespace",
                "Process IDs and the visible process tree",
                view.pid,
            ),
            "net" => (
                "Network namespace",
                "Interfaces, routes and network ports",
                view.network,
            ),
            "cgroup" => (
                "Cgroup namespace",
                "The visible root of the control group hierarchy",
                view.cgroup,
            ),
            "ipc" => (
                "IPC namespace",
                "Shared memory, semaphores and message queues",
                None,
            ),
            "time" => (
                "Time namespace",
                "Offsets for monotonic and boot time clocks",
                None,
            ),
            "user" => ("User namespace", "User and group ID mappings", None),
            "uts" => ("UTS namespace", "Hostname and NIS domain name", None),
            _ => return None,
        };
        Some(Self {
            descriptor,
            inode,
            title,
            scope,
            observer,
        })
    }

    fn comparison(&self) -> &'static str {
        match self.observer {
            Some(id) if Some(id) == self.inode.parse().ok() => "Same inode",
            Some(_) => "Different inode",
            None => "No comparison",
        }
    }

    fn show(&self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        ui.heading(self.title);
        ui.label(self.scope);
        ui.horizontal_wrapped(|ui| {
            if ui
                .link("Namespace descriptor")
                .on_hover_text("Show the descriptor in Fields")
                .clicked()
            {
                focus.query = "Namespace descriptor".into();
            }
            ui.monospace(self.descriptor);
        });
        let reference = self.observer.map(|n| n.to_string());
        let mut metrics = vec![("Namespace inode", self.inode, "Namespace inode")];
        if let Some(id) = &reference {
            metrics.push(("Viewer inode", id, ""));
            metrics.push(("Compared with viewer", self.comparison(), ""));
        }
        visual::metrics(ui, c, focus, &metrics);
        if reference.is_none() {
            ui.weak("This snapshot has no viewer inode for this namespace type.");
        }
        ui.weak("Inodes can be reused. The comparison applies only to this snapshot.");
        ui.weak("Metadata only. The viewer never enters the namespace.");
    }
}

struct Process<'a> {
    pid: &'a str,
    tid: Option<&'a str>,
    entry: &'a str,
}

impl<'a> Process<'a> {
    fn location(doc: &'a Document) -> Option<Self> {
        let relative = doc.path.strip_prefix("/proc").ok()?.to_str()?;
        let (pid, entry) = relative.split_once('/')?;
        let valid = |id: &str| parse_number(id).is_some() && !id.starts_with('0');
        if !valid(pid) {
            return None;
        }
        let (tid, entry) = if let Some(tail) = entry.strip_prefix("task/") {
            let (id, name) = tail.split_once('/').unwrap_or((tail, ""));
            if !valid(id) {
                return None;
            }
            (Some(id), name)
        } else {
            (None, entry)
        };
        // Do not infer the semantics of a file reached through root, cwd, or
        // a process descriptor. Treat only immediate entries and known indexes.
        if let Some((index, leaf)) = entry.split_once('/')
            && (!matches!(index, "fdinfo" | "net" | "attr" | "ns") || leaf.contains('/'))
        {
            return None;
        }
        Some(Self { pid, tid, entry })
    }

    fn topic(&self) -> &'static str {
        match self.entry {
            "" => "Thread directory",
            name if name.starts_with("fdinfo/") => "Descriptor flags, file position and mount ID",
            name if name.starts_with("net/") => "Network report in this process’s namespace",
            name if name.starts_with("attr/") => "Process security attributes",
            name => PROCESS_TOPICS
                .iter()
                .find(|(key, _)| name == *key)
                .map_or("Process entry", |(_, label)| *label),
        }
    }

    fn show(&self, ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
        ui.heading(self.topic());
        let mut name = format!("PID {}", self.pid);
        if let Some(tid) = self.tid {
            name.push_str(&format!(" · Thread {tid}"));
        }
        let mut y = ui.strong(name).rect.bottom();
        if !self.entry.is_empty() {
            branch(ui, c, &mut y, None, |ui| {
                ui.monospace(self.entry);
                ui.weak("Metadata only · contents were not read");
            });
        } else {
            ui.weak("Metadata only · contents were not read");
        }
        if let Some(relation) = doc.containing_object() {
            branch(ui, c, &mut y, None, |ui| {
                focus.link(
                    ui,
                    doc,
                    &relation.target,
                    &format!("Inspect {}", relation.target.display()),
                );
                if self.tid.is_none() && !self.entry.contains('/') {
                    ui.label(match self.entry {
                        "maps" | "smaps" | "smaps_rollup" | "statm" | "mem" => {
                            "Compare resident memory with virtual size and follow major page faults."
                        }
                        "fd" | "fdinfo" | "io" => {
                            "See open descriptors grouped by type when available."
                        }
                        "cmdline" | "environ" | "comm" => {
                            "See the process name and family without opening arguments or environment variables."
                        }
                        _ => "Follow CPU usage, resident memory and thread count.",
                    });
                }
            });
        }
        ui.weak(
            "The PID identifies a path in this procfs view. It can be reused when a process exits.",
        );
    }
}

enum Page<'a> {
    Namespace(Namespace<'a>),
    Process(Process<'a>),
}

fn page(doc: &Document) -> Option<Page<'_>> {
    match doc.kind {
        Kind::Kernel {
            filesystem: Filesystem::Namespace,
        } => Namespace::observed(doc).map(Page::Namespace),
        Kind::Kernel {
            filesystem: Filesystem::Proc,
        } if doc.selected_fact().is_none() && doc.observed_fact("Process start tick").is_none() => {
            Process::location(doc).map(Page::Process)
        }
        _ => None,
    }
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    Some(match page(doc)? {
        Page::Namespace(ns) => format!("Namespace handle · {} · Metadata only", ns.title),
        Page::Process(path) if path.entry.is_empty() => {
            format!("Thread directory · PID {} · Metadata only", path.pid)
        }
        Page::Process(path) => format!("{} · {} · Metadata only", path.topic(), path.entry),
    })
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let Some(page) = page(doc) else { return false };
    let mut fields = Vec::new();
    match &page {
        Page::Namespace(ns) => {
            fields.push(("Namespace inode", ns.inode));
            if ns.observer.is_some() {
                fields.push(("Viewer", ns.comparison()));
            }
        }
        Page::Process(path) => {
            fields.push(("PID", path.pid));
            if let Some(tid) = path.tid {
                fields.push(("Thread", tid));
            }
            if !path.entry.is_empty() {
                fields.push(("Entry", path.entry));
            }
        }
    }
    fields.extend(
        visual::access_readings(doc)
            .into_iter()
            .map(|(key, value, _)| (key, value)),
    );
    pairs(ui, rect, c, fields)
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(page) = page(doc) else { return false };
    visual::panel(ui, c, |ui| {
        match page {
            Page::Namespace(ns) => ns.show(ui, c, focus),
            Page::Process(path) => path.show(ui, doc, c, focus),
        }
        ui.separator();
        visual::access(ui, doc, c, focus);
    });
    true
}

#[cfg(test)]
mod tests {
    use super::super::testing::panel;
    use super::*;
    use crate::system::worker;
    use egui_kittest::kittest::Queryable;
    use std::path::Path;

    #[test]
    fn namespace_comparison_uses_matching_kind_and_current_inode_only() {
        let mut doc = worker::interface(Path::new("/proc/self/ns/mnt")).unwrap();
        assert_eq!(
            Namespace::observed(&doc).unwrap().comparison(),
            "Same inode"
        );
        for width in [254.0, 920.0] {
            let mut ui = panel(&doc, width);
            ui.run();
            ui.get_by_label("Mount namespace");
            ui.get_by_label("Namespace descriptor").click();
            ui.run();
            assert_eq!(ui.state().query, "Namespace descriptor");
            ui.get_by_label_contains("Inspect Namespace inode").click();
            ui.run();
            assert_eq!(ui.state().query, "Namespace inode");
            assert!(ui.state().inspect.is_none());
        }
        doc.namespace.mount = Some(doc.identity[1] + 1);
        assert_eq!(
            Namespace::observed(&doc).unwrap().comparison(),
            "Different inode"
        );
        doc.namespace.mount = None;
        assert_eq!(
            Namespace::observed(&doc).unwrap().comparison(),
            "No comparison"
        );
        doc.identity[1] += 1;
        assert!(headline(&doc).is_none());
        doc.identity[1] -= 1;
        doc.facts
            .iter_mut()
            .find(|f| f.label == "Namespace descriptor")
            .unwrap()
            .retained = true;
        assert!(headline(&doc).is_none());
    }

    #[test]
    fn protected_process_entries_use_the_pinned_parent_or_omit_the_link() {
        let mut doc = worker::interface(Path::new("/proc/self/status")).unwrap();
        let parent = doc.path.parent().unwrap();
        let link = format!("Inspect {}", parent.display());
        for width in [252.0, 904.0] {
            let mut ui = panel(&doc, width);
            ui.run();
            ui.get_by_label_contains("contents were not read");
            ui.get_by_label_contains("resident memory and thread count");
            ui.get_by_label(&link).click();
            ui.run();
            let target = ui.state().inspect.as_ref().unwrap();
            assert_eq!(target.target, parent);
            target.verify_metadata().unwrap();
            // A process can exit and leave a different object at the same PID.
            let mut replaced = target.clone();
            replaced.identity.as_mut().unwrap()[1] += 1;
            assert!(replaced.verify_metadata().is_err());
        }
        let relation = doc
            .relations
            .iter_mut()
            .find(|r| r.target == parent)
            .unwrap();
        relation.context.as_mut().unwrap().object.mount += 1;
        let mut ui = panel(&doc, 270.0);
        ui.run();
        assert!(ui.query_by_label(&link).is_none());
        assert!(
            ui.query_by_label_contains("resident memory and thread count")
                .is_none()
        );
    }

    #[test]
    fn task_names_require_an_exact_process_or_thread_position() {
        let mut doc = worker::interface(Path::new("/proc/self/status")).unwrap();
        doc.path = "/proc/12/task/31/environ".into();
        let task = Process::location(&doc).unwrap();
        assert_eq!((task.pid, task.tid), ("12", Some("31")));
        assert_eq!(task.topic(), "Initial process environment");
        doc.path = "/proc/12/task/31".into();
        assert_eq!(
            headline(&doc).as_deref(),
            Some("Thread directory · PID 12 · Metadata only")
        );
        for path in [
            "/proc/12/root/proc/1/status",
            "/proc/12/task/no-id/status",
            "/proc/12/task/31/fd/1",
            "/proc/12",
            "/proc/driver/status",
            "/tmp/12/status",
        ] {
            doc.path = path.into();
            assert!(page(&doc).is_none(), "{path}");
        }
        doc.path = "/proc/12/status".into();
        doc.kind = Kind::Kernel {
            filesystem: Filesystem::Sysfs,
        };
        assert!(page(&doc).is_none());
    }
}
