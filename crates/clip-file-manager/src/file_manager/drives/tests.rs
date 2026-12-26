//! Read-only reply handoff tests never start IPC or open the fixture device paths.
use super::*;

#[test]
fn conflict_notices_distinguish_incomplete_preservation_and_later_completion_once() {
    let mut conflict = DriveConflict {
        id: "owned-conflict".into(),
        pair: "owned-pair".into(),
        path: "report.txt".into(),
        portable: "report.portable.txt".into(),
        local: "report.local.txt".into(),
        message: "Preserving both sides".into(),
        complete: false,
        resolved: false,
    };
    let status = |conflict: &DriveConflict| DriveStatus {
        conflicts: vec![conflict.clone()],
        ..Default::default()
    };
    let mut drives = Drives::default();
    drives.accept_status(status(&conflict));
    let (notice, attention) = drives.notice.take().unwrap();
    assert!(attention);
    assert!(notice.contains("incomplete"), "{notice}");
    assert!(!notice.contains("were preserved"), "{notice}");
    drives.accept_status(status(&conflict));
    assert!(
        drives.notice.is_none(),
        "An unchanged conflict repeated its notice"
    );

    conflict.complete = true;
    drives.accept_status(status(&conflict));
    let (notice, attention) = drives.notice.take().unwrap();
    assert!(attention, "The conflict still needs a resolution");
    assert!(notice.contains("were preserved"), "{notice}");
    assert!(!notice.contains("incomplete"), "{notice}");
    drives.accept_status(status(&conflict));
    assert!(drives.notice.is_none());

    // Retiring old notification history must keep both observed states of the
    // current conflict, or routine polling would advertise completion again.
    for index in 0..2050 {
        drives.seen.insert(format!("expired-operation-{index}"));
    }
    drives.accept_status(status(&conflict));
    drives.accept_status(status(&conflict));
    assert!(drives.notice.is_none());
    conflict.resolved = true;
    drives.accept_status(status(&conflict));
    assert!(drives.notice.is_none());
}

#[test]
fn multiline_job_notice_keeps_the_full_report_in_persistent_details() {
    let operation = DriveOperation {
        id: "owned-report".into(),
        title: "Measure local metadata".into(),
        state: "complete".into(),
        message: "Local drive metadata\nSync baselines: 12 paths".into(),
        files: 0,
        bytes: 0,
        started: 1,
        finished: Some(2),
        sync_completion: None,
        ram_export: None,
        backup_publication: None,
        catalog_unmount: None,
        backup_staging: None,
        partition: None,
    };
    let mut drives = Drives {
        initialized: true,
        ..Default::default()
    };
    drives.accept_status(DriveStatus {
        operations: vec![operation.clone()],
        ..Default::default()
    });
    let (notice, failed) = drives.notice.as_ref().unwrap();
    assert!(!failed);
    assert!(notice.contains("Local drive metadata") && notice.contains("Open Jobs"));
    assert!(!notice.contains("Sync baselines"));
    assert_eq!(drives.status.operations[0].message, operation.message);
}

#[test]
fn ram_status_distinguishes_observed_changes_full_checks_and_export_history() {
    let mut session: RamSession = serde_json::from_value(serde_json::json!({
        "identity": {"device":1,"inode":2,"mount":3},
        "id":"owned", "drive":"portable", "path":"/tmp/owned",
        "ready":true, "connected":false, "status":"Retained offline"
    }))
    .unwrap();
    assert_eq!(ram_pending_label(&session), "Pending changes unknown");
    assert!(ram_description(&session).contains("Drive: portable\nRAM folder: /tmp/owned"));
    assert!(ram_description(&session).contains("Drive sync not yet confirmed"));
    session.last_saved = Some(RamSave {
        path: "/tmp/export".into(),
        completed: 123,
        populated: true,
    });
    assert!(ram_description(&session).contains("Drive sync not yet confirmed"));
    session.pending = Some(RamPending {
        paths: 0,
        full_check_required: true,
    });
    assert_eq!(ram_pending_label(&session), "Full check required");
    session.pending.as_mut().unwrap().paths = 7;
    assert_eq!(ram_pending_label(&session), "7+ pending · full check");
    session.pending.as_mut().unwrap().full_check_required = false;
    assert_eq!(ram_pending_label(&session), "7 pending changes observed");
    session.pending.as_mut().unwrap().paths = 0;
    session.last_flushed = Some(123);
    assert_eq!(ram_pending_label(&session), "0 pending changes observed");
    assert!(ram_description(&session).contains("Last confirmed drive sync:"));
    session.last_flushed = Some(u64::MAX);
    assert!(ram_description(&session).contains("unknown time"));
}

