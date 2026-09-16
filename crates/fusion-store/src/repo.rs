// All SQL, as plain synchronous functions on the connection (the actor thread
// calls these). Queries are ports of the original store.rs; `persist_turn`
// is the persist-on-success transaction (user message + first-turn title +
// assistant reply + optional fusion-run row + touch, all or nothing).
//
// Hardening: updates that target a single row report `QueryReturnedNoRows`
// when nothing changed, so a stale id from the UI surfaces as an error instead
// of a silent no-op, and `set_conversation_folder` refuses a folder that does
// not exist (schema deviation D6 leaves `folder_id` without a FK).

use fusion_core::ids::now_ms;
use fusion_core::types::{Conversation, Folder, Message, RunDetails, RunRecord};
use rusqlite::{params, Connection};

/// Auto-title length: the first user message, cut to this many characters.
const TITLE_CHARS: usize = 48;

pub fn list_conversations(conn: &Connection) -> rusqlite::Result<Vec<Conversation>> {
    let mut stmt = conn.prepare(
        "SELECT id, title, created_at, updated_at, folder_id FROM conversations ORDER BY updated_at DESC",
    )?;
    let rows = stmt.query_map([], row_conv)?;
    rows.collect()
}

/// LIKE wildcards in the query are deliberately NOT escaped (parity P2).
pub fn search_conversations(conn: &Connection, q: &str) -> rusqlite::Result<Vec<Conversation>> {
    let like = format!("%{}%", q);
    let mut stmt = conn.prepare(
        "SELECT DISTINCT c.id, c.title, c.created_at, c.updated_at, c.folder_id
         FROM conversations c
         LEFT JOIN messages m ON m.conversation_id = c.id
         WHERE c.title LIKE ?1 OR m.content LIKE ?1
         ORDER BY c.updated_at DESC",
    )?;
    let rows = stmt.query_map(params![like], row_conv)?;
    rows.collect()
}

fn row_conv(row: &rusqlite::Row) -> rusqlite::Result<Conversation> {
    Ok(Conversation {
        id: row.get(0)?,
        title: row.get(1)?,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
        folder_id: row.get(4)?,
    })
}

pub fn create_conversation(conn: &Connection, title: &str) -> rusqlite::Result<Conversation> {
    let now = now_ms();
    conn.execute(
        "INSERT INTO conversations (title, created_at, updated_at) VALUES (?1, ?2, ?2)",
        params![title, now],
    )?;
    Ok(Conversation {
        id: conn.last_insert_rowid(),
        title: title.to_string(),
        created_at: now,
        updated_at: now,
        folder_id: None,
    })
}

