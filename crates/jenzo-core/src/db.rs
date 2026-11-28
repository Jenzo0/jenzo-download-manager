//! SQLite persistence.
//!
//! One connection guarded by a mutex: every statement is tiny (single-row
//! updates, a periodic batched checkpoint), so contention is negligible and we
//! avoid a connection pool. WAL + `synchronous=NORMAL` keeps writes cheap while
//! staying consistent after a crash; checkpoints of resume state use explicit
//! transactions so a power loss leaves either the old or the new state.

use crate::model::*;
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::path::{Path, PathBuf};

pub type DbResult<T> = Result<T, rusqlite::Error>;

const SCHEMA_VERSION: i64 = 2;
/// Maximum number of rotating shutdown backups retained in `<data_dir>/backups/`.
const MAX_BACKUPS: usize = 3;

pub struct Db {
    conn: Mutex<Connection>,
    path: Option<PathBuf>,
    recovered_from_corruption: bool,
}

impl Db {
    pub fn open(path: &Path) -> DbResult<Self> {
        match Self::open_checked(path) {
            Ok(db) => Ok(db),
            Err(err) if path.exists() && is_corruption_error(&err) => {
                tracing::error!(
                    path = %path.display(),
                    error = %err,
                    "SQLite database failed integrity check; quarantining and recovering"
                );
                quarantine_corrupt_db(path);
                if let Some(backup) = latest_valid_backup(path) {
                    tracing::info!(
                        backup = %backup.display(),
                        "restoring database from latest verified backup"
                    );
                    if let Err(copy_err) = std::fs::copy(&backup, path) {
                        tracing::error!(
                            backup = %backup.display(),
                            error = %copy_err,
                            "failed to restore database from backup; starting with fresh database"
                        );
                    }
                }
                let mut db = Self::open_checked(path)?;
                db.recovered_from_corruption = true;
                Ok(db)
            }
            Err(err) => Err(err),
        }
    }

    fn open_checked(path: &Path) -> DbResult<Self> {
        let conn = Connection::open(path)?;
        verify_quick_check(&conn)?;
        Self::init(conn, Some(path.to_path_buf()))
    }

    pub fn recovered_from_corruption(&self) -> bool {
        self.recovered_from_corruption
    }

    pub const fn schema_version() -> i64 {
        SCHEMA_VERSION
    }