#[test]
fn ram_menu_explains_the_refusal_and_only_queues_after_resources_recover() {
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

    let drive = preview("owned-ram-menu").drive;
    let mut drives = Drives::default();
    let reason = "Insufficient tmpfs space. Choose a larger RAM directory.";
    drives
        .status
        .ram_unavailable_by_drive
        .insert(drive.id.clone(), reason.into());
    let mut ui = Harness::builder()
        .with_size([520.0, 260.0])
        .with_context_setup(|ctx| {
            ctx.global_style_mut(|style| style.interaction.tooltip_delay = 0.0);
        })
        .build_ui_state(
            |ui, drives| {
                ui.button("Drive menu").context_menu(|ui| {
                    drives.ram_copy_menu(ui, &drive, &mut None);
                });
            },
            drives,
        );

    ui.get_by_label("Drive menu").click_secondary();
    ui.run();
    let copy = ui.get_by_label("Copy to RAM");
    assert!(copy.accesskit_node().is_disabled());
    copy.hover();
    ui.run();
    ui.get_by_label(reason);
    ui.get_by_label("Copy to RAM").click();
    ui.run();
    assert!(ui.state().queue.is_empty());

    ui.state_mut().status.ram_unavailable_by_drive.clear();
    ui.get_by_label("Drive menu").click_secondary();
    ui.run();
    let copy = ui.get_by_label("Copy to RAM");
    assert!(!copy.accesskit_node().is_disabled());
    copy.click();
    ui.run();
    assert_eq!(ui.state().queue.len(), 1);
    assert!(
        matches!(&ui.state().queue[0].1, DriveRequest::CopyToRam { drive: id } if id == &drive.id)
    );
}

fn policy_request(relative: &str) -> DriveRequest {
    DriveRequest::GetRule {
        drive: "owned".into(),
        relative: relative.into(),
    }
}
fn policy_reply(relative: &str) -> DriveReply {
    DriveReply::Rule(Some(DriveRule {
        id: "saved".into(),
        drive: "owned".into(),
        relative: relative.into(),
        catalog: false,
        index: true,
    }))
}

#[test]
fn a_policy_editor_waits_for_exact_settings_and_ignores_stale_lookup_replies() {
    let mut drives = Drives::default();
    drives.status.next_offset = Some(100);
    assert!(drives.status.rules.is_empty());
    drives.send(policy_request("old"));
    let old = drives.dialog_generation;
    drives.send(policy_request("current"));
    let current = drives.dialog_generation;
    drives.accept_reply(old, policy_request("old"), Err("late old failure".into()));
    drives.accept_reply(old, policy_request("old"), Ok(policy_reply("old")));
    assert!(drives.notice.is_none());
    assert!(
        matches!(drives.dialog, Some(Dialog::PolicyLoading { generation }) if generation == current)
    );
    drives.accept_reply(
        current,
        policy_request("current"),
        Ok(policy_reply("current")),
    );
    assert!(
        matches!(drives.dialog, Some(Dialog::Policy { ref relative, catalog: false, index: true, .. }) if relative == std::path::Path::new("current"))
    );
    drives.send(policy_request("no-override"));
    drives.accept_reply(
        drives.dialog_generation,
        policy_request("no-override"),
        Ok(DriveReply::Rule(None)),
    );
    assert!(matches!(
        drives.dialog,
        Some(Dialog::Policy {
            catalog: true,
            index: true,
            ..
        })
    ));
}

