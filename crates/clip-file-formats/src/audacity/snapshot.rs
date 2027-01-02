//! Read confined SQLite connections and own any on-disk snapshot until open.

use clip_timeline::{
    Session,
    audacity::{self, DOCUMENT_LIMIT, Index},
};
use little_clip_core::{
    config::user_cache_dir,
    file_source::{copy_checked, open_regular_file},
    kernel_interface::{PinnedContentDir, pin_content_directory},
    sqlite_snapshot,
};
use rusqlite::{Connection, OpenFlags, config::DbConfig};
use rustix::{
    fs::{StatVfsMountFlags, fstatvfs, ioctl_ficlone},
    process::geteuid,
};
use std::{
    fs::{self, File, OpenOptions, Permissions},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tempfile::{Builder, TempDir};
use url::Url;

use super::{Result, Revision, check, io_error, read_bytes};

const MEMORY_LIMIT: usize = 16 << 20;
const COPY_LIMIT: u64 = 8 << 30;
const FREE_MARGIN: u64 = 64 << 20;
const VALUE_LIMIT: i32 = (DOCUMENT_LIMIT + 4096) as i32;
const COPY_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy)]
pub(super) enum Purpose {
    Editor,
    Preview,
}

pub(super) struct Database {
    connection: Connection,
    indexing: Arc<AtomicBool>,
}

impl Database {
    fn prepare(mut connection: Connection, purpose: Purpose) -> Result<Self> {
        let indexing = configure(&mut connection, purpose).map_err(sql_error)?;
        require_primary_key(&connection, "project", "id")?;
        if matches!(purpose, Purpose::Editor) {
            require_primary_key(&connection, "sampleblocks", "blockid")?;
        }
        sqlite_snapshot::authorize_reads(&mut connection).map_err(sql_error)?;
        Ok(Self {
            connection,
            indexing,
        })
    }

    pub fn index(self, title: &str, cancel: &AtomicBool) -> Result<Index> {
        audacity::index(&audacity::saved(&self.connection, cancel)?, title, cancel)
    }

    pub fn load(self, title: &str, cancel: &AtomicBool) -> Result<Session> {
        let result = audacity::load(self.connection, title, cancel);
        // Lazy sample pages retain the connection. Their fixed row lookups
        // must not inherit a deadline from a previous indexing operation.
        self.indexing.store(false, Ordering::Relaxed);
        result
    }
}

/// Reading only main while Audacity has a committed transaction in its
/// WAL would silently open an older save. Never let the SQLite VFS touch a
/// live user's database, journal or shared memory. Stat the two exact
/// companion names without following links, bracketing snapshot acquisition.
pub(super) fn edit(
    source: &little_clip_core::file_source::FileSource,
    file: &File,
    revision: Revision,
    title: &str,
    cancel: &AtomicBool,
) -> Result<Session> {
    let parent = super::project_directory(source, file)?;
    let name = source
        .path()
        .file_name()
        .ok_or("Missing Audacity filename")?;
    check_journals(&parent, name)?;
    let database = open(file, revision, Purpose::Editor, cancel)?;
    check_journals(&parent, name)?;
    source.check_file(file)?;
    database.load(title, cancel)
}

fn check_journals(parent: &PinnedContentDir, filename: &std::ffi::OsStr) -> Result<()> {
    use rustix::{
        fs::{AtFlags, FileType, statat},
        io::Errno,
    };
    for suffix in ["-wal", "-journal"] {
        let mut name = filename.to_owned();
        name.push(suffix);
        match statat(parent, &name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => {}
            Ok(stat)
                if stat.st_size == 0
                    && FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile => {}
            Ok(_) => {
                return Err(format!(
                    "This project may have newer edits in its {suffix} file. Close the project in Audacity or save a clean copy there, then reopen it. Keep the project files together."
                ));
            }
            Err(e) => return Err(format!("Cannot check Audacity {suffix} file: {e}")),
        }
    }
    Ok(())
}

pub(super) fn open(
    file: &File,
    revision: Revision,
    purpose: Purpose,
    cancel: &AtomicBool,
) -> Result<Database> {
    if revision.length <= MEMORY_LIMIT as u64 {
        let bytes = read_bytes(file, revision.length, MEMORY_LIMIT, cancel)?;
        revision.verify(file)?;
        let connection = sqlite_snapshot::open(&bytes, VALUE_LIMIT).map_err(sql_error)?;
        return Database::prepare(connection, purpose);
    }
    let roots = scratch_roots();
    if let Some(snapshot) = clone_snapshot(file, revision, &roots, cancel)? {
        return Database::prepare(snapshot.open()?, purpose);
    }
    if matches!(purpose, Purpose::Preview) {
        return Err(
            "Large Audacity project needs isolated inspection or a same-filesystem snapshot".into(),
        );
    }
    let snapshot = copy_snapshot(file, revision, &roots, cancel)?;
    Database::prepare(snapshot.open()?, purpose)
}

