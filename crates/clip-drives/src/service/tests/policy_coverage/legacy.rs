//! Unidentified saved owners cannot follow a recycled device-node address.
use super::*;

fn legacy_policy_fixture(catalog: bool, index: bool) -> (TestDrives, Drive, Store, DriveRule) {
    let (fixture, drive, db) = policy_fixture();
    let owner = format!("device:{}", drive.device.display());
    let relative = PathBuf::from("private");
    let legacy = DriveRule {
        id: rule_id(&owner, &relative),
        drive: owner,
        relative,
        catalog,
        index,
    };
    db.put("rule", &legacy.id, &legacy).unwrap();
    (fixture, drive, db, legacy)
}

#[test]
fn policy_creation_requires_a_persistent_media_identity_before_acceptance() {
    let (fixture, drive, db) = policy_fixture();
    let id = format!("device:{}", drive.device.display());
    {
        let mut drives = fixture.drives.lock().unwrap();
        drives[0].id = id.clone();
        drives[0].part_uuid = None;
        drives[0].filesystem_uuid = None;
    }
    let service = fixture.start_authority(None, fixture.image_authority());
    for selector in [id.clone(), drive.device.to_str().unwrap().to_owned()] {
        let error = service
            .request(DriveRequest::Rule {
                drive: selector,
                relative: "private".into(),
                catalog: false,
                index: false,
            })
            .unwrap_err();
        assert!(
            error.to_string().contains("persistent media identity"),
            "{error}"
        );
    }
    assert!(db.list::<DriveRule>("rule", 0, 100).unwrap().is_empty());
    assert!(status(&service).operations.is_empty());
    fixture.drives.lock().unwrap().clear();
    assert!(
        service
            .request(DriveRequest::Rule {
                drive: id,
                relative: "private".into(),
                catalog: false,
                index: false,
            })
            .is_err()
    );
    service.shutdown().unwrap();
}

