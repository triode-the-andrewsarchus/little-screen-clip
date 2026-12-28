//! Verified forward and reverse loop relationships from documented sysfs metadata, without device I/O.
#[cfg(any(test, feature = "ui"))]
pub(in crate::system) mod view;
use super::super::{
    Document, Relation,
    collector::Reads,
    identity,
    model::{Fact, Outcome},
};
use little_clip_core::kernel_interface::{self, Kind};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_ENTRIES: usize = 128;
const MAX_MATCHES: u64 = 16;
const COVERAGE: &str = "Loop inventory coverage";
const ENTRIES: &str = "Block entries seen";
const LOOPS: &str = "Loop entries seen";
const CHECKS: &str = "Backing checks attempted";
const FAILED: &str = "Unresolved backing checks";
const MATCHES: &str = "Matching attachments";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Association {
    #[serde(with = "super::super::path_serde")]
    pub object: PathBuf,
    #[serde(with = "super::super::path_serde")]
    pub backing: PathBuf,
    pub identity: Vec<u64>,
    pub sequence: u64,
}
impl Relation {
    /// Explains why an earlier or inconsistent loop attachment cannot be followed.
    /// This compares only recorded evidence. Activation verifies the target again.
    pub fn attachment_warning(&self, doc: &Document) -> Option<&'static str> {
        let Some(link) = &self.loop_association else {
            return (self.label == "Backing file").then_some("Backing identity unavailable");
        };
        if doc.last_error.is_some() || doc.invalidated() {
            return Some("Earlier attachment");
        }
        if doc.path == link.backing {
            return (doc.identity != link.identity).then_some("File identity changed");
        }
        let Some(storage) = doc.storage.as_ref().filter(|s| !s.retained) else {
            return Some("Loop device unavailable");
        };
        if storage.disk != link.object
            || storage.backing.as_ref() != Some(&link.backing)
            || self.target != link.backing
            || self.identity.as_ref() != Some(&link.identity)
        {
            return Some("Backing identity changed");
        }
        let sequence = doc
            .observed_attribute(&storage.disk, "diskseq")
            .filter(|fact| fact.observed_generation.is_none_or(|g| g == doc.generation))
            .and_then(Fact::unsigned_value);
        match sequence {
            Some(n) if n == link.sequence => None,
            Some(_) => Some("Disk sequence changed"),
            None => Some("Disk sequence unavailable"),
        }
    }
}

impl Document {
    pub(in crate::system) fn verified_backing(&self) -> Option<&Association> {
        self.relations
            .iter()
            .find(|r| r.label == "Backing file" && r.attachment_warning(self).is_none())?
            .loop_association
            .as_ref()
    }
}