    pub fn file_size_bytes(&self) -> u64 {
        self.path
            .as_deref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0)
    }

    /// Writes the WAL back into the main database file (on shutdown).
    pub fn checkpoint(&self) {
        let conn = self.conn.lock();
        if let Err(e) = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);") {
            tracing::warn!("database checkpoint failed: {e}");
        }
    }

    /// Creates a consistent online SQLite backup (`VACUUM INTO`) inside `backup_dir` and prunes
    /// old backups beyond [`MAX_BACKUPS`]. No-op for in-memory databases.
    pub fn backup_to(&self, backup_dir: &Path) -> DbResult<()> {
        if self.path.is_none() {
            return Ok(());
        }
        if let Err(e) = std::fs::create_dir_all(backup_dir) {
            tracing::warn!("create backup dir failed: {e}");
            return Ok(());
        }
        let _ = crate::secrets::restrict_owner_only(backup_dir, true);
        let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f");
        let dest = backup_dir.join(format!("jenzo-{stamp}.db"));
        {
            let conn = self.conn.lock();
            conn.execute("VACUUM INTO ?1", params![dest.to_string_lossy()])?;
        }
        let _ = crate::secrets::restrict_owner_only(&dest, false);
        prune_old_backups(backup_dir, MAX_BACKUPS);
        Ok(())
    }

    pub fn open_in_memory() -> DbResult<Self> {
        Self::init(Connection::open_in_memory()?, None)
    }

    fn init(conn: Connection, path: Option<PathBuf>) -> DbResult<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA foreign_keys=ON;
             PRAGMA busy_timeout=5000;",
        )?;
        let db = Self {
            conn: Mutex::new(conn),
            path,
            recovered_from_corruption: false,
        };
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&self) -> DbResult<()> {
        let conn = self.conn.lock();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;
        let version: i64 = conn
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);

        // Create a pre-migration backup whenever upgrading an existing on-disk database.
        if version > 0
            && version < SCHEMA_VERSION
            && let Some(p) = &self.path
        {
            let bak = p.with_extension(format!("db.bak-v{version}"));
            if !bak.exists() {
                if let Err(e) = conn.execute("VACUUM INTO ?1", params![bak.to_string_lossy()]) {
                    tracing::warn!("pre-migration backup failed: {e}");
                } else {
                    let _ = crate::secrets::restrict_owner_only(&bak, false);
                }
            }
        }

        if version < 1 {
            conn.execute_batch(
                "BEGIN;
                CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                CREATE TABLE categories (
                    id TEXT PRIMARY KEY, name TEXT NOT NULL, icon TEXT NOT NULL,
                    extensions TEXT NOT NULL, save_dir TEXT, builtin INTEGER NOT NULL,
                    position INTEGER NOT NULL);
                CREATE TABLE queues (
                    id TEXT PRIMARY KEY, name TEXT NOT NULL, max_concurrent INTEGER NOT NULL,
                    speed_limit INTEGER NOT NULL, position INTEGER NOT NULL, builtin INTEGER NOT NULL,
                    schedule TEXT NOT NULL, running INTEGER NOT NULL DEFAULT 0);
                CREATE TABLE downloads (
                    id TEXT PRIMARY KEY, kind TEXT NOT NULL, url TEXT NOT NULL, final_url TEXT,
                    file_name TEXT NOT NULL, save_dir TEXT NOT NULL, size INTEGER,
                    downloaded INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL, error TEXT,
                    category TEXT NOT NULL, queue_id TEXT, description TEXT NOT NULL DEFAULT '',
                    referer TEXT, added_at INTEGER NOT NULL, last_try_at INTEGER, finished_at INTEGER,
                    resumable INTEGER, connections INTEGER NOT NULL, speed_limit INTEGER NOT NULL DEFAULT 0,
                    checksum TEXT, trashed INTEGER NOT NULL DEFAULT 0, position INTEGER NOT NULL DEFAULT 0,
                    mirrors TEXT NOT NULL DEFAULT '[]', grabber_project TEXT,
                    request TEXT, resume TEXT, media TEXT);
                CREATE INDEX downloads_status ON downloads(status);
                CREATE INDEX downloads_queue ON downloads(queue_id, position);
                CREATE TABLE grabber_projects (
                    id TEXT PRIMARY KEY, name TEXT NOT NULL, config TEXT NOT NULL,
                    results TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
                COMMIT;",
            )?;
        }
        if version < 2 {
            conn.execute_batch(
                "BEGIN;
                CREATE INDEX IF NOT EXISTS downloads_url ON downloads(url);
                CREATE INDEX IF NOT EXISTS downloads_trashed_added ON downloads(trashed, added_at DESC);
                COMMIT;",
            )?;
        }
        conn.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES ('schema_version', ?1)",
            params![SCHEMA_VERSION.to_string()],
        )?;
        Ok(())
    }

    // ----- settings -------------------------------------------------------------------------

    pub fn get_setting(&self, key: &str) -> DbResult<Option<String>> {
        self.conn
            .lock()
            .query_row(
                "SELECT value FROM settings WHERE key=?1",
                params![key],
                |r| r.get(0),
            )
            .optional()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> DbResult<()> {
        self.conn.lock().execute(
            "INSERT INTO settings(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ----- categories -----------------------------------------------------------------------

    pub fn categories(&self) -> DbResult<Vec<Category>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, name, icon, extensions, save_dir, builtin, position FROM categories ORDER BY position",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Category {
                id: r.get(0)?,
                name: r.get(1)?,
                icon: r.get(2)?,
                extensions: json_col(r, 3)?,
                save_dir: r.get::<_, Option<String>>(4)?.map(PathBuf::from),
                builtin: r.get(5)?,
                position: r.get(6)?,
            })
        })?;
        rows.collect()
    }

    pub fn upsert_category(&self, c: &Category) -> DbResult<()> {
        self.conn.lock().execute(
            "INSERT INTO categories(id, name, icon, extensions, save_dir, builtin, position)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, icon=excluded.icon,
               extensions=excluded.extensions, save_dir=excluded.save_dir, position=excluded.position",
            params![
                c.id,
                c.name,
                c.icon,
                to_json(&c.extensions),
                c.save_dir.as_ref().map(|p| p.to_string_lossy().into_owned()),
                c.builtin,
                c.position
            ],
        )?;
        Ok(())
    }

    pub fn delete_category(&self, id: &str) -> DbResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE downloads SET category='other' WHERE category=?1",
            params![id],
        )?;
        conn.execute(
            "DELETE FROM categories WHERE id=?1 AND builtin=0",
            params![id],
        )?;
        Ok(())
    }

    // ----- queues ---------------------------------------------------------------------------

    pub fn queues(&self) -> DbResult<Vec<Queue>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, name, max_concurrent, speed_limit, position, builtin, schedule, running
             FROM queues ORDER BY position",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Queue {
                id: r.get(0)?,
                name: r.get(1)?,
                max_concurrent: r.get(2)?,
                speed_limit: r.get::<_, i64>(3)? as u64,
                position: r.get(4)?,
                builtin: r.get(5)?,
                schedule: json_col(r, 6)?,
                running: r.get(7)?,
            })
        })?;
        rows.collect()
    }

    pub fn upsert_queue(&self, q: &Queue) -> DbResult<()> {
        self.conn.lock().execute(
            "INSERT INTO queues(id, name, max_concurrent, speed_limit, position, builtin, schedule, running)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, max_concurrent=excluded.max_concurrent,
               speed_limit=excluded.speed_limit, position=excluded.position, schedule=excluded.schedule,
               running=excluded.running",
            params![
                q.id,
                q.name,
                q.max_concurrent,
                q.speed_limit as i64,
                q.position,
                q.builtin,
                to_json(&q.schedule),
                q.running
            ],
        )?;
        Ok(())
    }

    pub fn delete_queue(&self, id: &str) -> DbResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE downloads SET queue_id=NULL WHERE queue_id=?1",
            params![id],
        )?;
        conn.execute("DELETE FROM queues WHERE id=?1 AND builtin=0", params![id])?;
        Ok(())
    }

    // ----- downloads ------------------------------------------------------------------------

    pub fn downloads(&self) -> DbResult<Vec<DownloadItem>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(&format!(
            "SELECT {DOWNLOAD_COLUMNS} FROM downloads ORDER BY added_at"
        ))?;
        let rows = stmt.query_map([], row_to_item)?;
        rows.collect()
    }

    pub fn download(&self, id: &str) -> DbResult<Option<DownloadItem>> {
        let conn = self.conn.lock();
        conn.query_row(
            &format!("SELECT {DOWNLOAD_COLUMNS} FROM downloads WHERE id=?1"),
            params![id],
            row_to_item,
        )
        .optional()
    }

    pub fn upsert_download(&self, d: &DownloadItem) -> DbResult<()> {
        let conn = self.conn.lock();
        upsert_download_on(&conn, d)
    }

    /// Persist several items atomically (used by the periodic checkpoint).
    pub fn upsert_downloads(&self, items: &[DownloadItem]) -> DbResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        for d in items {
            upsert_download_on(&tx, d)?;
        }
        tx.commit()
    }

    pub fn delete_download(&self, id: &str) -> DbResult<()> {
        self.conn
            .lock()
            .execute("DELETE FROM downloads WHERE id=?1", params![id])?;
        Ok(())
    }

    // ----- grabber --------------------------------------------------------------------------

    pub fn grabber_projects(&self) -> DbResult<Vec<GrabberProject>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, name, config, results, created_at, updated_at FROM grabber_projects ORDER BY created_at",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(GrabberProject {
                id: r.get(0)?,
                name: r.get(1)?,
                config: json_col(r, 2)?,
                results: json_col(r, 3)?,
                created_at: r.get(4)?,
                updated_at: r.get(5)?,
            })
        })?;
        rows.collect()
    }

    pub fn upsert_grabber_project(&self, p: &GrabberProject) -> DbResult<()> {
        self.conn.lock().execute(
            "INSERT INTO grabber_projects(id, name, config, results, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, config=excluded.config,
               results=excluded.results, updated_at=excluded.updated_at",
            params![
                p.id,
                p.name,
                p.config.to_string(),
                p.results.to_string(),
                p.created_at,
                p.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn delete_grabber_project(&self, id: &str) -> DbResult<()> {
        self.conn
            .lock()
            .execute("DELETE FROM grabber_projects WHERE id=?1", params![id])?;
        Ok(())
    }
}

const DOWNLOAD_COLUMNS: &str = "id, kind, url, final_url, file_name, save_dir, size, downloaded, status, error,
    category, queue_id, description, referer, added_at, last_try_at, finished_at, resumable, connections,
    speed_limit, checksum, trashed, position, mirrors, grabber_project, request, resume, media";

fn upsert_download_on(conn: &Connection, d: &DownloadItem) -> DbResult<()> {
    conn.execute(
        "INSERT INTO downloads(id, kind, url, final_url, file_name, save_dir, size, downloaded, status, error,
            category, queue_id, description, referer, added_at, last_try_at, finished_at, resumable, connections,
            speed_limit, checksum, trashed, position, mirrors, grabber_project, request, resume, media)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28)
         ON CONFLICT(id) DO UPDATE SET kind=excluded.kind, url=excluded.url, final_url=excluded.final_url,
            file_name=excluded.file_name, save_dir=excluded.save_dir, size=excluded.size,
            downloaded=excluded.downloaded, status=excluded.status, error=excluded.error,
            category=excluded.category, queue_id=excluded.queue_id, description=excluded.description,
            referer=excluded.referer, last_try_at=excluded.last_try_at, finished_at=excluded.finished_at,
            resumable=excluded.resumable, connections=excluded.connections, speed_limit=excluded.speed_limit,
            checksum=excluded.checksum, trashed=excluded.trashed, position=excluded.position,
            mirrors=excluded.mirrors, grabber_project=excluded.grabber_project, request=excluded.request,
            resume=excluded.resume, media=excluded.media",
        params![
            d.id,
            d.kind.as_str(),
            d.url,
            d.final_url,
            d.file_name,
            d.save_dir.to_string_lossy(),
            d.size.map(|s| s as i64),
            d.downloaded as i64,
            d.status.as_str(),
            d.error,
            d.category,
            d.queue_id,
            d.description,
            d.referer,
            d.added_at,
            d.last_try_at,
            d.finished_at,
            d.resumable,
            d.connections,
            d.speed_limit as i64,
            d.checksum,
            d.trashed,
            d.position,
            to_json(&d.mirrors),
            d.grabber_project,
            d.request.as_ref().map(|v| v.to_string()),
            d.resume.as_ref().map(|v| v.to_string()),
            d.media.as_ref().map(to_json),
        ],
    )?;
    Ok(())
}