pub(super) fn open_mount(revision: Revision) -> Result<Database> {
    let path = Path::new("/input");
    let mounted = open_regular_file(path, false).map_err(io_error)?;
    revision.verify(&mounted)?;
    let filesystem = fstatvfs(&mounted).map_err(|e| io_error(e.into()))?;
    if !filesystem.f_flag.contains(StatVfsMountFlags::RDONLY) {
        return Err("Audacity worker input mount is writable".into());
    }
    Database::prepare(immutable(path)?, Purpose::Preview)
}

fn configure(connection: &mut Connection, purpose: Purpose) -> rusqlite::Result<Arc<AtomicBool>> {
    sqlite_snapshot::restrict(connection, VALUE_LIMIT)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    connection.execute_batch(
        "PRAGMA query_only=ON; PRAGMA temp_store=MEMORY;
         PRAGMA mmap_size=0; PRAGMA cache_size=-4096;",
    )?;
    let active = Arc::new(AtomicBool::new(true));
    let indexing = active.clone();
    let seconds = match purpose {
        Purpose::Preview => 2,
        Purpose::Editor => 15,
    };
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut steps = 0;
    connection.progress_handler(
        1000,
        Some(move || {
            if !indexing.load(Ordering::Relaxed) {
                return false;
            }
            steps += 1000;
            steps > 8_000_000 || Instant::now() >= deadline
        }),
    )?;
    Ok(active)
}

// Lazy PCM queries use equality on this key after the initial indexing
// deadline is disabled. An arbitrary or virtual table cannot substitute a
// per-query scan for the native integer key lookup.
fn require_primary_key(connection: &Connection, table: &str, key: &str) -> Result<()> {
    let invalid = || format!("Audacity table {table} lacks its ordinary INTEGER primary key {key}");
    // Both identifiers are fixed by the adapter, never taken from the input.
    if !is_rowid_table(connection, table).map_err(sql_error)? {
        return Err(invalid());
    }
    let mut statement = connection
        .prepare(&format!("PRAGMA main.table_info('{table}')"))
        .map_err(sql_error)?;
    let entries = statement
        .query_map([], |row| {
            let position = row.get::<_, u32>(5)?;
            if position == 0 {
                return Ok(None);
            }
            let name = row.get::<_, String>(1)?;
            let declared_type = row.get::<_, String>(2)?;
            Ok(Some((name, declared_type, position)))
        })
        .map_err(sql_error)?;
    let keys = entries
        .filter_map(|entry| entry.transpose())
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(sql_error)?;
    let [(name, declared_type, 1)] = keys.as_slice() else {
        return Err(invalid());
    };
    if name != key || !declared_type.eq_ignore_ascii_case("INTEGER") {
        return Err(invalid());
    }
    Ok(())
}

fn is_rowid_table(connection: &Connection, table: &str) -> rusqlite::Result<bool> {
    connection.query_row(&format!("PRAGMA main.table_list('{table}')"), [], |row| {
        let kind: String = row.get(2)?;
        let without_rowid: bool = row.get(4)?;
        Ok(kind == "table" && !without_rowid)
    })
}

fn scratch_roots() -> Vec<PathBuf> {
    let mut roots = vec![std::env::temp_dir(), PathBuf::from("/var/tmp")];
    if let Some(cache) = user_cache_dir() {
        roots.insert(0, cache);
    }
    roots
}