/// `QueryReturnedNoRows` when no conversation has this id.
pub fn rename_conversation(conn: &Connection, id: i64, title: &str) -> rusqlite::Result<()> {
    let changed = conn.execute(
        "UPDATE conversations SET title = ?1, updated_at = ?2 WHERE id = ?3",
        params![title, now_ms(), id],
    )?;
    if changed == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

/// `QueryReturnedNoRows` when no conversation has this id.
pub fn touch_conversation(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    let changed = conn.execute(
        "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
        params![now_ms(), id],
    )?;
    if changed == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

/// FK cascade (schema v1) removes messages and fusion_runs.
pub fn delete_conversation(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM conversations WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn conversation_exists(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM conversations WHERE id = ?1)",
        params![id],
        |row| row.get(0),
    )
}

/// Files a conversation under `folder_id` (or unfiles it with `None`). The
/// folder must exist and the conversation must exist; either missing →
/// `QueryReturnedNoRows`.
pub fn set_conversation_folder(
    conn: &Connection,
    conversation_id: i64,
    folder_id: Option<i64>,
) -> rusqlite::Result<()> {
    if let Some(id) = folder_id {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM folders WHERE id = ?1)",
            params![id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
    }
    let changed = conn.execute(
        "UPDATE conversations SET folder_id = ?1 WHERE id = ?2",
        params![folder_id, conversation_id],
    )?;
    if changed == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

pub fn list_folders(conn: &Connection) -> rusqlite::Result<Vec<Folder>> {
    let mut stmt =
        conn.prepare("SELECT id, name, created_at FROM folders ORDER BY name COLLATE NOCASE")?;
    let rows = stmt.query_map([], |row| {
        Ok(Folder {
            id: row.get(0)?,
            name: row.get(1)?,
            created_at: row.get(2)?,
        })
    })?;
    rows.collect()
}

pub fn create_folder(conn: &Connection, name: &str) -> rusqlite::Result<Folder> {
    let now = now_ms();
    conn.execute(
        "INSERT INTO folders (name, created_at) VALUES (?1, ?2)",
        params![name, now],
    )?;
    Ok(Folder {
        id: conn.last_insert_rowid(),
        name: name.to_string(),
        created_at: now,
    })
}

/// `QueryReturnedNoRows` when no folder has this id.
pub fn rename_folder(conn: &Connection, id: i64, name: &str) -> rusqlite::Result<()> {
    let changed = conn.execute(
        "UPDATE folders SET name = ?1 WHERE id = ?2",
        params![name, id],
    )?;
    if changed == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

/// Children are unfiled, not deleted (original semantics; equivalent to
/// ON DELETE SET NULL — see schema.rs deviation note). Both statements run in
/// one transaction so a failure never leaves conversations pointing at a
/// folder that is gone.
pub fn delete_folder(conn: &mut Connection, id: i64) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE conversations SET folder_id = NULL WHERE folder_id = ?1",
        params![id],
    )?;
    tx.execute("DELETE FROM folders WHERE id = ?1", params![id])?;
    tx.commit()?;
    Ok(())
}

pub fn get_messages(conn: &Connection, conversation_id: i64) -> rusqlite::Result<Vec<Message>> {
    let mut stmt = conn.prepare(
        "SELECT id, conversation_id, role, worker_id, content, created_at
         FROM messages WHERE conversation_id = ?1 ORDER BY id ASC",
    )?;
    let rows = stmt.query_map(params![conversation_id], row_message)?;
    rows.collect()
}

fn row_message(row: &rusqlite::Row) -> rusqlite::Result<Message> {
    Ok(Message {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        role: row.get(2)?,
        worker_id: row.get(3)?,
        content: row.get(4)?,
        created_at: row.get(5)?,
    })
}

pub fn insert_message(
    conn: &Connection,
    conversation_id: i64,
    role: &str,
    worker_id: Option<&str>,
    content: &str,
) -> rusqlite::Result<Message> {
    let now = now_ms();
    conn.execute(
        "INSERT INTO messages (conversation_id, role, worker_id, content, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![conversation_id, role, worker_id, content, now],
    )?;
    Ok(Message {
        id: conn.last_insert_rowid(),
        conversation_id,
        role: role.to_string(),
        worker_id: worker_id.map(|s| s.to_string()),
        content: content.to_string(),
        created_at: now,
    })
}

pub fn delete_message(conn: &Connection, id: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM messages WHERE id = ?1", params![id])?;
    Ok(())
}

/// Persist-on-success: one transaction that inserts the user message,
/// auto-titles the conversation when this is its first user message (first
/// 48 chars of the content, trimmed), inserts the assistant reply and its
/// optional run row, and touches the conversation. Nothing is written when
/// any step fails (the `Transaction` rolls back on drop), so a failed run
/// insert never leaves a reply without its drafts or a user message without
/// its reply. Returns `(user_message, assistant_message)`.
pub fn persist_turn(
    conn: &mut Connection,
    conversation_id: i64,
    user_content: &str,
    worker_id: &str,
    content: &str,
    run: Option<&RunRecord>,
) -> rusqlite::Result<(Message, Message)> {
    let tx = conn.transaction()?;
    let now = now_ms();
    let prior_user_messages: i64 = tx.query_row(
        "SELECT COUNT(*) FROM messages WHERE conversation_id = ?1 AND role = 'user'",
        params![conversation_id],
        |row| row.get(0),
    )?;
    let first_user = prior_user_messages == 0;

    tx.execute(
        "INSERT INTO messages (conversation_id, role, worker_id, content, created_at)
         VALUES (?1, 'user', NULL, ?2, ?3)",
        params![conversation_id, user_content, now],
    )?;
    let user_message_id = tx.last_insert_rowid();

    if first_user {
        let title: String = user_content.chars().take(TITLE_CHARS).collect();
        let changed = tx.execute(
            "UPDATE conversations SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![title.trim(), now, conversation_id],
        )?;
        if changed == 0 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
    }

    tx.execute(
        "INSERT INTO messages (conversation_id, role, worker_id, content, created_at)
         VALUES (?1, 'assistant', ?2, ?3, ?4)",
        params![conversation_id, worker_id, content, now],
    )?;
    let message_id = tx.last_insert_rowid();

    if let Some(r) = run {
        tx.execute(
            "INSERT INTO fusion_runs (conversation_id, message_id, panel_json, judge_worker,
               synth_worker, drafts_json, judge_analysis, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                conversation_id,
                message_id,
                r.panel_json,
                r.judge_worker,
                r.synth_worker,
                r.drafts_json,
                r.judge_analysis,
                r.status,
                now
            ],
        )?;
    }

    let changed = tx.execute(
        "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
        params![now, conversation_id],
    )?;
    if changed == 0 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    tx.commit()?;

    Ok((
        Message {
            id: user_message_id,
            conversation_id,
            role: "user".to_string(),
            worker_id: None,
            content: user_content.to_string(),
            created_at: now,
        },
        Message {
            id: message_id,
            conversation_id,
            role: "assistant".to_string(),
            worker_id: Some(worker_id.to_string()),
            content: content.to_string(),
            created_at: now,
        },
    ))
}