#[test]
fn failed_cancelled_or_mismatched_policy_reads_cannot_open_a_default_editor() {
    for result in [
        Err("lookup failed".into()),
        Ok(DriveReply::Done("unexpected response".into())),
        Ok(policy_reply("different-folder")),
    ] {
        let mut drives = Drives::default();
        drives.send(policy_request("selected"));
        drives.accept_reply(drives.dialog_generation, policy_request("selected"), result);
        assert!(drives.dialog.is_none());
        assert!(drives.notice.as_ref().unwrap().1);
    }
    let mut drives = Drives::default();
    drives.send(policy_request("cancelled"));
    drives.dialog = None;
    drives.accept_reply(
        drives.dialog_generation,
        policy_request("cancelled"),
        Ok(DriveReply::Rule(None)),
    );
    assert!(drives.dialog.is_none());
    assert!(drives.notice.is_none());
}

fn saved_catalog() -> Catalog {
    Catalog {
        limits: None,
        id: "saved".into(),
        drive: "portable".into(),
        evidence: "observed".into(),
        label: "Card".into(),
        captured: 123,
        entries: 9,
        complete: true,
        coverage: "Complete".into(),
        details: None,
        mount: None,
        redacted: None,
        redaction_generation: 0,
        pending_redactions: 0,
        redaction_error: None,
        root_excluded: false,
    }
}

#[test]
fn catalog_descriptions_disclose_original_capture_pending_cleanup_and_explicit_redaction() {
    let mut catalog = saved_catalog();
    assert!(catalog_description(&catalog).starts_with("Captured "));
    assert!(!catalog_description(&catalog).contains("Redacted"));
    catalog.pending_redactions = 1;
    catalog.redaction_error = Some("Free space is needed".into());
    let pending = catalog_description(&catalog);
    assert!(pending.contains("Metadata cleanup pending"));
    assert!(!pending.contains("Unmount this catalog's existing view"));
    assert!(pending.contains("Cleanup will retry: Free space is needed"));
    catalog.mount = Some("/fixture/catalog".into());
    assert!(catalog_description(&catalog).contains("Unmount this catalog's existing view"));
    catalog.redacted = Some(456);
    assert!(catalog_description(&catalog).contains("\nRedacted "));
    assert_eq!(catalog.captured, 123);
    assert_eq!(recorded_time(u64::MAX), "unknown time");
}

#[test]
fn an_open_catalog_menu_survives_removing_a_transient_status_widget() {
    let temp = tempfile::tempdir().unwrap();
    let mut manager = FileManager::new(temp.path().into());
    manager.drives.status.catalogs.push(saved_catalog());
    let ctx = egui::Context::default();
    let mut render = |extra: bool, events: Vec<egui::Event>| {
        let mut point = egui::Pos2::ZERO;
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 400.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        if extra {
                            ui.label("Transient storage status");
                        }
                        point = ui.next_widget_position() + egui::vec2(10.0, 8.0);
                        manager.catalog_mount_ui(
                            ui,
                            0,
                            crate::ui_appearance::WorkbenchColors::from_palette(
                                crate::ui_appearance::palette_for_ui(ui),
                            ),
                        );
                    });
                });
            },
        );
        (output, point)
    };
    let (_, point) = render(true, Vec::new());
    render(
        true,
        vec![
            egui::Event::PointerMoved(point),
            egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let has_menu = |output: &egui::FullOutput| {
        output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains("Mount saved catalog")))
    };
    assert!(
        has_menu(&render(true, Vec::new()).0),
        "the catalog menu must first open"
    );
    assert!(
        has_menu(&render(false, Vec::new()).0),
        "a status update must not discard the open catalog menu"
    );
}

#[test]
fn lost_admission_reply_retries_the_identical_request_identity_and_parameters() {
    let mut attempts = Vec::new();
    let result = ipc_with(
        DriveRequest::CopyToRam {
            drive: "owned-retry".into(),
        },
        |request| {
            let IpcRequest::SubmitDrive { request_id, .. } = request else {
                panic!("mutation needs an identity")
            };
            attempts.push(serde_json::to_vec(request).unwrap());
            if attempts.len() == 1 {
                Err("owned lost reply".into())
            } else {
                Ok(IpcResponse::Drives(DriveReply::Accepted(
                    request_id.to_string(),
                )))
            }
        },
    )
    .unwrap();
    assert!(matches!(result, DriveReply::Accepted(_)));
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0], attempts[1]);
}

