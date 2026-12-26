//! Bounded registry pages shared by catalog capture and payload resolution.
use super::*;

const PAGE_SIZE: u32 = 128;

pub(super) struct BackupHistory<'a> {
    db: &'a Store,
    drive: &'a str,
    evidence: &'a str,
    through: Option<i64>,
}

impl<'a> BackupHistory<'a> {
    pub(super) fn new(db: &'a Store, drive: &'a str, evidence: &'a str) -> Self {
        Self {
            db,
            drive,
            evidence,
            through: Some(i64::MAX),
        }
    }

    /// An empty page can contain only unrelated or invalid records. Only None
    /// means exhaustion. Release the SQL cursor before callers touch storage.
    pub(super) fn next_page(&mut self) -> Result<Option<Vec<Backup>>> {
        let Some(through) = self.through else {
            return Ok(None);
        };
        let mut query = Self::query(self.db)?;
        let mut rows = query.query(params![through, PAGE_SIZE])?;
        let mut last = None;
        let mut count = 0;
        let mut page = Vec::new();
        while let Some(row) = rows.next()? {
            last = Some(row.get::<_, i64>(0)?);
            count += 1;
            let id: Option<String> = row.get(1)?;
            let json: Option<String> = row.get(2)?;
            if let Some(version) = self.decode(id.as_deref(), json.as_deref()) {
                page.push(version);
            }
        }
        self.through = if count == PAGE_SIZE {
            last.and_then(|last| last.checked_sub(1))
        } else {
            None
        };
        Ok(last.map(|_| page))
    }

    fn query(db: &Store) -> rusqlite::Result<rusqlite::CachedStatement<'_>> {
        let sql = |index| {
            format!(
                "SELECT rowid, CASE WHEN length(CAST(id AS BLOB))<=128 THEN id END,
                 CASE WHEN length(CAST(json AS BLOB))<=65536 THEN json END
                 FROM entities {index} WHERE kind='backup' AND rowid<=?1
                 ORDER BY rowid DESC LIMIT ?2"
            )
        };
        // The kind-only index carries rowid order. Legacy state without it can
        // walk the primary rowid range without sorting its entire history.
        db.0.prepare_cached(&sql("INDEXED BY entity_kind"))
            .or_else(|_| db.0.prepare_cached(&sql("NOT INDEXED")))
    }

    fn decode(&self, id: Option<&str>, json: Option<&str>) -> Option<Backup> {
        let version: Backup = serde_json::from_str(json?).ok()?;
        (id == Some(version.id.as_str())
            && version.drive == self.drive
            && version.evidence == self.evidence)
            .then_some(version)
    }
}
