//! Replay confirmed effects without reading their media or counting them twice.
use super::*;
use serde::de::DeserializeOwned;

pub(super) fn publish(
    db: &Store,
    kind: &str,
    id: &str,
    record: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let transaction = db.0.unchecked_transaction()?;
    // Claim before reading any counters. A publication error rolls back both
    // the claim and the effect, and another replay can find the same record.
    if db.0.execute(
        "DELETE FROM entities WHERE kind=?1 AND id=?2",
        params![kind, id],
    )? == 1
    {
        record()?;
    }
    transaction.commit()?;
    Ok(())
}

pub(super) fn replay<T: DeserializeOwned>(
    db: &Store,
    kind: &str,
    max_bytes: u64,
    mut publish: impl FnMut(T, &str) -> Result<()>,
) -> Result<()> {
    let mut after = String::new();
    loop {
        let ids = db.ids(kind, &after, 128)?;
        let Some(last) = ids.last() else {
            return Ok(());
        };
        for id in &ids {
            if let Some(receipt) = db.get_bounded::<T>(kind, id, max_bytes)? {
                publish(receipt, id)?;
            }
        }
        after.clone_from(last);
    }
}