#[test]
fn server_rejections_and_read_only_transport_failures_do_not_repeat_operations() {
    let mut attempts = 0;
    let rejected = ipc_with(
        DriveRequest::CopyToRam {
            drive: "owned-rejection".into(),
        },
        |_| {
            attempts += 1;
            Ok(IpcResponse::Error {
                error: "owned server rejection".into(),
            })
        },
    )
    .unwrap_err();
    assert_eq!(attempts, 1);
    assert_eq!(rejected, "owned server rejection");
    let failed = ipc_with(DriveRequest::Status { offset: 0 }, |request| {
        assert!(matches!(
            request,
            IpcRequest::Drives(DriveRequest::Status { .. })
        ));
        attempts += 1;
        Err("owned status failure".into())
    })
    .unwrap_err();
    assert_eq!(attempts, 2);
    assert_eq!(failed, "owned status failure");
}

fn preview(name: &str) -> BackupPreview {
    BackupPreview {
        token: name.into(),
        drive: Drive {
            id: name.into(),
            label: name.into(),
            device: format!("/dev/owned-ui-{name}").into(),
            mount: Some(format!("/owned-ui/{name}").into()),
            part_uuid: Some(name.into()),
            filesystem_uuid: None,
            filesystem: "vfat".into(),
            capacity: 1_000_000,
            drive_capacity: 1_000_000,
            disk_sequence: Some(1),
            partition_layout: None,
            removable: true,
            read_only: false,
            block_read_only: None,
            evidence: name.into(),
            ambiguous: false,
        },
        kind: BackupKind::Image,
        destination: format!("/owned-ui/backups/{name}").into(),
        space: BackupSpace {
            available_bytes: 100_000_000,
            full_image_bytes: Some(68_108_864),
            btrfs: false,
            file_estimate: None,
        },
    }
}
fn request(name: &str) -> DriveRequest {
    DriveRequest::PreviewBackup {
        drive: name.into(),
        kind: BackupKind::Image,
        destination: Some(preview(name).destination),
    }
}

#[test]
fn an_old_preview_and_its_failure_cannot_replace_a_newer_drive_selection() {
    let mut drives = Drives::default();
    let old = request("old");
    drives.send(old.clone());
    let old_generation = drives.dialog_generation;
    drives.dialog = None;
    let current = request("current");
    drives.send(current.clone());
    let generation = drives.dialog_generation;
    drives.accept_reply(old_generation, old.clone(), Err("late old failure".into()));
    assert!(drives.notice.is_none());
    assert!(
        matches!(drives.dialog, Some(Dialog::BackupLoading { generation: active }) if active == generation)
    );
    drives.accept_reply(
        old_generation,
        old,
        Ok(DriveReply::BackupPreview(Box::new(preview("old")))),
    );
    assert!(
        matches!(drives.dialog, Some(Dialog::BackupLoading { generation: active }) if active == generation)
    );
    assert!(drives.queue.iter().any(|(_, request)| matches!(request, DriveRequest::DiscardBackupReview { token } if token == "old")));
    drives.accept_reply(
        generation,
        current,
        Ok(DriveReply::BackupPreview(Box::new(preview("current")))),
    );
    let Some(Dialog::BackupReview { preview, .. }) = drives.dialog else {
        panic!("current review must open");
    };
    assert_eq!(preview.drive.id, "current");
    assert_eq!(
        preview.destination,
        PathBuf::from("/owned-ui/backups/current")
    );
}

#[test]
fn cancelling_while_a_preview_is_pending_retires_its_late_reply_without_a_notice() {
    let mut drives = Drives::default();
    let request = request("cancelled");
    drives.send(request.clone());
    let generation = drives.dialog_generation;
    drives.dialog = None;
    drives.accept_reply(
        generation,
        request.clone(),
        Err("late cancelled failure".into()),
    );
    assert!(drives.notice.is_none());
    drives.accept_reply(
        generation,
        request,
        Ok(DriveReply::BackupPreview(Box::new(preview("cancelled")))),
    );
    assert!(drives.dialog.is_none());
    assert!(drives.queue.iter().any(|(_, request)| matches!(request, DriveRequest::DiscardBackupReview { token } if token == "cancelled")));
    drives.accept_reply(
        generation,
        DriveRequest::DiscardBackupReview {
            token: "cancelled".into(),
        },
        Ok(DriveReply::Done("review released".into())),
    );
    assert!(drives.notice.is_none());
}

