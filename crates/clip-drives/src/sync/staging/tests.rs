//! Interruption receipts are verified before either ordinary or named unions.
use super::*;
use std::os::unix::fs::symlink;

struct Fixture {
    _temp: tempfile::TempDir,
    db: Store,
    pair: SyncPair,
    portable: Root,
    local: Root,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let portable = Root::create(&temp.path().join("portable")).unwrap();
        let local = Root::create(&temp.path().join("local")).unwrap();
        fs::write(local.path.join("edit"), vec![0x6b; 1024 * 1024]).unwrap();
        let pair = SyncPair {
            id: "pair".into(),
            drive: "drive".into(),
            evidence: "test".into(),
            local_identity: None,
            portable_identity: None,
            relative: PathBuf::new(),
            local: local.path.clone(),
            paused: false,
            deletions: false,
            ram: false,
            last_success: None,
            status: String::new(),
        };
        let db = Store::open(&temp.path().join("registry.sqlite")).unwrap();
        Self {
            _temp: temp,
            db,
            pair,
            portable,
            local,
        }
    }
    fn owner(&self) -> Reconcile<'_> {
        Reconcile::new(
            &self.db,
            &self.pair,
            (&self.portable, &self.local),
            &NEVER_CANCEL,
            None,
        )
        .unwrap()
    }

    fn interrupted(&self, portable: bool, bytes: usize) -> (String, PathBuf) {
        let to = if portable {
            &self.portable
        } else {
            &self.local
        };
        interrupt_copy(&self.owner(), to, Path::new("edit"), bytes)
    }

    fn run(&self, named: bool) -> Result<SyncReport> {
        if named {
            changed(
                &self.db,
                &self.pair,
                &self.portable,
                &self.local,
                &std::collections::HashSet::from([self.local.path.join("edit")]),
                &NEVER_CANCEL,
                Options {
                    reuse: true,
                    ..Default::default()
                },
            )
        } else {
            synchronize_with(
                &self.db,
                &self.pair,
                (&self.portable, &self.local),
                &NEVER_CANCEL,
                |_, _| {},
                Options::default(),
            )
        }
    }
    fn receipt(&self, id: &str) -> Option<Pending> {
        self.db.get(KIND, id).unwrap()
    }

    fn has_pending(&self) -> bool {
        let filesystem = portable_filesystem(&self.pair, &self.portable).unwrap();
        pending(&self.db, &self.pair, filesystem.as_deref()).unwrap()
    }
}
fn interrupt_copy(
    owner: &Reconcile<'_>,
    to: &Root,
    source: &Path,
    bytes: usize,
) -> (String, PathBuf) {
    let entry = scan::observe(owner.local, source, true, u64::MAX, owner.cancel)
        .unwrap()
        .unwrap();
    let target = Path::new("nested/edit");
    let mut stage = Copy::new(owner, to, target, &entry, false).unwrap();
    let (parent, _) = to.parent(target, true).unwrap();
    let temporary = stage.create(&parent).unwrap();
    if bytes > 0 {
        temporary
            .as_file()
            .write_all_at(
                &fs::read(owner.local.path.join(source)).unwrap()[..bytes],
                0,
            )
            .unwrap();
        stage.progress(temporary.as_file(), bytes as u64).unwrap();
    }
    temporary.as_file().sync_all().unwrap();
    let (file, path) = temporary.keep().unwrap();
    (
        stage.id,
        fs::read_link(crate::root::anchor(&file)).unwrap_or(path),
    )
}

pub(crate) fn interrupt_portable_copy(
    db: &Store,
    pair: &SyncPair,
    portable: &Root,
    local: &Root,
    source: &Path,
    bytes: usize,
) -> (String, PathBuf) {
    let owner = Reconcile::new(db, pair, (portable, local), &NEVER_CANCEL, None).unwrap();
    interrupt_copy(&owner, portable, source, bytes)
}

static NEVER_CANCEL: AtomicBool = AtomicBool::new(false);