#[test]
fn legacy_exclusions_require_review_without_rebinding_and_removal_releases_each_policy() {
    let (fixture, drive, db) = policy_fixture();
    let mut legacy = Vec::new();
    for (owner, catalog, index) in [
        (format!("device:{}", drive.device.display()), true, false),
        (drive.device.to_str().unwrap().to_owned(), true, false),
        ("device:/dev/old-catalog-only".into(), false, true),
    ] {
        let relative = PathBuf::from(OsString::from_vec(b"private_\xff".to_vec()));
        let rule = DriveRule {
            id: rule_id(&owner, &relative),
            drive: owner,
            relative,
            catalog,
            index,
        };
        db.put("rule", &rule.id, &rule).unwrap();
        legacy.push(rule);
    }
    // The recovery control must work even when ordinary status omits the rule.
    let transaction = db.0.unchecked_transaction().unwrap();
    seed_allowed_rules(&db, &drive.id, 1025);
    transaction.commit().unwrap();
    let service = fixture.start_authority(None, fixture.image_authority());
    let observed = wait_status(&service, |status| {
        status.policy_review.is_some() && status.index_policy_error.is_some()
    });
    assert!(
        observed
            .rules
            .iter()
            .all(|rule| !rule.needs_identity_review())
    );
    assert!(
        published_policy(&service)
            .excluded
            .contains(&PathBuf::from("/"))
    );
    assert!(matches!(
        service
            .request(DriveRequest::GetRule {
                drive: drive.id.clone(),
                relative: legacy[0].relative.clone()
            })
            .unwrap(),
        DriveReply::Rule(None)
    ));
    failed(
        &service,
        DriveRequest::Catalog {
            drive: drive.id.clone(),
        },
        "device-path identity",
    );
    service.shutdown().unwrap();

    // Reusing the old node for another UUID does not adopt any legacy rule.
    {
        let mut drives = fixture.drives.lock().unwrap();
        drives[0].id = "part:replacement-policy-media".into();
        drives[0].part_uuid = Some("replacement-policy-media".into());
        drives[0].evidence = "replacement partition".into();
    }
    let service = fixture.start_authority(None, fixture.image_authority());
    wait_status(&service, |status| status.index_policy_error.is_some());
    for rule in &legacy {
        assert_eq!(
            db.get::<DriveRule>("rule", &rule.id).unwrap().as_ref(),
            Some(rule)
        );
    }
    let first = status(&service).policy_review.unwrap();
    let request = DriveRequest::RemoveRule {
        rule: first.clone(),
    };
    let replay = uuid::Uuid::new_v4();
    let DriveReply::Accepted(operation) = service.submit(replay, request.clone()).unwrap() else {
        panic!("Removal was not retained");
    };
    let completed = wait_operation(&service, &operation, |operation| {
        operation.finished.is_some()
    });
    assert_eq!(completed.state, "complete", "{}", completed.message);
    assert!(
        completed
            .message
            .contains("Indexing policy was not refreshed")
    );
    assert!(db.get::<DriveRule>("rule", &first.id).unwrap().is_none());
    loop {
        let current = status(&service);
        let Some(rule) = current.policy_review else {
            break;
        };
        if rule.index {
            assert!(current.index_policy_error.is_none());
            assert!(
                !published_policy(&service)
                    .excluded
                    .contains(&PathBuf::from("/"))
            );
        }
        finish(&service, DriveRequest::RemoveRule { rule });
    }
    wait_status(&service, |status| status.index_policy_error.is_none());
    assert!(
        !published_policy(&service)
            .excluded
            .contains(&PathBuf::from("/"))
    );
    finish(
        &service,
        DriveRequest::Catalog {
            drive: "part:replacement-policy-media".into(),
        },
    );
    service.shutdown().unwrap();
    let service = fixture.start_authority(None, fixture.image_authority());
    assert!(
        matches!(service.submit(replay, request).unwrap(), DriveReply::Accepted(id) if id == operation)
    );
    wait_status(&service, |status| {
        status.policy_review.is_none() && status.index_policy_error.is_none()
    });
    assert_eq!(db.list::<DriveRule>("rule", 0, 1000).unwrap().len(), 1000);
    service.shutdown().unwrap();
}

#[test]
fn removing_a_reviewed_rule_refuses_a_changed_saved_record() {
    let (fixture, drive, db) = policy_fixture();
    let service = fixture.start_authority(None, fixture.image_authority());
    finish(
        &service,
        DriveRequest::Rule {
            drive: drive.id.clone(),
            relative: "private".into(),
            catalog: false,
            index: false,
        },
    );
    let id = rule_id(&drive.id, Path::new("private"));
    let reviewed: DriveRule = db.get("rule", &id).unwrap().unwrap();
    finish(
        &service,
        DriveRequest::Rule {
            drive: drive.id,
            relative: "private".into(),
            catalog: true,
            index: true,
        },
    );
    failed(
        &service,
        DriveRequest::RemoveRule { rule: reviewed },
        "Saved policy changed",
    );
    let retained: DriveRule = db.get("rule", &id).unwrap().unwrap();
    assert!(retained.catalog && retained.index);
    service.shutdown().unwrap();
}