fn row_to_item(r: &Row<'_>) -> DbResult<DownloadItem> {
    Ok(DownloadItem {
        id: r.get(0)?,
        kind: ItemKind::parse(&r.get::<_, String>(1)?),
        url: r.get(2)?,
        final_url: r.get(3)?,
        file_name: r.get(4)?,
        save_dir: PathBuf::from(r.get::<_, String>(5)?),
        size: r.get::<_, Option<i64>>(6)?.map(|v| v as u64),
        downloaded: r.get::<_, i64>(7)? as u64,
        status: Status::parse(&r.get::<_, String>(8)?),
        error: r.get(9)?,
        category: r.get(10)?,
        queue_id: r.get(11)?,
        description: r.get(12)?,
        referer: r.get(13)?,
        added_at: r.get(14)?,
        last_try_at: r.get(15)?,
        finished_at: r.get(16)?,
        resumable: r.get(17)?,
        connections: r.get(18)?,
        speed_limit: r.get::<_, i64>(19)? as u64,
        checksum: r.get(20)?,
        trashed: r.get(21)?,
        position: r.get(22)?,
        mirrors: json_col(r, 23)?,
        grabber_project: r.get(24)?,
        request: opt_json_col(r, 25)?,
        resume: opt_json_col(r, 26)?,
        media: opt_json_col(r, 27)?,
    })
}