#[test]
fn named_sync_checks_only_receipts_for_its_view_or_local_pair() {
    let mut fixture = Fixture::new();
    fixture.pair.portable_identity = Some(StorageIdentity {
        filesystem: u64::MAX,
        inode: 256,
        birth: None,
    });
    let (portable, _) = fixture.interrupted(true, 0);
    let mut other = fixture.pair.clone();
    other.id = "other".into();
    let fsid = fixture.pair.portable_identity.as_ref().unwrap().filesystem;
    assert!(pending(&fixture.db, &other, Some(&fsid.to_string())).unwrap());
    assert!(!pending(&fixture.db, &other, Some(&(fsid - 1).to_string())).unwrap());

    retire(&fixture.db, &portable, None).unwrap();
    fixture.interrupted(false, 0);
    assert!(!pending(&fixture.db, &other, Some(&fsid.to_string())).unwrap());
    assert!(fixture.has_pending());
}

#[test]
fn empty_partial_and_complete_stages_recover_after_source_edits_and_parent_moves() {
    for portable in [true, false] {
        for bytes in [0, 256 * 1024, 1024 * 1024] {
            let fixture = Fixture::new();
            let (id, path) = fixture.interrupted(portable, bytes);
            let root = if portable {
                &fixture.portable
            } else {
                &fixture.local
            };
            fs::rename(root.path.join("nested"), root.path.join("moved")).unwrap();
            let moved = root.path.join("moved").join(path.file_name().unwrap());
            // Filesystem-normalized case and further edits must not invalidate
            // an already persisted prefix proof or leak its filename into union.
            let uppercase =
                moved.with_file_name(moved.file_name().unwrap().to_str().unwrap().to_uppercase());
            fs::rename(&moved, &uppercase).unwrap();
            fs::write(fixture.local.path.join("edit"), b"newer offline bytes").unwrap();
            fixture.run(true).unwrap();
            assert!(!uppercase.exists());
            assert!(fixture.receipt(&id).is_none());
            for root in [&fixture.portable, &fixture.local] {
                assert_eq!(
                    fs::read(root.path.join("edit")).unwrap(),
                    b"newer offline bytes"
                );
                assert!(
                    !root
                        .path
                        .join("moved")
                        .join(uppercase.file_name().unwrap())
                        .exists()
                );
            }
        }
    }
}

#[test]
fn changed_uncertain_and_non_file_stages_block_union_without_deleting_user_data() {
    for mode in [
        "changed",
        "unproven",
        "symlink",
        "duplicate",
        "unknown-length",
    ] {
        let fixture = Fixture::new();
        let (id, path) = fixture.interrupted(true, 256 * 1024);
        let original = fs::read(&path).unwrap();
        let external = fixture._temp.path().join("outside");
        fs::write(&external, b"must survive").unwrap();
        match mode {
            "changed" => fs::write(&path, vec![0x7c; original.len()]).unwrap(),
            "unproven" => {
                let mut pending = fixture.receipt(&id).unwrap();
                pending.created = false;
                fixture.db.put(KIND, &id, &pending).unwrap();
            }
            "symlink" => {
                fs::remove_file(&path).unwrap();
                symlink(&external, &path).unwrap();
            }
            "duplicate" => {
                fs::copy(&path, fixture.portable.path.join(path.file_name().unwrap())).unwrap();
            }
            "unknown-length" => File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_len(12345)
                .unwrap(),
            _ => unreachable!(),
        }
        let retained = fs::read(&path).unwrap();
        let error = fixture.run(false).err().unwrap().to_string();
        assert!(error.contains("retained"), "{mode}: {error}");
        assert_eq!(fs::read(&path).unwrap(), retained);
        assert_eq!(fs::read(external).unwrap(), b"must survive");
        assert!(fixture.receipt(&id).is_some());
        assert!(
            !fixture
                .local
                .path
                .join("nested")
                .join(path.file_name().unwrap())
                .exists()
        );
        assert!(!fixture.portable.path.join("edit").exists());
    }
}

