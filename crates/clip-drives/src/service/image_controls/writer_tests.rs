use super::*;
use std::sync::mpsc;

fn behind_another_writer(path: &Path, update: impl FnOnce(&Store) -> Result<()> + Send) {
    let other = Store::existing(path, false).unwrap();
    let mut worker_db = Store::existing(path, false).unwrap();
    let writer = Transaction::new_unchecked(&other.0, TransactionBehavior::Immediate).unwrap();
    other.put("fixture", "unrelated", &true).unwrap();
    let (waiting, observed) = mpsc::channel();
    let (committed, proceed) = mpsc::channel();
    worker_db
        .0
        .busy_handler(Some(move |attempt| {
            attempt == 0
                && waiting.send(()).is_ok()
                && proceed.recv_timeout(Duration::from_secs(5)).is_ok()
        }))
        .unwrap();
    std::thread::scope(|scope| {
        let worker = scope.spawn(move || update(&worker_db));
        let waited = observed.recv_timeout(Duration::from_secs(5));
        writer.commit().unwrap();
        let _ = committed.send(());
        let result = worker.join().unwrap();
        assert!(
            waited.is_ok(),
            "Checkpoint did not wait for the writer: {result:?}"
        );
        result.unwrap();
    });
}

#[test]
fn image_checkpoints_and_settlement_wait_for_an_unrelated_writer() {
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().join("drives.sqlite");
    let db = Store::open(&path).unwrap();
    db.put(
        "backup",
        "owned-image",
        &serde_json::json!({
            "id": "owned-image", "drive": "part:fixture", "evidence": "owned-fixture",
            "kind": "Image", "path": fixture.path().join("partition.img"),
            "created": 0, "incremental": false, "bytes_written": 0, "source_size": 0,
        }),
    )
    .unwrap();
    let mut intent = Intent::begin(&db, "owned-image", "mount-image", true).unwrap();
    intent.phase(&db, Phase::StartingLoop).unwrap();

    behind_another_writer(&path, |worker| intent.phase(worker, Phase::NoEffect));
    let checkpoint: Intent = db.get(KIND, &intent.backup).unwrap().unwrap();
    assert_eq!(checkpoint.phase, Phase::NoEffect);

    behind_another_writer(&path, |worker| {
        assert!(intent.settle(worker)?);
        Ok(())
    });
    assert!(db.get::<Intent>(KIND, &intent.backup).unwrap().is_none());
}