/// Returns `true` only for genuine SQLite database corruption errors (never transient lock,
/// permission, or I/O errors that must not trigger destructive quarantine).
fn is_corruption_error(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error {
                code: rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase,
                ..
            },
            _
        )
    )
}

fn verify_quick_check(conn: &Connection) -> DbResult<()> {
    let res: String = conn.query_row("PRAGMA quick_check(1);", [], |r| r.get(0))?;
    if res.eq_ignore_ascii_case("ok") {
        Ok(())
    } else {
        Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
            Some(format!("PRAGMA quick_check failed: {res}")),
        ))
    }
}

fn quarantine_corrupt_db(path: &Path) {
    let stamp = chrono::Utc::now().timestamp_millis();
    let quarantine = path.with_extension(format!("db.corrupt-{stamp}"));
    if let Err(e) = std::fs::rename(path, &quarantine) {
        tracing::warn!(
            path = %path.display(),
            error = %e,
            "could not rename corrupt database to quarantine"
        );
    }
    for suffix in ["-wal", "-shm"] {
        let mut src = path.as_os_str().to_owned();
        src.push(suffix);
        let src_path = PathBuf::from(src);
        if src_path.exists() {
            let mut dst = quarantine.as_os_str().to_owned();
            dst.push(suffix);
            let _ = std::fs::rename(&src_path, PathBuf::from(dst));
        }
    }
}