#[test]
fn cleanup_quarantine_and_absent_stage_reconcile_with_reopened_registry() {
    for absent in [true, false] {
        let fixture = Fixture::new();
        let (id, path) = fixture.interrupted(true, 256 * 1024);
        let (_, quarantine) = names(&id).unwrap();
        let quarantined = path.with_file_name(quarantine);
        if absent {
            fs::remove_file(&path).unwrap();
        } else {
            fs::rename(&path, &quarantined).unwrap();
        }
        let db = Store::existing(&fixture._temp.path().join("registry.sqlite"), false).unwrap();
        let filesystem = portable_filesystem(&fixture.pair, &fixture.portable).unwrap();
        assert_eq!(
            db.0.query_row("SELECT value FROM version", [], |row| row.get::<_, u32>(0))
                .unwrap(),
            if filesystem.is_some() { 5 } else { 4 }
        );
        recover(
            &db,
            &fixture.pair,
            (&fixture.portable, &fixture.local),
            filesystem.as_deref(),
            &NEVER_CANCEL,
        )
        .unwrap();
        assert!(!quarantined.exists());
        assert!(fixture.receipt(&id).is_none());
        assert_eq!(
            db.0.query_row("SELECT count(*) FROM sync_stage_proofs", [], |row| row
                .get::<_, u64>(0))
                .unwrap(),
            0
        );
    }
}

#[test]
fn proof_commit_failure_retains_original_destination_and_can_retry() {
    let fixture = Fixture::new();
    fixture.run(false).unwrap();
    let original = fs::read(fixture.portable.path.join("edit")).unwrap();
    fs::write(fixture.local.path.join("edit"), vec![0x7c; original.len()]).unwrap();
    fixture.db.0.execute_batch("CREATE TRIGGER refuse_prefix BEFORE INSERT ON sync_stage_proofs WHEN NEW.bytes>0 BEGIN SELECT RAISE(FAIL,'prefix receipt fault'); END;").unwrap();
    assert!(
        fixture
            .run(false)
            .err()
            .unwrap()
            .to_string()
            .contains("prefix receipt fault")
    );
    assert_eq!(
        fs::read(fixture.portable.path.join("edit")).unwrap(),
        original
    );
    fixture
        .db
        .0
        .execute_batch("DROP TRIGGER refuse_prefix")
        .unwrap();
    fixture.run(false).unwrap();
    assert_eq!(
        fs::read(fixture.portable.path.join("edit")).unwrap(),
        vec![0x7c; original.len()]
    );
    assert!(!fixture.has_pending());
}

fn quarantine_deletion(fixture: &Fixture, name: &Path) -> (String, PathBuf) {
    let root = &fixture.local;
    let entry = scan::observe(root, name, true, u64::MAX, &NEVER_CANCEL)
        .unwrap()
        .unwrap();
    let mut receipt = Pending::new(&fixture.owner(), root, name, &entry).unwrap();
    receipt.rollback_deletion = true;
    let id = uuid::Uuid::new_v4().to_string();
    receipt.persist(&fixture.db, &id).unwrap();
    let original = root.path.join(name);
    let quarantined = original.with_file_name(names(&id).unwrap().1);
    fs::rename(original, &quarantined).unwrap();
    (id, quarantined)
}

#[test]
fn changed_quarantine_or_new_original_stops_sync_without_losing_either_edit() {
    for changed_quarantine in [false, true] {
        let fixture = Fixture::new();
        fixture.run(false).unwrap();
        let original = fixture.local.path.join("old");
        fs::write(&original, b"original").unwrap();
        let (id, quarantined) = quarantine_deletion(&fixture, Path::new("old"));
        let changed = if changed_quarantine {
            &quarantined
        } else {
            &original
        };
        fs::write(changed, b"modified").unwrap();

        let error = fixture.run(true).err().unwrap().to_string();
        assert!(error.contains(quarantined.to_str().unwrap()), "{error}");
        assert!(fixture.receipt(&id).is_some());
        assert_eq!(fs::read(changed).unwrap(), b"modified");
        if !changed_quarantine {
            assert_eq!(fs::read(&quarantined).unwrap(), b"original");
        }
        assert!(
            !fixture
                .portable
                .path
                .join(quarantined.file_name().unwrap())
                .exists()
        );
        assert!(!fixture.portable.path.join("old").exists());
    }
}