#[test]
fn setting_a_replacement_before_removal_preserves_the_exclusion_without_an_indexing_gap() {
    let (fixture, drive, db, legacy) = legacy_policy_fixture(false, false);
    let relative = legacy.relative.clone();
    let source = drive.mount.as_ref().unwrap();
    fs::create_dir(source.join(&relative)).unwrap();
    fs::write(source.join("private/kept"), b"keep source bytes").unwrap();
    let service = fixture.start_authority(None, fixture.image_authority());
    wait_status(&service, |status| status.policy_review.is_some());
    failed(
        &service,
        DriveRequest::Rule {
            drive: drive.id.clone(),
            relative: relative.clone(),
            catalog: false,
            index: false,
        },
        "Catalog exclusion saved",
    );
    let replacement: DriveRule = db
        .get("rule", &rule_id(&drive.id, &relative))
        .unwrap()
        .unwrap();
    assert!(!replacement.catalog && !replacement.index);
    assert!(
        published_policy(&service)
            .excluded
            .contains(&PathBuf::from("/"))
    );
    finish(&service, DriveRequest::RemoveRule { rule: legacy });
    let published = published_policy(&service);
    assert!(!published.excluded.contains(&PathBuf::from("/")));
    assert!(published.excluded.contains(&source.join(&relative)));
    finish(&service, DriveRequest::Catalog { drive: drive.id });
    let catalog = status(&service).catalogs.into_iter().next().unwrap();
    let captured = Store::existing(
        &fixture
            .temp
            .path()
            .join("state/catalogs")
            .join(format!("{}.sqlite", catalog.id)),
        true,
    )
    .unwrap();
    assert_eq!(
        crate::scan::entry(&captured, "catalog", &relative)
            .unwrap()
            .unwrap()
            .kind,
        "excluded"
    );
    assert!(
        crate::scan::entry(&captured, "catalog", Path::new("private/kept"))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        fs::read(source.join("private/kept")).unwrap(),
        b"keep source bytes"
    );
    service.shutdown().unwrap();
}

#[test]
fn publication_install_failure_reports_the_removed_rule_and_recovers_without_a_stale_review() {
    let (fixture, drive, db, legacy) = legacy_policy_fixture(true, false);
    let service = fixture.start_authority(None, fixture.image_authority());
    wait_status(&service, |status| status.index_policy_error.is_some());
    let path = fixture.temp.path().join("state/index-policy.json");
    let retained = fixture.temp.path().join("retained-policy.json");
    fs::rename(&path, &retained).unwrap();
    fs::create_dir(&path).unwrap();
    failed(
        &service,
        DriveRequest::RemoveRule {
            rule: legacy.clone(),
        },
        "Saved policy removed",
    );
    assert!(db.get::<DriveRule>("rule", &legacy.id).unwrap().is_none());
    let current = status(&service);
    assert!(current.policy_review.is_none());
    assert!(current.index_policy_error.is_some());
    fs::remove_dir(&path).unwrap();
    fs::rename(&retained, &path).unwrap();
    finish(
        &service,
        DriveRequest::Rule {
            drive: drive.id,
            relative: "public".into(),
            catalog: true,
            index: true,
        },
    );
    let current = status(&service);
    assert!(current.policy_review.is_none());
    assert!(current.index_policy_error.is_none());
    service.shutdown().unwrap();
}

#[test]
fn reviewing_legacy_optional_exclusions_does_not_block_explicit_backup_or_sync() {
    let (fixture, drive, _, _) = legacy_policy_fixture(false, false);
    let source = drive.mount.as_ref().unwrap();
    fs::create_dir(source.join("private")).unwrap();
    fs::write(
        source.join("private/kept"),
        b"full backup and sync include this",
    )
    .unwrap();
    let service = fixture.start_authority(None, fixture.image_authority());
    wait_status(&service, |status| status.index_policy_error.is_some());
    let local = fixture.temp.path().join("explicit-local");
    finish(
        &service,
        DriveRequest::Pair {
            drive: drive.id.clone(),
            relative: "private".into(),
            local: local.clone(),
        },
    );
    assert_eq!(
        fs::read(local.join("kept")).unwrap(),
        b"full backup and sync include this"
    );
    finish(
        &service,
        DriveRequest::Backup {
            drive: drive.id,
            kind: BackupKind::Files,
            restore_mounted: false,
        },
    );
    let saved = status(&service).backups.into_iter().next().unwrap();
    assert_eq!(
        fs::read(saved.path.join("private/kept")).unwrap(),
        b"full backup and sync include this"
    );
    assert!(status(&service).policy_review.is_some());
    assert!(
        published_policy(&service)
            .excluded
            .contains(&PathBuf::from("/"))
    );
    service.shutdown().unwrap();
}