pub fn get_run_for_message(
    conn: &Connection,
    message_id: i64,
) -> rusqlite::Result<Option<RunDetails>> {
    let mut stmt = conn.prepare(
        "SELECT id, message_id, panel_json, judge_worker, synth_worker, drafts_json,
                judge_analysis, status, created_at
         FROM fusion_runs WHERE message_id = ?1 LIMIT 1",
    )?;
    let mut rows = stmt.query(params![message_id])?;
    if let Some(row) = rows.next()? {
        let panel_json: String = row.get(2)?;
        let drafts_json: String = row.get(5)?;
        Ok(Some(RunDetails {
            id: row.get(0)?,
            message_id: row.get(1)?,
            panel: serde_json::from_str(&panel_json).unwrap_or(serde_json::Value::Null),
            judge_worker: row.get(3)?,
            synth_worker: row.get(4)?,
            drafts: serde_json::from_str(&drafts_json).unwrap_or(serde_json::Value::Null),
            judge_analysis: row.get(6)?,
            status: row.get(7)?,
            created_at: row.get(8)?,
        }))
    } else {
        Ok(None)
    }
}

pub fn get_setting(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    let mut stmt = conn.prepare("SELECT value FROM settings WHERE key = ?1")?;
    let mut rows = stmt.query(params![key])?;
    match rows.next()? {
        Some(row) => Ok(Some(row.get(0)?)),
        None => Ok(None),
    }
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema;

    fn conn() -> Connection {
        schema::open_in_memory().expect("open")
    }

    fn record() -> RunRecord {
        RunRecord {
            panel_json: "[]".into(),
            judge_worker: None,
            synth_worker: "claude".into(),
            drafts_json: "[]".into(),
            judge_analysis: None,
            status: "complete".into(),
        }
    }

    fn count(c: &Connection, table: &str) -> i64 {
        c.query_row(&format!("SELECT COUNT(*) FROM {}", table), [], |r| r.get(0))
            .expect("count")
    }

    fn title_of(c: &Connection, id: i64) -> String {
        c.query_row(
            "SELECT title FROM conversations WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .expect("title")
    }

    #[test]
    fn conversation_crud_and_ordering() {
        let c = conn();
        let a = create_conversation(&c, "New chat").expect("create");
        let b = create_conversation(&c, "Second").expect("create");
        touch_conversation(&c, a.id).expect("touch");
        let list = list_conversations(&c).expect("list");
        // Most recently updated first.
        assert_eq!(list.first().map(|x| x.id), Some(a.id));
        rename_conversation(&c, b.id, "Renamed").expect("rename");
        let list = list_conversations(&c).expect("list");
        assert!(list.iter().any(|x| x.title == "Renamed"));
        delete_conversation(&c, a.id).expect("delete");
        assert_eq!(list_conversations(&c).expect("list").len(), 1);
    }

    #[test]
    fn search_matches_title_and_content_with_wildcards() {
        let c = conn();
        let conv = create_conversation(&c, "Alpha plans").expect("create");
        insert_message(&c, conv.id, "user", None, "the secret word is zebra").expect("insert");
        let other = create_conversation(&c, "Beta").expect("create");
        insert_message(&c, other.id, "user", None, "nothing here").expect("insert");

        assert_eq!(search_conversations(&c, "alpha").expect("s").len(), 1); // title, case-insensitive
        assert_eq!(search_conversations(&c, "zebra").expect("s").len(), 1); // content
        assert_eq!(search_conversations(&c, "missing").expect("s").len(), 0);
        // Parity P2: user wildcards pass through.
        assert_eq!(search_conversations(&c, "ze%ra").expect("s").len(), 1);
    }

    #[test]
    fn folder_crud_delete_unfiles() {
        let mut c = conn();
        let f = create_folder(&c, "beta").expect("folder");
        let f2 = create_folder(&c, "Alpha").expect("folder");
        // NOCASE name sort.
        let names: Vec<String> = list_folders(&c)
            .expect("list")
            .into_iter()
            .map(|x| x.name)
            .collect();
        assert_eq!(names, vec!["Alpha", "beta"]);
        rename_folder(&c, f2.id, "Zed").expect("rename");
        let conv = create_conversation(&c, "chat").expect("conv");
        set_conversation_folder(&c, conv.id, Some(f.id)).expect("file");
        delete_folder(&mut c, f.id).expect("delete");
        let convs = list_conversations(&c).expect("list");
        assert_eq!(convs[0].folder_id, None); // unfiled, not deleted
        assert_eq!(list_folders(&c).expect("list").len(), 1);
    }

    #[test]
    fn cascade_deletes_messages_and_runs() {
        let mut c = conn();
        let conv = create_conversation(&c, "chat").expect("conv");
        persist_turn(&mut c, conv.id, "q", "fusion", "a", Some(&record())).expect("turn");
        assert_eq!((count(&c, "messages"), count(&c, "fusion_runs")), (2, 1));
        delete_conversation(&c, conv.id).expect("delete");
        assert_eq!((count(&c, "messages"), count(&c, "fusion_runs")), (0, 0));
    }

    #[test]
    fn persist_turn_roundtrips_run_details() {
        let mut c = conn();
        let conv = create_conversation(&c, "chat").expect("conv");
        let record = RunRecord {
            panel_json: r#"[{"worker":"claude","ok":true}]"#.into(),
            judge_worker: Some("glm".into()),
            synth_worker: "claude".into(),
            drafts_json: r#"[{"worker":"claude","text":"d"}]"#.into(),
            judge_analysis: Some("notes".into()),
            status: "complete".into(),
        };
        let (user, msg) = persist_turn(
            &mut c,
            conv.id,
            "question",
            "fusion",
            "final",
            Some(&record),
        )
        .expect("turn");
        assert_eq!(user.role, "user");
        assert_eq!(user.worker_id, None);
        assert_eq!(user.content, "question");
        assert_eq!(msg.role, "assistant");
        assert_eq!(msg.worker_id.as_deref(), Some("fusion"));
        assert!(user.id < msg.id);
        // Both rows land in order, and get_messages reads them back verbatim.
        let stored = get_messages(&c, conv.id).expect("messages");
        assert_eq!(stored.len(), 2);
        assert_eq!(stored[0].id, user.id);
        assert_eq!(stored[1].id, msg.id);
        let run = get_run_for_message(&c, msg.id).expect("get").expect("some");
        assert_eq!(run.judge_worker.as_deref(), Some("glm"));
        assert_eq!(run.synth_worker, "claude");
        assert_eq!(run.judge_analysis.as_deref(), Some("notes"));
        assert_eq!(run.status, "complete");
        assert_eq!(run.panel[0]["worker"], "claude");
        assert_eq!(run.drafts[0]["text"], "d");
        // No run for the wrong id.
        assert!(get_run_for_message(&c, msg.id + 1).expect("get").is_none());
        // Solo turns carry no run row.
        let (_, solo) =
            persist_turn(&mut c, conv.id, "again", "claude", "reply", None).expect("turn");
        assert!(get_run_for_message(&c, solo.id).expect("get").is_none());
    }

    #[test]
    fn persist_turn_titles_only_the_first_turn() {
        let mut c = conn();
        let conv = create_conversation(&c, "New chat").expect("conv");
        // 47 visible chars + a space at position 48 + more: the cut lands on
        // the space, and the trim removes it.
        let first = format!("{} {}", "a".repeat(47), "b".repeat(10));
        persist_turn(&mut c, conv.id, &first, "claude", "reply", None).expect("turn");
        assert_eq!(title_of(&c, conv.id), "a".repeat(47));

        // A second turn keeps the title from the first user message.
        persist_turn(
            &mut c,
            conv.id,
            "something else entirely",
            "claude",
            "reply",
            None,
        )
        .expect("turn");
        assert_eq!(title_of(&c, conv.id), "a".repeat(47));
        assert_eq!(count(&c, "messages"), 4);
    }

    #[test]
    fn persist_turn_title_counts_chars_not_bytes() {
        let mut c = conn();
        let conv = create_conversation(&c, "New chat").expect("conv");
        // Multi-byte characters: the cut is 48 chars, never a split code point.
        let content = "é".repeat(60);
        persist_turn(&mut c, conv.id, &content, "claude", "reply", None).expect("turn");
        assert_eq!(title_of(&c, conv.id), "é".repeat(48));
    }

    #[test]
    fn persist_turn_is_atomic_when_run_insert_fails() {
        let mut c = conn();
        let conv = create_conversation(&c, "New chat").expect("conv");
        // Make the run insert (the last write before the touch) fail: both
        // messages and the title update have already executed inside the
        // transaction by then, so this proves they roll back together.
        c.execute_batch(
            "CREATE TRIGGER reject_runs BEFORE INSERT ON fusion_runs
             BEGIN SELECT RAISE(ABORT, 'run insert rejected'); END;",
        )
        .expect("trigger");
        let err = persist_turn(
            &mut c,
            conv.id,
            "question",
            "fusion",
            "final",
            Some(&record()),
        );
        assert!(err.is_err());
        assert_eq!((count(&c, "messages"), count(&c, "fusion_runs")), (0, 0));
        assert_eq!(title_of(&c, conv.id), "New chat");

        // A run row for a conversation that does not exist fails on the FK
        // and likewise leaves nothing behind.
        let err = persist_turn(&mut c, conv.id + 1, "q", "fusion", "a", Some(&record()));
        assert!(err.is_err());
        assert_eq!((count(&c, "messages"), count(&c, "fusion_runs")), (0, 0));
    }

    #[test]
    fn rename_missing_conversation_fails() {
        let c = conn();
        let conv = create_conversation(&c, "chat").expect("conv");
        let missing = conv.id + 1;
        assert!(matches!(
            rename_conversation(&c, missing, "x"),
            Err(rusqlite::Error::QueryReturnedNoRows)
        ));
        assert!(matches!(
            touch_conversation(&c, missing),
            Err(rusqlite::Error::QueryReturnedNoRows)
        ));
        // The existing row is untouched by the failed updates.
        assert_eq!(title_of(&c, conv.id), "chat");
        // Same rule for folders.
        assert!(matches!(
            rename_folder(&c, 1, "x"),
            Err(rusqlite::Error::QueryReturnedNoRows)
        ));
    }

    #[test]
    fn set_conversation_folder_rejects_missing_folder() {
        let c = conn();
        let conv = create_conversation(&c, "chat").expect("conv");
        assert!(matches!(
            set_conversation_folder(&c, conv.id, Some(999)),
            Err(rusqlite::Error::QueryReturnedNoRows)
        ));
        assert_eq!(list_conversations(&c).expect("list")[0].folder_id, None);
        // A real folder works, and a missing conversation is rejected too.
        let f = create_folder(&c, "work").expect("folder");
        set_conversation_folder(&c, conv.id, Some(f.id)).expect("file");
        assert_eq!(
            list_conversations(&c).expect("list")[0].folder_id,
            Some(f.id)
        );
        assert!(matches!(
            set_conversation_folder(&c, conv.id + 1, None),
            Err(rusqlite::Error::QueryReturnedNoRows)
        ));
    }

    #[test]
    fn conversation_exists_roundtrip() {
        let c = conn();
        assert!(!conversation_exists(&c, 1).expect("exists"));
        let conv = create_conversation(&c, "chat").expect("conv");
        assert!(conversation_exists(&c, conv.id).expect("exists"));
        assert!(!conversation_exists(&c, conv.id + 1).expect("exists"));
        delete_conversation(&c, conv.id).expect("delete");
        assert!(!conversation_exists(&c, conv.id).expect("exists"));
    }

    #[test]
    fn corrupt_run_json_reads_as_null() {
        let c = conn();
        let conv = create_conversation(&c, "chat").expect("conv");
        let msg = insert_message(&c, conv.id, "assistant", Some("fusion"), "x").expect("msg");
        c.execute(
            "INSERT INTO fusion_runs (conversation_id, message_id, panel_json, judge_worker,
               synth_worker, drafts_json, judge_analysis, status, created_at)
             VALUES (?1, ?2, '{broken', NULL, 'claude', 'also broken', NULL, 'complete', 0)",
            params![conv.id, msg.id],
        )
        .expect("raw insert");
        let run = get_run_for_message(&c, msg.id).expect("get").expect("some");
        assert!(run.panel.is_null());
        assert!(run.drafts.is_null());
    }

    #[test]
    fn message_role_check_constraint() {
        let c = conn();
        let conv = create_conversation(&c, "chat").expect("conv");
        assert!(insert_message(&c, conv.id, "system", None, "nope").is_err());
    }

    #[test]
    fn settings_upsert() {
        let c = conn();
        assert!(get_setting(&c, "config").expect("get").is_none());
        set_setting(&c, "config", "one").expect("set");
        set_setting(&c, "config", "two").expect("set");
        assert_eq!(
            get_setting(&c, "config").expect("get").as_deref(),
            Some("two")
        );
    }
}