#[test]
fn a_current_preview_failure_closes_only_its_loading_dialog_and_reports_the_error() {
    let mut drives = Drives::default();
    let request = request("current");
    drives.send(request.clone());
    drives.accept_reply(
        drives.dialog_generation,
        request,
        Err("destination unavailable".into()),
    );
    assert!(drives.dialog.is_none());
    assert_eq!(
        drives.notice,
        Some(("destination unavailable".into(), true))
    );
}

#[test]
fn drive_index_policy_snapshots_track_replacement_failure_and_removal() {
    use crate::file_manager::tests::{with_drive_policy, write_drive_policy};
    with_drive_policy(|root| {
        let absent = index_policy().unwrap();
        assert!(absent.excluded.is_empty());
        assert!(Arc::ptr_eq(&absent, &index_policy().unwrap()));
        write_drive_policy(vec![]);
        assert!(Arc::ptr_eq(&absent, &index_policy().unwrap()));
        let excluded = root.join("excluded");
        std::fs::write(root.join("allowed"), b"ordinary policy fixture").unwrap();
        write_drive_policy(vec![excluded.clone()]);
        let policy = index_policy().unwrap();
        let revision = IndexPolicyRevision::observe().unwrap();
        assert!(revision.is_current());
        assert!(!Arc::ptr_eq(&absent, &policy));
        assert!(Arc::ptr_eq(&policy, &index_policy().unwrap()));
        // The worker did not read the intermediate policy. An equivalent
        // final publication still invalidates work on the old file revision.
        write_drive_policy(vec![]);
        write_drive_policy(vec![excluded.clone(), excluded.clone()]);
        assert!(
            Arc::ptr_eq(&policy, &index_policy().unwrap()),
            "Equivalent republished rules must not reset a live view"
        );
        assert!(!revision.is_current());
        assert!(index_excluded(&excluded.join("file")));
        assert!(!index_excluded(&root.join("allowed")));
        let mut drives = Drives::default();
        drives.accept_policy(Some(policy.clone()));
        assert!(drives.index_exclusion(&excluded.join("file")).is_some());
        assert!(drives.index_exclusion(&root.join("allowed")).is_none());
        assert!(std::mem::take(&mut drives.policy_changed));
        drives.accept_policy(Some(policy));
        assert!(!drives.policy_changed);
        let registry = root.join("state/index-policy.json");
        std::fs::write(&registry, b"invalid policy").unwrap();
        assert!(index_policy().is_none());
        assert!(index_excluded(&root.join("allowed")));
        drives.accept_policy(index_policy());
        assert_eq!(
            drives.index_exclusion(&root.join("allowed")),
            Some("Drive indexing policy is unavailable")
        );
        assert!(std::mem::take(&mut drives.policy_changed));
        drives.accept_policy(index_policy());
        assert!(!drives.policy_changed);
        std::fs::remove_file(registry).unwrap();
        drives.accept_policy(index_policy());
        assert!(std::mem::take(&mut drives.policy_changed));
        assert!(!index_excluded(&excluded));
        let external = root.join("aliased-policy.json");
        std::fs::write(&external, br#"{"excluded":[]}"#).unwrap();
        std::os::unix::fs::symlink(&external, root.join("state/index-policy.json")).unwrap();
        assert!(
            index_policy().is_none(),
            "A policy alias must not bypass registry identity changes"
        );
        // Immutable observations cannot silently acquire the replacement's rules.
        assert!(absent.excluded.is_empty());
    });
}

#[test]
fn a_policy_poll_is_accepted_even_when_drive_status_ipc_fails() {
    let mut drives = Drives {
        last_poll: Instant::now(),
        ..Default::default()
    };
    let policy = Arc::new(IndexPolicy {
        excluded: vec!["/owned/excluded".into()],
        ..Default::default()
    });
    let returned = policy.clone();
    drives.poll = Some(Task::start(&IO, Duration::from_secs(2), move |_| {
        StatusPoll {
            reply: Err("owned IPC failure".into()),
            policy: Some(returned),
        }
    }));
    let deadline = Instant::now() + Duration::from_secs(3);
    while drives.poll.is_some() {
        drives.tick();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(drives.policy_changed);
    assert!(Arc::ptr_eq(drives.policy.as_ref().unwrap(), &policy));
    assert_eq!(drives.error.as_deref(), Some("owned IPC failure"));
}

#[test]
fn an_observed_policy_change_retires_background_views_without_dropping_shelf_items() {
    let root = tempfile::tempdir().unwrap();
    let mut manager = FileManager::new(root.path().into());
    let directory = super::super::filesystem::read_directory(
        root.path(),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    manager.pending = None;
    manager.commit(directory.clone(), Navigation::New);
    let question = clip_search::query::Query::parse(":q:\"Is this a fixture?\"").unwrap();
    manager
        .search
        .answers
        .submit(&directory, &[], question.clone())
        .unwrap();
    // This test injects a completed observation; it must not start a real IPC poll.
    manager.drives.last_poll = Instant::now();
    let path = root.path().join("photo.png");
    manager.similarity_canvas.insert_hash(
        path,
        super::super::gallery::similarity::embedding::FeatureVector::DHash(42),
        1,
    );
    manager.shelf.add(
        super::super::content::Payload::Files {
            paths: vec![root.path().into()],
            cut: false,
        },
        "kept folder".into(),
    );
    manager.constellation.current_indexed_folder = Some(root.path().into());
    let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (_sender, receiver) = std::sync::mpsc::channel();
    manager.constellation.active_job = Some(super::super::constellation::IndexingJob {
        folder: root.path().into(),
        cancelled: cancelled.clone(),
        receiver,
    });
    manager.drives.accept_policy(Some(Arc::new(IndexPolicy {
        excluded: vec![root.path().into()],
        ..Default::default()
    })));
    manager.tick_drives();
    assert!(manager.similarity_canvas.hashes.is_empty());
    assert_eq!(manager.search.answers.count(), 1);
    let error = manager
        .search
        .answers
        .submit(&directory, &[], question)
        .unwrap_err();
    assert!(error.contains("excludes this folder from indexing"));
    assert!(cancelled.load(std::sync::atomic::Ordering::Relaxed));
    assert!(manager.constellation.active_job.is_none());
    assert_eq!(
        manager.constellation.current_indexed_folder.as_deref(),
        Some(root.path())
    );
    assert_eq!(manager.shelf.len(), 1);
    assert_eq!(manager.path(), root.path());
    // The same observation is consumed once, not on every UI frame.
    manager.similarity_canvas.insert_hash(
        root.path().join("marker"),
        super::super::gallery::similarity::embedding::FeatureVector::DHash(1),
        1,
    );
    manager.tick_drives();
    assert_eq!(manager.similarity_canvas.hashes.len(), 1);
}

#[test]
fn an_initial_empty_policy_keeps_existing_views_but_an_unreadable_policy_retires_them() {
    let mut drives = Drives::default();
    drives.accept_policy(Some(Arc::new(IndexPolicy::default())));
    assert!(!drives.policy_changed);
    drives.accept_policy(None);
    assert!(std::mem::take(&mut drives.policy_changed));
    let mut unavailable = Drives::default();
    unavailable.accept_policy(None);
    assert!(unavailable.policy_changed);
}

#[test]
fn legacy_policy_review_notifies_once_and_submits_the_reviewed_record_in_both_themes() {
    use egui_kittest::kittest::Queryable;
    use std::os::unix::ffi::OsStringExt;
    let rule = DriveRule {
        id: "owned-legacy-policy".into(),
        drive: "device:/dev/previous-card".into(),
        relative: std::ffi::OsString::from_vec(vec![0xff; 255]).into(),
        catalog: false,
        index: false,
    };
    let status = DriveStatus {
        policy_review: Some(rule.clone()),
        index_policy_error: Some("Saved drive exclusion needs review".into()),
        ..Default::default()
    };
    let mut drives = Drives::default();
    drives.accept_status(status.clone());
    assert!(drives.notice.take().unwrap().0.contains("needs review"));
    for number in 0..2050 {
        drives.seen.insert(format!("expired-{number}"));
    }
    drives.accept_status(status.clone());
    drives.accept_status(status.clone());
    assert!(drives.notice.is_none());
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        for width in [420.0, 700.0] {
            let mut drives = Drives {
                status: status.clone(),
                ..Default::default()
            };
            drives.open_details();
            let mut harness = jobs_dialog(drives, width, theme);
            harness.run();
            harness.get_by_label("Saved exclusion needs a drive identity");
            harness.get_by_label_contains("device:/dev/previous-card");
            let action = harness.get_by_label("Remove obsolete rule");
            assert!(action.rect().max.x <= width + 1.0);
            action.click();
            harness.run();
            let requests = &harness.state().queue;
            assert_eq!(requests.len(), 1);
            assert!(
                matches!(&requests[0].1, DriveRequest::RemoveRule { rule: submitted } if submitted == &rule)
            );
            harness.state_mut().status.policy_review = None;
            harness.state_mut().status.index_policy_error = None;
            harness.run();
            harness.get_by_label("Measure local metadata");
            assert!(harness.query_by_label("Remove obsolete rule").is_none());
        }
    }
}

fn jobs_dialog(
    drives: Drives,
    width: f32,
    theme: egui::Theme,
) -> egui_kittest::Harness<'static, Drives> {
    egui_kittest::Harness::builder()
        .with_size([width, 620.0])
        .with_theme(theme)
        .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
        .build_ui_state(
            |ui, drives| {
                drives.windows(
                    ui.ctx(),
                    std::path::Path::new("/owned-fixture"),
                    crate::ui_appearance::palette_for_ui(ui),
                )
            },
            drives,
        )
}

#[test]
fn older_jobs_keep_their_own_actions_and_never_replace_live_status() {
    use egui_kittest::kittest::Queryable;
    let mut drives = Drives::default();
    drives.status.next_offset = Some(100);
    let older = DriveStatus {
        conflicts: vec![DriveConflict {
            id: "old".into(),
            pair: "pair".into(),
            path: "history.txt".into(),
            portable: "portable".into(),
            local: "local".into(),
            message: "preserved".into(),
            complete: true,
            resolved: false,
        }],
        recovery: vec![DriveRecovery {
            id: "version".into(),
            drive: "drive".into(),
            cause: RecoveryCause::Unavailable,
            artifact: "prepared".into(),
            message: "missing destination".into(),
        }],
        ..Default::default()
    };
    drives.dialog = Some(Dialog::Details(DetailsPage {
        offsets: vec![100],
        result: Some(Ok(Box::new(older))),
        refresh_at: Some(Instant::now() + Duration::from_secs(60)),
        pending: None,
    }));
    let mut harness = jobs_dialog(drives, 640.0, egui::Theme::Dark);
    harness.run();
    harness.get_by_label("Page 2");
    harness.get_by_label("Prepared backup needs recovery");
    let acknowledge = "Acknowledge; keep variants";
    let point = harness.get_by_label(acknowledge).rect().center();
    harness.hover_at(point);
    harness.run();
    harness.drag_at(point);
    harness.step();
    let Some(Dialog::Details(page)) = &mut harness.state_mut().dialog else {
        panic!()
    };
    page.result.as_mut().unwrap().as_mut().unwrap().conflicts[0].id = "replacement".into();
    harness.step();
    harness.drop_at(point);
    harness.run();
    assert!(harness.state().queue.is_empty());
    harness.get_by_label(acknowledge).click();
    harness.run();
    assert!(
        matches!(&harness.state().queue[0].1, DriveRequest::Resolve { conflict } if conflict == "replacement")
    );
    harness.get_by_label("Previous page").click();
    harness.run();
    harness.get_by_label("Page 1");
    assert!(harness.query_by_label(acknowledge).is_none());
    assert!(harness.state().status.conflicts.is_empty());
    assert!(harness.state().notice.is_none());
}

#[test]
fn a_policy_review_refresh_cannot_redirect_an_in_progress_removal_click() {
    use egui_kittest::kittest::Queryable;
    let original = DriveRule {
        id: "owned-policy-a".into(),
        drive: "device:/dev/previous".into(),
        relative: "folder-a".into(),
        catalog: false,
        index: false,
    };
    let mut replacement = original.clone();
    replacement.id = "owned-policy-b".into();
    replacement.relative = "folder-b".into();
    let mut drives = Drives {
        status: DriveStatus {
            policy_review: Some(original),
            ..Default::default()
        },
        ..Default::default()
    };
    drives.open_details();
    let mut harness = jobs_dialog(drives, 640.0, egui::Theme::Dark);
    harness.run();
    let point = harness.get_by_label("Remove obsolete rule").rect().center();
    harness.hover_at(point);
    harness.run();
    harness.drag_at(point);
    harness.step();
    harness.state_mut().status.policy_review = Some(replacement.clone());
    harness.step();
    harness.get_by_label_contains("folder-b");
    harness.drop_at(point);
    harness.run();
    assert!(
        harness.state().queue.is_empty(),
        "A click started on the old rule removed its replacement"
    );
    harness.get_by_label("Remove obsolete rule").click();
    harness.run();
    assert!(
        matches!(&harness.state().queue[0].1, DriveRequest::RemoveRule { rule } if rule == &replacement)
    );
}

#[test]
fn eject_uses_daemon_even_when_no_pair_is_on_this_page() {
    let mut manager = FileManager::default();
    let drive = preview("portable").drive;
    let mut entry = MountEntry::from(&drive);
    assert!(!manager.eject_managed_drive(&entry));
    manager.drives.status.drives.push(drive);
    manager.drives.status.next_offset = Some(100);
    assert!(manager.eject_managed_drive(&entry));
    assert!(
        matches!(manager.drives.queue.pop_front(), Some((_, DriveRequest::Eject { drive })) if drive == "portable")
    );
    entry.mount_point = Some("/other".into());
    assert!(manager.eject_managed_drive(&entry));
    assert!(manager.drives.queue.is_empty());
    assert!(matches!(manager.drives.notice, Some((_, true))));
}

#[test]
fn folder_policy_uses_innermost_partition() {
    let mut manager = FileManager::default();
    let mut parent = preview("parent").drive;
    parent.mount = Some("/owned-ui".into());
    manager.drives.status.drives = vec![parent, preview("nested").drive];
    manager.open_folder_drive_policy(std::path::Path::new("/owned-ui/nested/photos"));
    assert!(
        matches!(manager.drives.queue.pop_front(), Some((_, DriveRequest::GetRule { drive, relative }))
        if drive == "nested" && relative == std::path::Path::new("photos"))
    );
}

#[test]
fn drive_rows_deduplicate_and_expire_without_mutating_the_scanner() {
    let mut manager = FileManager::default();
    let mut status = DriveStatus {
        drives: vec![preview("one").drive, preview("two").drive],
        catalogs: vec![saved_catalog(), saved_catalog()],
        ..Default::default()
    };
    let mounts = &mut manager.mounts;
    let scanned = MountEntry::from(&status.drives[0]);
    mounts.entries.push(scanned.clone());
    mounts.refresh_drive_rows(&status, true);
    assert_eq!(mounts.row_count(), 3);
    status.drives.clear();
    status.catalogs.clear();
    mounts.refresh_drive_rows(&status, true);
    assert_eq!(mounts.row_count(), 1);
    assert_eq!(mounts.entries, [scanned]);
}

#[test]
fn closing_waits_for_submission_but_not_for_the_daemon_job() {
    let mut drives = Drives::default();
    drives.send(DriveRequest::GetRule {
        drive: "demo".into(),
        relative: PathBuf::new(),
    });
    assert!(!drives.submitting());
    drives.send(DriveRequest::Eject {
        drive: "demo".into(),
    });
    assert!(drives.submitting());
    let (tx, rx) = std::sync::mpsc::channel();
    drives.queue.pop_front();
    let (generation, request) = drives.queue.pop_front().unwrap();
    drives.request = Some(PendingRequest {
        generation,
        request,
        task: AcceptedWrite::controlled(rx),
    });
    assert!(drives.submitting());
    tx.send(Ok(Ok(DriveReply::Accepted("operation".into()))))
        .unwrap();
    drives.tick_requests();
    assert!(!drives.submitting());
    assert!(drives.notice.is_none());
}
