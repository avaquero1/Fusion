// Schema + versioned migrations (PRAGMA user_version).
//
// v1 = the original app's five tables with foreign keys now ENFORCED
// (decision Q1): messages and fusion_runs cascade from conversations. A v0
// database (created by the original app, user_version 0) upgrades in place:
// the folder_id column is added if missing and orphan rows are deleted so the
// FK constraints hold.
//
// Deviation (SPEC D6): conversations.folder_id keeps NO foreign key — SQLite
// cannot add an FK to an existing table without a full table rebuild, and
// `delete_folder` already unfiles children explicitly (identical semantics to
// ON DELETE SET NULL).

use rusqlite::Connection;
use std::path::Path;

pub const SCHEMA_VERSION: i64 = 1;

/// A data directory that cannot be created is an error, not something to
/// shrug off: opening the database file would fail anyway, with a less
/// specific message.
pub fn open(dir: &Path) -> Result<Connection, rusqlite::Error> {
    std::fs::create_dir_all(dir).map_err(|_| rusqlite::Error::InvalidPath(dir.to_path_buf()))?;
    let conn = Connection::open(dir.join("fusion.db"))?;
    init(&conn)?;
    Ok(conn)
}

/// Open an in-memory database (tests).
pub fn open_in_memory() -> Result<Connection, rusqlite::Error> {
    let conn = Connection::open_in_memory()?;
    init(&conn)?;
    Ok(conn)
}

fn init(conn: &Connection) -> Result<(), rusqlite::Error> {
    // Wait up to 5 s for a lock instead of failing at once when another
    // process (or a lingering handle) holds the file.
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    // Deterministic regardless of SQLite compile flags (the bundled build
    // defaults FKs ON): migrate with FKs off — a v0 database may hold orphans
    // that the migration deletes — then enforce.
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    migrate(conn)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(())
}

fn user_version(conn: &Connection) -> Result<i64, rusqlite::Error> {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
}