fn latest_valid_backup(db_path: &Path) -> Option<PathBuf> {
    let dir = db_path.parent()?.join("backups");
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("jenzo-") && n.ends_with(".db"))
        })
        .collect();
    entries.sort();
    entries.reverse();
    for cand in entries {
        if let Ok(conn) = Connection::open(&cand)
            && verify_quick_check(&conn).is_ok()
        {
            return Some(cand);
        }
    }
    None
}

fn prune_old_backups(backup_dir: &Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(backup_dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("jenzo-") && n.ends_with(".db"))
        })
        .collect();
    files.sort();
    if files.len() > keep {
        for old in &files[..files.len() - keep] {
            let _ = std::fs::remove_file(old);
        }
    }
}

fn to_json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "null".into())
}

fn json_col<T: serde::de::DeserializeOwned + Default>(r: &Row<'_>, idx: usize) -> DbResult<T> {
    let s: String = r.get(idx)?;
    Ok(serde_json::from_str(&s).unwrap_or_default())
}

fn opt_json_col<T: serde::de::DeserializeOwned>(r: &Row<'_>, idx: usize) -> DbResult<Option<T>> {
    let s: Option<String> = r.get(idx)?;
    Ok(s.and_then(|s| serde_json::from_str(&s).ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_roundtrip() {
        let db = Db::open_in_memory().unwrap();
        let mut item = DownloadItem {
            id: "a".into(),
            url: "https://example.com/f.zip".into(),
            file_name: "f.zip".into(),
            save_dir: "C:/tmp".into(),
            category: "compressed".into(),
            connections: 8,
            mirrors: vec!["https://mirror/f.zip".into()],
            resume: Some(serde_json::json!({"segments": [[0, 10, 20]]})),
            ..Default::default()
        };
        db.upsert_download(&item).unwrap();
        item.status = Status::Paused;
        item.downloaded = 42;
        db.upsert_downloads(std::slice::from_ref(&item)).unwrap();
        let loaded = db.download("a").unwrap().unwrap();
        assert_eq!(loaded.status, Status::Paused);
        assert_eq!(loaded.downloaded, 42);
        assert_eq!(loaded.mirrors, item.mirrors);
        assert_eq!(loaded.resume, item.resume);
        db.delete_download("a").unwrap();
        assert!(db.downloads().unwrap().is_empty());
    }

    #[test]
    fn queues_and_settings() {
        let db = Db::open_in_memory().unwrap();
        let q = Queue {
            id: "main".into(),
            name: "Main queue".into(),
            max_concurrent: 3,
            builtin: true,
            ..Default::default()
        };
        db.upsert_queue(&q).unwrap();
        assert_eq!(db.queues().unwrap()[0].max_concurrent, 3);
        db.set_setting("k", "v1").unwrap();
        db.set_setting("k", "v2").unwrap();
        assert_eq!(db.get_setting("k").unwrap().as_deref(), Some("v2"));
    }

    #[test]
    fn migrates_v1_with_pre_migration_backup_and_recovers_from_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("jenzo.db");
        // Seed a legacy v1 schema database.
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 INSERT INTO meta(key, value) VALUES ('schema_version', '1');
                 CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 INSERT INTO settings(key, value) VALUES ('hello', 'world');
                 CREATE TABLE categories (id TEXT PRIMARY KEY, name TEXT NOT NULL, icon TEXT NOT NULL, extensions TEXT NOT NULL, save_dir TEXT, builtin INTEGER NOT NULL, position INTEGER NOT NULL);
                 CREATE TABLE queues (id TEXT PRIMARY KEY, name TEXT NOT NULL, max_concurrent INTEGER NOT NULL, speed_limit INTEGER NOT NULL, position INTEGER NOT NULL, builtin INTEGER NOT NULL, schedule TEXT NOT NULL, running INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE downloads (id TEXT PRIMARY KEY, kind TEXT NOT NULL, url TEXT NOT NULL, final_url TEXT, file_name TEXT NOT NULL, save_dir TEXT NOT NULL, size INTEGER, downloaded INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL, error TEXT, category TEXT NOT NULL, queue_id TEXT, description TEXT NOT NULL DEFAULT '', referer TEXT, added_at INTEGER NOT NULL, last_try_at INTEGER, finished_at INTEGER, resumable INTEGER, connections INTEGER NOT NULL, speed_limit INTEGER NOT NULL DEFAULT 0, checksum TEXT, trashed INTEGER NOT NULL DEFAULT 0, position INTEGER NOT NULL DEFAULT 0, mirrors TEXT NOT NULL DEFAULT '[]', grabber_project TEXT, request TEXT, resume TEXT, media TEXT);
                 CREATE TABLE grabber_projects (id TEXT PRIMARY KEY, name TEXT NOT NULL, config TEXT NOT NULL, results TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);",
            )
            .unwrap();
        }
        let db = Db::open(&db_path).unwrap();
        assert!(!db.recovered_from_corruption());
        assert_eq!(db.get_setting("hello").unwrap().as_deref(), Some("world"));
        assert!(
            dir.path().join("jenzo.db.bak-v1").exists(),
            "pre-migration v1 backup must be created"
        );
        db.backup_to(&dir.path().join("backups")).unwrap();
        drop(db);

        // Corrupt the database file completely and verify automatic quarantine + backup restore.
        std::fs::write(&db_path, b"not a valid sqlite database at all!!!").unwrap();
        let recovered = Db::open(&db_path).unwrap();
        assert!(recovered.recovered_from_corruption());
        assert_eq!(
            recovered.get_setting("hello").unwrap().as_deref(),
            Some("world"),
            "must restore from verified backup"
        );
    }

    #[test]
    fn only_corruption_errors_trigger_quarantine() {
        let corrupt = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
            None,
        );
        let notadb = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_NOTADB),
            None,
        );
        let busy = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
            None,
        );
        let cantopen = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
            None,
        );
        assert!(is_corruption_error(&corrupt));
        assert!(is_corruption_error(&notadb));
        assert!(!is_corruption_error(&busy));
        assert!(!is_corruption_error(&cantopen));
    }
}