#[test]
fn recovery_restores_quarantined_link_as_a_link() {
    let mut fixture = Fixture::new();
    let original = Path::new("link");
    let target = Path::new("absent-target");
    symlink(target, fixture.local.path.join(original)).unwrap();
    let (id, quarantined) = quarantine_deletion(&fixture, original);
    fixture.run(true).unwrap();
    for root in [&fixture.portable, &fixture.local] {
        assert_eq!(fs::read_link(root.path.join(original)).unwrap(), target);
        assert!(fs::symlink_metadata(root.path.join(quarantined.file_name().unwrap())).is_err());
    }
    assert!(fixture.receipt(&id).is_none());

    fixture.pair.deletions = true;
    fs::remove_file(fixture.portable.path.join(original)).unwrap();
    fixture.run(false).unwrap();
    assert!(fs::symlink_metadata(fixture.local.path.join(original)).is_err());
    assert!(!fixture.has_pending());
}

#[test]
fn deletion_receipt_failure_leaves_original_in_place() {
    let mut fixture = Fixture::new();
    fixture.run(false).unwrap();
    fixture.pair.deletions = true;
    fs::remove_file(fixture.portable.path.join("edit")).unwrap();
    fixture
        .db
        .0
        .execute_batch(
            "CREATE TRIGGER refuse_deletion BEFORE INSERT ON entities
         WHEN NEW.kind='sync-stage' AND json_extract(NEW.json,'$.rollback_deletion')=1
         BEGIN SELECT RAISE(FAIL,'deletion receipt fault'); END;",
        )
        .unwrap();
    let error = fixture.run(false).err().unwrap().to_string();
    assert!(error.contains("deletion receipt fault"), "{error}");
    assert_eq!(
        fs::read(fixture.local.path.join("edit")).unwrap(),
        vec![0x6b; 1024 * 1024]
    );
    assert!(!fixture.has_pending());

    fixture
        .db
        .0
        .execute_batch("DROP TRIGGER refuse_deletion")
        .unwrap();
    fixture.run(false).unwrap();
    assert!(!fixture.local.path.join("edit").exists());
    assert!(!fixture.has_pending());
}

#[test]
fn changed_or_unacknowledged_link_stages_stay_pending_and_outside_the_union() {
    for acknowledged in [true, false] {
        let fixture = Fixture::new();
        let link = Path::new("folder/address");
        for root in [&fixture.portable, &fixture.local] {
            fs::create_dir(root.path.join("folder")).unwrap();
        }
        let old = Path::new("../old-target");
        let new = Path::new("../new-target");
        symlink(old, fixture.portable.path.join(link)).unwrap();
        symlink(new, fixture.local.path.join(link)).unwrap();
        let entry = scan::observe(&fixture.local, link, false, 0, &NEVER_CANCEL)
            .unwrap()
            .unwrap();
        let (parent, _) = fixture.portable.parent(link, false).unwrap();
        let owner = fixture.owner();
        let mut stage = Copy::new(&owner, &fixture.portable, link, &entry, false).unwrap();
        let staged = stage.create_link(&fixture.portable, &parent, new).unwrap();
        let kept = if acknowledged {
            fs::remove_file(&staged).unwrap();
            let edited = Path::new("../intervening-rename");
            symlink(edited, &staged).unwrap();
            edited
        } else {
            stage.pending.created = false;
            fixture.db.put(KIND, &stage.id, &stage.pending).unwrap();
            new
        };
        fs::write(fixture.local.path.join("folder/from-local"), b"local edit").unwrap();
        fs::write(
            fixture.portable.path.join("from-portable"),
            b"portable edit",
        )
        .unwrap();
        let message = fixture.run(true).err().unwrap().to_string();
        assert!(
            message.contains("Unverified interrupted symlink staging candidate"),
            "{message}"
        );
        assert_eq!(fs::read_link(&staged).unwrap(), kept);
        assert_eq!(
            fs::read_link(fixture.portable.path.join(link)).unwrap(),
            old
        );
        assert_eq!(fs::read_link(fixture.local.path.join(link)).unwrap(), new);
        assert!(
            fs::symlink_metadata(
                fixture
                    .local
                    .path
                    .join("folder")
                    .join(staged.file_name().unwrap())
            )
            .is_err()
        );
        assert_eq!(
            fs::read(fixture.portable.path.join("folder/from-local")).unwrap(),
            b"local edit"
        );
        assert_eq!(
            fs::read(fixture.local.path.join("from-portable")).unwrap(),
            b"portable edit"
        );
        assert!(fixture.has_pending());

        fs::remove_file(staged).unwrap();
        fixture.run(false).unwrap();
        assert!(!fixture.has_pending());
    }
}