fn migrate(conn: &Connection) -> Result<(), rusqlite::Error> {
    let version = user_version(conn)?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    // v0 → v1. Covers both a fresh database and one created by the original
    // app (same tables, no user_version, FKs never enforced).
    conn.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS conversations (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           title TEXT NOT NULL,
           created_at INTEGER NOT NULL,
           updated_at INTEGER NOT NULL,
           folder_id INTEGER
         );
         CREATE TABLE IF NOT EXISTS messages (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           conversation_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
           role TEXT NOT NULL CHECK (role IN ('user','assistant')),
           worker_id TEXT,
           content TEXT NOT NULL,
           created_at INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_messages_conv ON messages(conversation_id);
         CREATE TABLE IF NOT EXISTS fusion_runs (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           conversation_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
           message_id INTEGER,
           panel_json TEXT NOT NULL,
           judge_worker TEXT,
           synth_worker TEXT NOT NULL,
           drafts_json TEXT NOT NULL,
           judge_analysis TEXT,
           status TEXT NOT NULL,
           created_at INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_runs_message ON fusion_runs(message_id);
         CREATE TABLE IF NOT EXISTS settings (
           key TEXT PRIMARY KEY,
           value TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS folders (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           name TEXT NOT NULL,
           created_at INTEGER NOT NULL
         );
         COMMIT;",
    )?;
    // Legacy databases predate the folder_id column; the duplicate-column
    // error is the expected signal that it already exists.
    let _ = conn.execute("ALTER TABLE conversations ADD COLUMN folder_id INTEGER", []);
    // Delete any orphans the original (FK-off) app may have left, so the
    // now-enforced constraints hold (Q1 migration cleanup).
    conn.execute_batch(
        "BEGIN;
         DELETE FROM messages
           WHERE conversation_id NOT IN (SELECT id FROM conversations);
         DELETE FROM fusion_runs
           WHERE conversation_id NOT IN (SELECT id FROM conversations);
         UPDATE conversations SET folder_id = NULL
           WHERE folder_id IS NOT NULL AND folder_id NOT IN (SELECT id FROM folders);
         COMMIT;",
    )?;
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a database exactly as the ORIGINAL app's store.rs did (no FKs
    /// enforced, no user_version), including orphan rows.
    fn legacy_db(dir: &Path) {
        let conn = Connection::open(dir.join("fusion.db")).expect("open");
        // The bundled SQLite ships with SQLITE_DEFAULT_FOREIGN_KEYS=1; force
        // the pragma off to fabricate the worst-case legacy data (orphans).
        conn.pragma_update(None, "foreign_keys", "OFF")
            .expect("fk off");
        conn.execute_batch(
            "CREATE TABLE conversations (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               title TEXT NOT NULL,
               created_at INTEGER NOT NULL,
               updated_at INTEGER NOT NULL
             );
             CREATE TABLE messages (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               conversation_id INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
               role TEXT NOT NULL CHECK (role IN ('user','assistant')),
               worker_id TEXT,
               content TEXT NOT NULL,
               created_at INTEGER NOT NULL
             );
             CREATE TABLE fusion_runs (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               conversation_id INTEGER NOT NULL,
               message_id INTEGER,
               panel_json TEXT NOT NULL,
               judge_worker TEXT,
               synth_worker TEXT NOT NULL,
               drafts_json TEXT NOT NULL,
               judge_analysis TEXT,
               status TEXT NOT NULL,
               created_at INTEGER NOT NULL
             );
             CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE folders (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               name TEXT NOT NULL,
               created_at INTEGER NOT NULL
             );
             INSERT INTO conversations (title, created_at, updated_at) VALUES ('kept', 1, 1);
             INSERT INTO messages (conversation_id, role, worker_id, content, created_at)
               VALUES (1, 'user', NULL, 'hello', 2);
             -- orphan: conversation 99 does not exist (FKs were never on)
             INSERT INTO messages (conversation_id, role, worker_id, content, created_at)
               VALUES (99, 'user', NULL, 'ghost', 3);
             INSERT INTO fusion_runs (conversation_id, message_id, panel_json, judge_worker,
               synth_worker, drafts_json, judge_analysis, status, created_at)
               VALUES (99, NULL, '[]', NULL, 'claude', '[]', NULL, 'complete', 4);
             INSERT INTO settings (key, value) VALUES ('config', '{}');",
        )
        .expect("legacy schema");
    }

    #[test]
    fn fresh_database_is_v1_with_fks() {
        let conn = open_in_memory().expect("open");
        assert_eq!(user_version(&conn).expect("version"), 1);
        let fk: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .expect("fk pragma");
        assert_eq!(fk, 1);
        // FK actually enforced: message for a missing conversation is rejected.
        let err = conn.execute(
            "INSERT INTO messages (conversation_id, role, content, created_at)
             VALUES (12345, 'user', 'x', 0)",
            [],
        );
        assert!(err.is_err());
    }

    #[test]
    fn legacy_v0_database_upgrades_in_place() {
        let dir = tempfile::tempdir().expect("tempdir");
        legacy_db(dir.path());
        let conn = open(dir.path()).expect("migrate");
        assert_eq!(user_version(&conn).expect("version"), 1);
        // folder_id column added.
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('conversations') WHERE name='folder_id'",
                [],
                |r| r.get(0),
            )
            .expect("column check");
        assert_eq!(n, 1);
        // Orphans removed, real data kept.
        let msgs: i64 = conn
            .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
            .expect("count");
        assert_eq!(msgs, 1);
        let runs: i64 = conn
            .query_row("SELECT COUNT(*) FROM fusion_runs", [], |r| r.get(0))
            .expect("count");
        assert_eq!(runs, 0);
        let setting: String = conn
            .query_row("SELECT value FROM settings WHERE key='config'", [], |r| {
                r.get(0)
            })
            .expect("setting kept");
        assert_eq!(setting, "{}");
        // Cascade now works end to end.
        conn.execute("DELETE FROM conversations WHERE id = 1", [])
            .expect("delete");
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
            .expect("count");
        assert_eq!(left, 0);
    }

    #[test]
    fn reopening_is_idempotent() {
        let dir = tempfile::tempdir().expect("tempdir");
        {
            let _ = open(dir.path()).expect("first open");
        }
        let conn = open(dir.path()).expect("second open");
        assert_eq!(user_version(&conn).expect("version"), 1);
    }
}