fn clone_snapshot(
    source: &File,
    revision: Revision,
    roots: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<Option<Scratch>> {
    for path in roots {
        check(cancel)?;
        let Some(root) = private_root(path) else {
            continue;
        };
        if root.metadata().map_err(io_error)?.dev() != revision.device {
            continue;
        }
        let Ok(scratch) = Scratch::new(root) else {
            continue;
        };
        if ioctl_ficlone(&scratch.file, source).is_ok() {
            revision.verify(source)?;
            check(cancel)?;
            return Ok(Some(scratch));
        }
    }
    Ok(None)
}

fn copy_snapshot(
    file: &File,
    revision: Revision,
    roots: &[PathBuf],
    cancel: &AtomicBool,
) -> Result<Scratch> {
    if revision.length > COPY_LIMIT {
        return Err(
            "Audacity project exceeds the 8 GiB copied snapshot limit and could not be cloned"
                .into(),
        );
    }
    let mut scratch = roots
        .iter()
        .filter_map(|path| private_root(path))
        .filter(|root| has_space(root, revision.length))
        .find_map(|root| Scratch::new(root).ok())
        .ok_or("No private Audacity snapshot directory with sufficient writable space")?;
    let mut input = file.try_clone().map_err(io_error)?;
    let start = Instant::now();
    let mut copied = 0;
    copy_checked(
        &mut input,
        &mut scratch.file,
        cancel,
        false,
        None,
        |amount| {
            copied += amount;
            if copied > revision.length || start.elapsed() >= COPY_TIMEOUT {
                return Err("Audacity snapshot copy exceeded its size or time limit".into());
            }
            Ok(())
        },
    )?;
    revision.verify(file)?;
    check(cancel)?;
    Ok(scratch)
}

fn private_root(path: &Path) -> Option<PinnedContentDir> {
    let root = pin_content_directory(path).ok()?;
    let metadata = root.metadata().ok()?;
    let system_temp = path == Path::new("/tmp") || path == Path::new("/var/tmp");
    let trusted_owner = metadata.uid() == geteuid().as_raw() || metadata.uid() == 0 || system_temp;
    let safe_permissions = metadata.mode() & 0o022 == 0 || metadata.mode() & 0o1000 != 0;
    (trusted_owner && safe_permissions).then_some(root)
}

fn has_space(directory: &PinnedContentDir, length: u64) -> bool {
    fstatvfs(directory).is_ok_and(|stat| {
        stat.f_bavail.saturating_mul(stat.f_frsize) >= length.saturating_add(FREE_MARGIN)
    })
}

struct Scratch {
    file: File,
    directory: TempDir,
    pinned: PinnedContentDir,
    _root: PinnedContentDir,
}

impl Scratch {
    const NAME: &'static str = "project.sqlite";

    fn new(root: PinnedContentDir) -> Result<Self> {
        let directory = Builder::new()
            .prefix("little-clip-audacity-")
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in(root.anchor())
            .map_err(io_error)?;
        let pinned = pin_content_directory(directory.path()).map_err(io_error)?;
        let metadata = pinned.metadata().map_err(io_error)?;
        if metadata.uid() != geteuid().as_raw() || metadata.mode() & 0o077 != 0 {
            return Err("Audacity snapshot directory is not private".into());
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(pinned.anchor().join(Self::NAME))
            .map_err(io_error)?;
        Ok(Self {
            file,
            directory,
            pinned,
            _root: root,
        })
    }

    fn open(self) -> Result<Connection> {
        let path = fs::canonicalize(self.pinned.anchor().join(Self::NAME)).map_err(io_error)?;
        let connection = immutable(&path)?;
        // On Linux the VFS retains the descriptor after opening the immutable
        // database. Remove its name before handing the connection to lazy audio.
        self.directory.close().map_err(io_error)?;
        Ok(connection)
    }
}

fn immutable(path: &Path) -> Result<Connection> {
    let mut uri = Url::from_file_path(path).map_err(|_| "Invalid Audacity snapshot path")?;
    uri.query_pairs_mut()
        .append_pair("mode", "ro")
        .append_pair("immutable", "1");
    Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(sql_error)
}

fn sql_error(error: rusqlite::Error) -> String {
    format!("Cannot inspect the saved Audacity database: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audacity::inspect;
    use clip_timeline::Audio;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn deferred_queries_require_an_ordinary_indexed_sample_table() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE project (id INTEGER PRIMARY KEY, dict BLOB, doc BLOB);
             CREATE TABLE sampleblocks (blockid INTEGER, samples BLOB);",
        )
        .unwrap();
        let error = Database::prepare(db, Purpose::Editor).err().unwrap();
        assert!(error.contains("primary key blockid"), "{error}");
    }

    #[test]
    fn lazy_sample_reads_outlive_the_unlinked_disk_snapshot() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("source.aup3");
        let scratch_root = directory
            .path()
            .join(std::ffi::OsStr::from_bytes(b"caf\xe9 %?"));
        fs::create_dir(&scratch_root).unwrap();
        let cancel = AtomicBool::new(false);
        let mut db = Connection::open(&path).unwrap();
        let mut project = Session::new("Copied", 48_000);
        project.append(
            Audio::planar(48_000, vec![vec![0.25; 1024]]).unwrap(),
            "Tone",
            0.,
            None,
        );
        audacity::write::write_copy(&mut db, &project, 3, &cancel).unwrap();
        // Force the large-file path without storing extra sample data.
        db.execute("CREATE TABLE padding (content BLOB)", [])
            .unwrap();
        db.execute(
            "INSERT INTO padding VALUES (zeroblob(?1))",
            [MEMORY_LIMIT as i64],
        )
        .unwrap();
        drop(db);

        let source = open_regular_file(&path, false).unwrap();
        let revision = Revision::capture(&source).unwrap();
        assert!(revision.length > MEMORY_LIMIT as u64);
        let scratch = copy_snapshot(&source, revision, &[scratch_root], &cancel).unwrap();
        let snapshot_path = fs::canonicalize(scratch.directory.path()).unwrap();
        let database = Database::prepare(scratch.open().unwrap(), Purpose::Editor).unwrap();
        assert!(!snapshot_path.exists());
        assert!(
            database
                .connection
                .execute("CREATE TABLE denied (value)", [])
                .is_err()
        );
        let indexing = database.indexing.clone();
        let session = database.load("Copy", &cancel).unwrap();
        assert!(!indexing.load(Ordering::Relaxed));
        let mut output = [0.; 256];
        session
            .media
            .values()
            .next()
            .unwrap()
            .read(0, 768, &mut output)
            .unwrap();
        assert_eq!(output, [0.25; 256]);

        let error = inspect(&source, "Preview", &AtomicBool::new(true))
            .err()
            .unwrap();
        assert!(error.contains("cancelled"));
    }
}