#[test]
fn restart_recovers_interrupted_symlink_installs_and_replacements() {
    const CHILD_INPUT: &str = "LITTLE_CLIP_TEST_INTERRUPTED_SYNC_LINK";
    const EXIT_AT_STAGE: i32 = 73;
    const NEW_LINK: &str = "../new-target";
    let target = Path::new("transition");
    if let Some(base) = std::env::var_os(CHILD_INPUT).map(PathBuf::from) {
        let db = Store::existing(&base.join("registry.sqlite"), false).unwrap();
        let pair = db.get::<SyncPair>("pair", "pair").unwrap().unwrap();
        let portable = Root::open(&base.join("portable")).unwrap();
        let local = Root::open(&pair.local).unwrap();
        let gate = crate::root::copy_gate::Gate::link_stage(&portable, target);
        std::thread::spawn(move || {
            synchronize(&db, &pair, &portable, &local, &NEVER_CANCEL, |_, _| {}).unwrap();
        });
        let checkpoint = gate.wait().unwrap();
        assert_eq!(fs::read_link(checkpoint.path).unwrap(), Path::new(NEW_LINK));
        std::process::exit(EXIT_AT_STAGE);
    }

    for previous in [None, Some("../old-target")] {
        let fixture = Fixture::new();
        if let Some(previous) = previous {
            for root in [&fixture.local, &fixture.portable] {
                symlink(previous, root.path.join(target)).unwrap();
            }
        }
        fixture.run(false).unwrap();
        fixture
            .db
            .put("pair", &fixture.pair.id, &fixture.pair)
            .unwrap();
        if previous.is_some() {
            fs::remove_file(fixture.local.path.join(target)).unwrap();
        }
        symlink(NEW_LINK, fixture.local.path.join(target)).unwrap();

        let result = little_clip_core::process::CommandRequest::new(
            std::env::current_exe().unwrap(),
        )
        .args([
            "sync::staging::tests::restart_recovers_interrupted_symlink_installs_and_replacements",
            "--exact",
        ])
        .env(CHILD_INPUT, fixture._temp.path())
        .timeout(Duration::from_secs(25))
        .run()
        .unwrap();
        assert_eq!(
            result.status.code(),
            Some(EXIT_AT_STAGE),
            "{}",
            result.stderr_lossy()
        );
        assert_eq!(
            fs::read_link(fixture.portable.path.join(target)).ok(),
            previous.map(PathBuf::from)
        );
        assert!(fixture.has_pending());

        fixture.run(false).unwrap();
        for root in [&fixture.local, &fixture.portable] {
            assert_eq!(
                fs::read_link(root.path.join(target)).unwrap(),
                Path::new(NEW_LINK)
            );
            let mut names = fs::read_dir(&root.path)
                .unwrap()
                .map(|item| item.unwrap().file_name())
                .collect::<Vec<_>>();
            names.sort();
            assert_eq!(
                names,
                ["edit", "transition"],
                "staging leaked below {}",
                root.path.display()
            );
        }
        assert!(!fixture.has_pending());
    }
}