impl Association {
    pub fn verify(
        &self,
        fresh_observation: Option<&Document>,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Loop association verification cancelled".into());
        }
        let matches = if let Some(current) =
            fresh_observation.filter(|doc| doc.path == self.object || doc.path == self.backing)
        {
            self.matches_snapshot(current)
        } else {
            // An unrelated observation cannot establish a loop attachment.
            let current = super::super::cache::collect(&self.object, cancelled)?;
            self.matches_snapshot(&current)
        };
        if cancelled.load(Ordering::Relaxed) {
            return Err("Loop association verification cancelled".into());
        }
        if !matches {
            return Err("Loop attachment changed; refresh the original object".into());
        }
        Ok(())
    }
    fn matches_snapshot(&self, current: &Document) -> bool {
        current.last_error.is_none()
            && !current.invalidated()
            && (current.path == self.object || current.path == self.backing)
            && current.relations.iter().any(|relation| {
                relation.loop_association.as_ref().is_some_and(|observed| {
                    observed.object == self.object
                        && observed.identity == self.identity
                        && observed.sequence == self.sequence
                })
            })
    }
    pub(super) fn capture(root: &Path, backing: &Path, reads: &mut Reads) -> io::Result<Self> {
        let identity = backing_identity(backing)?;
        let sequence = observe(root, backing, &identity, reads)?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Interrupted,
                "Backing identity changed during observation",
            )
        })?;
        Ok(Self {
            object: root.canonicalize()?,
            backing: backing.into(),
            identity,
            sequence,
        })
    }
    #[cfg(test)]
    fn verify_with(&self, root: &Path, reads: &mut Reads) -> Result<(), String> {
        let observed = observe(root, &self.backing, &self.identity, reads)
            .map_err(|error| error.to_string())?;
        if observed != Some(self.sequence) {
            return Err("Loop attachment changed; refresh the originating file".into());
        }
        Ok(())
    }
}
pub(in crate::system) fn is_loop(root: &Path) -> bool {
    root.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("loop"))
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}
fn backing_identity(path: &Path) -> io::Result<Vec<u64>> {
    let file = kernel_interface::pin(path, true)?;
    let kind = kernel_interface::classify_handle(&file)?;
    if !(matches!(kind, Kind::Block { .. })
        || (kind == Kind::Content && file.metadata()?.is_file()))
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Not a regular file or block backing resource",
        ));
    }
    Ok(identity::fingerprint(&file.metadata()?))
}
fn sequence(root: &Path, reads: &mut Reads) -> io::Result<u64> {
    reads
        .read_fresh(&root.join("diskseq"))?
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Invalid loop disk sequence"))
}
fn observe(
    root: &Path,
    image: &Path,
    expected: &[u64],
    reads: &mut Reads,
) -> io::Result<Option<u64>> {
    let backing = reads.loop_backing(root)?;
    if backing_identity(&backing)? != expected || backing_identity(image)? != expected {
        return Ok(None);
    }
    let before = sequence(root, reads)?;
    let current = reads.loop_backing(root)?;
    let stable = current == backing
        && backing_identity(&current)? == expected
        && backing_identity(image)? == expected
        && sequence(root, reads)? == before;
    if !stable {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Loop association changed during observation",
        ));
    }
    Ok(Some(before))
}
pub(in crate::system) fn collect(document: &mut Document, checkpoint: &mut dyn FnMut(&Document)) {
    collect_at(
        document,
        Path::new("/sys/class/block"),
        &mut Reads::new(),
        checkpoint,
    );
}
fn collect_at(
    document: &mut Document,
    class: &Path,
    reads: &mut Reads,
    checkpoint: &mut dyn FnMut(&Document),
) {
    if document.kind != Kind::Content || document.interface_directory {
        return;
    }
    let mut coverage = Outcome::Observed;
    let (mut seen, mut loops, mut checks, mut failed, mut matches) = (0, 0, 0, 0, 0);
    let entries = match std::fs::read_dir(class) {
        Ok(entries) => entries,
        Err(error) => {
            document
                .facts
                .push(Fact::failure(COVERAGE, class.into(), error));
            checkpoint(document);
            return;
        }
    };
    for (index, entry) in entries.take(MAX_ENTRIES + 1).enumerate() {
        if index == MAX_ENTRIES || matches == MAX_MATCHES {
            coverage = Outcome::Truncated;
            break;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                coverage = Outcome::Truncated;
                continue;
            }
        };
        seen += 1;
        if !is_loop(&entry.path()) {
            continue;
        }
        loops += 1;
        let root = entry.path();
        if !root.join("loop").is_dir() {
            continue;
        }
        checks += 1;
        match observe(&root, &document.path, &document.identity, reads) {
            Ok(Some(sequence)) => {
                let mut relation = Relation::new(
                    format!(
                        "Associated {} (observed)",
                        entry.file_name().to_string_lossy()
                    ),
                    root,
                );
                relation.loop_association = Some(Association {
                    object: relation
                        .target
                        .canonicalize()
                        .unwrap_or_else(|_| relation.target.clone()),
                    backing: document.path.clone(),
                    identity: document.identity.clone(),
                    sequence,
                });
                document.relations.push(relation);
                matches += 1;
                checkpoint(document);
            }
            Ok(None) => {}
            Err(error) => {
                failed += 1;
                coverage = Outcome::Truncated;
                document
                    .facts
                    .push(Fact::failure("Loop association observation", root, error));
            }
        }
    }
    for (name, value) in [
        (ENTRIES, seen),
        (LOOPS, loops),
        (CHECKS, checks),
        (FAILED, failed),
        (MATCHES, matches),
    ] {
        document
            .facts
            .push(Fact::counter(name, value, class, "loop inventory"));
    }
    let mut fact = Fact::text(
        COVERAGE,
        format!(
            "{matches} matching attachments observed. At most {MAX_ENTRIES} entries scanned and {MAX_MATCHES} associations retained. Other attachments may exist and paths can change."
        ),
        class.into(),
    );
    fact.outcome = coverage;
    document.facts.push(fact);
    checkpoint(document);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::BTreeMap,
        os::unix::{ffi::OsStringExt, fs::symlink},
    };
    fn fixture(
        image_name: std::ffi::OsString,
    ) -> (tempfile::TempDir, PathBuf, PathBuf, Document, Reads) {
        let temp = tempfile::tempdir().unwrap();
        let image = temp.path().join(image_name);
        std::fs::write(&image, b"image").unwrap();
        let class = temp.path().join("class/block");
        std::fs::create_dir_all(&class).unwrap();
        let root = class.join("loop7");
        std::fs::create_dir_all(root.join("loop")).unwrap();
        symlink(&class, root.join("subsystem")).unwrap();
        let document = super::super::super::worker::interface(&image).unwrap();
        use std::os::unix::ffi::OsStrExt;
        let mut path = image.as_os_str().as_bytes().to_vec();
        path.push(b'\n');
        let reads = Reads::fixture(BTreeMap::from([
            (root.join("loop/backing_file"), path),
            (root.join("diskseq"), b"12\n".to_vec()),
        ]));
        (temp, class, root, document, reads)
    }
    #[test]
    fn ordinary_file_inspection_preserves_filename_bytes_and_uses_shared_relations() {
        for name in [
            std::ffi::OsString::from("image with spaces  "),
            std::ffi::OsString::from_vec(b"image-\xff".to_vec()),
            std::ffi::OsString::from("image\n"),
        ] {
            let (_temp, class, root, mut document, mut reads) = fixture(name);
            assert!(document.relations.is_empty());
            assert_eq!(reads.loop_backing(&root).unwrap(), document.path);
            collect_at(&mut document, &class, &mut reads, &mut |_| {});
            assert_eq!(document.relations.len(), 1);
            assert_eq!(
                document.relations[0]
                    .loop_association
                    .as_ref()
                    .unwrap()
                    .sequence,
                12
            );
        }
    }
    #[test]
    fn inventory_counts_distinguish_excluded_entries_unseen_controls_and_inconclusive_checks() {
        let (_temp, class, _, mut doc, mut reads) = fixture("image".into());
        std::fs::create_dir(class.join("loop7p1")).unwrap();
        std::fs::create_dir(class.join("loop8")).unwrap();
        std::fs::create_dir_all(class.join("loop9/loop")).unwrap();
        collect_at(&mut doc, &class, &mut reads, &mut |_| {});
        for (label, expected) in [
            (ENTRIES, 4),
            (LOOPS, 3),
            (CHECKS, 2),
            (FAILED, 1),
            (MATCHES, 1),
        ] {
            let fact = doc.observed_fact(label).unwrap();
            assert_eq!(fact.unsigned_value(), Some(expected));
            assert_eq!(fact.source, class);
        }
        assert_eq!(doc.facts.last().unwrap().outcome, Outcome::Truncated);
        assert!(view::headline(&doc).unwrap().contains("Matches 1"));
        doc.facts
            .iter_mut()
            .find(|fact| fact.label == MATCHES)
            .unwrap()
            .retained = true;
        assert_eq!(view::headline(&doc), None);
    }
    #[test]
    fn hardlink_matches_but_replaced_file_and_deleted_path_do_not() {
        let (temp, class, root, mut document, mut reads) = fixture("image".into());
        let alias = temp.path().join("alias");
        std::fs::hard_link(&document.path, &alias).unwrap();
        document = super::super::super::worker::interface(&alias).unwrap();
        collect_at(&mut document, &class, &mut reads, &mut |_| {});
        assert_eq!(document.relations.len(), 1);
        std::fs::remove_file(&alias).unwrap();
        std::fs::write(&alias, b"replacement").unwrap();
        assert_eq!(
            observe(&root, &alias, &document.identity, &mut reads).unwrap(),
            None
        );
        let mut values = BTreeMap::new();
        values.insert(
            root.join("loop/backing_file"),
            format!("{} (deleted)\n", document.path.display()).into_bytes(),
        );
        assert_eq!(
            Reads::fixture(values)
                .loop_backing(&root)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
    }
    #[test]
    fn missing_sequence_and_lookalike_registration_never_publish_an_attachment() {
        let (_temp, class, root, mut document, _reads) = fixture("image".into());
        let mut reads = Reads::fixture(BTreeMap::from([(
            root.join("loop/backing_file"),
            format!("{}\n", document.path.display()).into_bytes(),
        )]));
        collect_at(&mut document, &class, &mut reads, &mut |_| {});
        assert!(document.relations.is_empty());
        // An unregistered directory with convincing loop naming stays unsupported.
        std::fs::remove_file(root.join("subsystem")).unwrap();
        assert_eq!(
            reads.loop_backing(&root).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
        assert!(!is_loop(Path::new("loop7p1")));
    }
    #[test]
    fn relation_activation_rechecks_sequence_and_backing_identity() {
        let (_temp, class, root, mut document, mut reads) = fixture("image".into());
        collect_at(&mut document, &class, &mut reads, &mut |_| {});
        let association = document.relations[0].loop_association.as_ref().unwrap();
        association.verify_with(&root, &mut reads).unwrap();
        let mut changed = Reads::fixture(BTreeMap::from([
            (
                root.join("loop/backing_file"),
                format!("{}\n", document.path.display()).into_bytes(),
            ),
            (root.join("diskseq"), b"13\n".to_vec()),
        ]));
        assert!(association.verify_with(&root, &mut changed).is_err());
        std::fs::remove_file(&document.path).unwrap();
        std::fs::write(&document.path, b"new image").unwrap();
        assert!(association.verify_with(&root, &mut reads).is_err());
    }
    #[test]
    fn inventory_caps_and_kind_guard_are_reported_without_assuming_absence() {
        let (_temp, class, _root, mut document, mut reads) = fixture("image".into());
        for index in 0..140 {
            std::fs::create_dir(class.join(format!("other{index}"))).unwrap();
        }
        collect_at(&mut document, &class, &mut reads, &mut |_| {});
        assert_eq!(document.facts.last().unwrap().outcome, Outcome::Truncated);
        assert_eq!(
            document.observed_fact(ENTRIES).unwrap().unsigned_value(),
            Some(MAX_ENTRIES as u64)
        );
        document.kind = Kind::Kernel {
            filesystem: kernel_interface::Filesystem::Proc,
        };
        document.facts.clear();
        document.relations.clear();
        collect_at(&mut document, &class, &mut reads, &mut |_| {});
        assert!(document.facts.is_empty() && document.relations.is_empty());
    }
    fn forward_link(document: &mut Document, root: &Path, reads: &mut Reads) -> Relation {
        let image = document.path.clone();
        document.path = root.into();
        let mut storage = super::super::tests::storage(root);
        super::super::backing(document, &mut storage, root, reads);
        assert_eq!(storage.backing.as_ref(), Some(&image));
        document
            .relations
            .iter()
            .find(|r| r.label == "Backing file")
            .unwrap()
            .clone()
    }
    pub(super) fn mapping_facts(root: &Path, sequence: u64) -> Vec<Fact> {
        let mut offset = Fact::text("Backing offset", "4096", root.join("loop/offset"));
        offset.value = Some("4.0 KiB".into());
        offset.semantic = Some(crate::system::model::Value::Measurement {
            value: 4096.0,
            unit: "bytes".into(),
        });
        vec![
            offset,
            Fact::counter("Disk sequence", sequence, &root.join("diskseq"), "fixture"),
            Fact::counter("Capacity", 512000, &root.join("size"), "fixture"),
        ]
    }

    #[test]
    fn verified_backing_range_renders_only_for_the_observed_sequence() {
        use crate::system::{model::Value, overview::Focus};
        use little_clip_core::{config::WorkbenchAppearance, palette::AppPalette};
        let (_temp, _, root, mut doc, mut reads) = fixture("file.img".into());
        let mut disk = super::super::tests::storage(&root);
        disk.class = "Loop device".into();
        disk.backing = Some(doc.path.clone());
        let link = forward_link(&mut doc, &root, &mut reads);
        assert_eq!(link.loop_association.unwrap().sequence, 12);
        doc.facts = mapping_facts(&root, 12);
        doc.storage = Some(disk.clone());
        let palette = AppPalette::for_appearance(WorkbenchAppearance::Light);
        let colors = clip_ui::ui_appearance::WorkbenchColors::from_palette(&palette);
        for (sequence, show_range) in [(12, true), (13, false)] {
            doc.facts[1].semantic = Some(Value::Integer(sequence));
            doc.facts[1].value = Some(sequence.to_string());
            assert_eq!(doc.verified_backing().is_some(), show_range);
            assert_eq!(doc.summary().contains("file.img"), show_range);
            for strip in crate::system::overview::testing::full_strips(&doc, [148., 338., 680.]) {
                let text = strip.labels.join(" ");
                assert_eq!(text.contains("file.img"), show_range, "{text}");
                assert_eq!(
                    text.contains("Disk sequence changed"),
                    !show_range,
                    "{text}"
                );
                assert!(!text.contains('→'), "{text}");
            }
            let frame = clip_ui::test_support::run_frame(
                &egui::Context::default(),
                Default::default(),
                |ctx| {
                    ctx.root_ui(|ui| {
                        assert!(view::device(ui, &doc, &disk, colors, &mut Focus::default()));
                    });
                },
            );
            let range = frame.shapes.iter().any(|shape| {
                matches!(&shape.shape,egui::Shape::Text(t)
                    if t.galley.job.text.contains("Backing bytes 4096 to 516096"))
            });
            assert_eq!(range, show_range);
            let has_label = |text| {
                frame.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(t) if t.galley.job.text.contains(text))
            })
            };
            assert_eq!(has_label("Attachment unverified"), !show_range);
            assert_eq!(has_label("Reported backing path"), !show_range);
        }
    }
    #[test]
    fn attachment_requires_the_same_identity_source_and_current_observation() {
        let (_temp, _, root, mut doc, mut reads) = fixture("sample.img".into());
        let mut disk = super::super::tests::storage(&root);
        disk.class = "Loop device".into();
        disk.backing = Some(doc.path.clone());
        forward_link(&mut doc, &root, &mut reads);
        doc.facts = mapping_facts(&root, 12);
        doc.storage = Some(disk);
        doc.generation = 100;
        doc.stamp_fact_generations();
        assert!(doc.verified_backing().is_some());
        for change in [
            (|d: &mut Document| d.storage.as_mut().unwrap().retained = true) as fn(&mut Document),
            |d| d.facts[1].retained = true,
            |d| d.generation += 1,
            |d| d.facts[1].source = d.path.join("other/diskseq"),
            |d| d.relations[0].identity = None,
            |d| d.relations[0].loop_association = None,
            |d| d.last_error = Some("Interrupted".into()),
        ] {
            let mut changed = doc.clone();
            change(&mut changed);
            assert!(changed.verified_backing().is_none());
            assert!(changed.relations[0].attachment_warning(&changed).is_some());
        }
    }

    #[test]
    fn forward_link_carries_attachment_evidence_and_both_directions_verify_same_snapshot() {
        let (temp, _class, root, mut document, mut reads) = fixture("image  ".into());
        let image = document.path.clone();
        let alias = temp.path().join("hardlink-alias");
        std::fs::hard_link(&image, &alias).unwrap();
        let relation = forward_link(&mut document, &root, &mut reads);
        assert!(relation.identity.is_some());
        let association = relation.loop_association.as_ref().unwrap().clone();
        assert_eq!(association.object, root);
        assert!(association.matches_snapshot(&document));
        let reverse = Association::capture(&root, &alias, &mut reads).unwrap();
        assert!(reverse.matches_snapshot(&document));
        document.last_error = Some("collector timed out".into());
        assert!(!association.matches_snapshot(&document));
        document.last_error = None;
        document.relations[0]
            .loop_association
            .as_mut()
            .unwrap()
            .sequence += 1;
        assert!(!association.matches_snapshot(&document));
    }
    #[test]
    fn navigation_reuses_fresh_observations_and_rejects_cancellation_and_failures() {
        let (_temp, class, root, mut backing, mut reads) = fixture("image".into());
        let mut object = backing.clone();
        let relation = forward_link(&mut object, &root, &mut reads);
        let association = relation.loop_association.unwrap();
        collect_at(&mut backing, &class, &mut reads, &mut |_| {});

        let cancelled = AtomicBool::new(false);
        for document in [&mut object, &mut backing] {
            assert!(association.verify(Some(document), &cancelled).is_ok());
            assert!(
                association
                    .verify(Some(document), &AtomicBool::new(true))
                    .unwrap_err()
                    .contains("cancelled")
            );
            document.last_error = Some("Collector timed out".into());
            assert!(
                association
                    .verify(Some(document), &cancelled)
                    .unwrap_err()
                    .contains("attachment changed")
            );
        }
    }
    #[test]
    fn unverified_forward_attachment_is_visible_but_navigation_is_disabled() {
        let (_temp, _class, root, mut document, _reads) = fixture("image".into());
        let image = document.path.clone();
        let mut reads = Reads::fixture(BTreeMap::from([(
            root.join("loop/backing_file"),
            format!("{}\n", image.display()).into_bytes(),
        )]));
        let relation = forward_link(&mut document, &root, &mut reads);
        assert!(relation.identity.is_none() && relation.loop_association.is_none());
        assert!(
            document
                .facts
                .iter()
                .any(|fact| fact.label == "Backing link verification"
                    && fact.outcome == Outcome::Missing
                    && fact.value.is_some())
        );
    }
}
