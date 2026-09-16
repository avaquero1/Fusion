// The store actor: one SQLite connection owned by one dedicated OS thread,
// jobs delivered over a channel, results returned over oneshots. This
// replaces the original `Mutex<Connection>` locked inside async tasks
// (REVIEW §5: blocking the runtime, poisoning cascades) — the async facade
// never blocks and there is no lock to poison.

use fusion_core::types::{Conversation, Folder, Message, RunDetails, RunRecord};
use fusion_core::Repo;
use rusqlite::Connection;
use std::path::Path;
use std::sync::mpsc;

use crate::{repo, schema};

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

#[derive(Clone)]
pub struct StoreHandle {
    tx: mpsc::Sender<Job>,
}

impl StoreHandle {
    /// Open (and migrate) the database in `dir`, then park the connection on
    /// its own thread.
    pub fn open(dir: &Path) -> Result<StoreHandle, String> {
        let conn = schema::open(dir).map_err(|e| e.to_string())?;
        Ok(Self::spawn(conn))
    }

    /// In-memory store (tests).
    pub fn open_in_memory() -> Result<StoreHandle, String> {
        let conn = schema::open_in_memory().map_err(|e| e.to_string())?;
        Ok(Self::spawn(conn))
    }

    fn spawn(mut conn: Connection) -> StoreHandle {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("fusion-store".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job(&mut conn);
                }
            })
            .ok();
        StoreHandle { tx }
    }

    /// Run a closure on the store thread and await its result.
    async fn call<R, F>(&self, f: F) -> Result<R, String>
    where
        R: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<R, rusqlite::Error> + Send + 'static,
    {
        let (done, wait) = tokio::sync::oneshot::channel();
        self.tx
            .send(Box::new(move |conn| {
                let _ = done.send(f(conn).map_err(|e| e.to_string()));
            }))
            .map_err(|_| "store thread stopped".to_string())?;
        wait.await.map_err(|_| "store thread stopped".to_string())?
    }
}

#[async_trait::async_trait]
impl Repo for StoreHandle {
    async fn list_conversations(&self) -> Result<Vec<Conversation>, String> {
        self.call(|c| repo::list_conversations(c)).await
    }
    async fn search_conversations(&self, query: String) -> Result<Vec<Conversation>, String> {
        self.call(move |c| repo::search_conversations(c, &query))
            .await
    }
    async fn create_conversation(&self, title: String) -> Result<Conversation, String> {
        self.call(move |c| repo::create_conversation(c, &title))
            .await
    }
    async fn rename_conversation(&self, id: i64, title: String) -> Result<(), String> {
        self.call(move |c| repo::rename_conversation(c, id, &title))
            .await
    }
    async fn delete_conversation(&self, id: i64) -> Result<(), String> {
        self.call(move |c| repo::delete_conversation(c, id)).await
    }
    async fn touch_conversation(&self, id: i64) -> Result<(), String> {
        self.call(move |c| repo::touch_conversation(c, id)).await
    }
    async fn set_conversation_folder(
        &self,
        conversation_id: i64,
        folder_id: Option<i64>,
    ) -> Result<(), String> {
        self.call(move |c| repo::set_conversation_folder(c, conversation_id, folder_id))
            .await
    }
    async fn list_folders(&self) -> Result<Vec<Folder>, String> {
        self.call(|c| repo::list_folders(c)).await
    }
    async fn create_folder(&self, name: String) -> Result<Folder, String> {
        self.call(move |c| repo::create_folder(c, &name)).await
    }
    async fn rename_folder(&self, id: i64, name: String) -> Result<(), String> {
        self.call(move |c| repo::rename_folder(c, id, &name)).await
    }
    async fn delete_folder(&self, id: i64) -> Result<(), String> {
        self.call(move |c| repo::delete_folder(c, id)).await
    }
    async fn conversation_exists(&self, id: i64) -> Result<bool, String> {
        self.call(move |c| repo::conversation_exists(c, id)).await
    }
    async fn get_messages(&self, conversation_id: i64) -> Result<Vec<Message>, String> {
        self.call(move |c| repo::get_messages(c, conversation_id))
            .await
    }
    async fn insert_message(
        &self,
        conversation_id: i64,
        role: String,
        worker_id: Option<String>,
        content: String,
    ) -> Result<Message, String> {
        self.call(move |c| {
            repo::insert_message(c, conversation_id, &role, worker_id.as_deref(), &content)
        })
        .await
    }
    async fn delete_message(&self, id: i64) -> Result<(), String> {
        self.call(move |c| repo::delete_message(c, id)).await
    }
    async fn persist_turn(
        &self,
        conversation_id: i64,
        user_content: String,
        worker_id: String,
        content: String,
        run: Option<RunRecord>,
    ) -> Result<(Message, Message), String> {
        self.call(move |c| {
            repo::persist_turn(
                c,
                conversation_id,
                &user_content,
                &worker_id,
                &content,
                run.as_ref(),
            )
        })
        .await
    }
    async fn get_run_for_message(&self, message_id: i64) -> Result<Option<RunDetails>, String> {
        self.call(move |c| repo::get_run_for_message(c, message_id))
            .await
    }
    async fn get_setting(&self, key: String) -> Result<Option<String>, String> {
        self.call(move |c| repo::get_setting(c, &key)).await
    }
    async fn set_setting(&self, key: String, value: String) -> Result<(), String> {
        self.call(move |c| repo::set_setting(c, &key, &value)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn async_facade_roundtrip() {
        let store = StoreHandle::open_in_memory().expect("open");
        let conv = store
            .create_conversation("New chat".into())
            .await
            .expect("create");
        store
            .insert_message(conv.id, "user".into(), None, "hello".into())
            .await
            .expect("insert");
        let msgs = store.get_messages(conv.id).await.expect("get");
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].content, "hello");
        store
            .set_setting("config".into(), "{}".into())
            .await
            .expect("set");
        assert_eq!(
            store
                .get_setting("config".into())
                .await
                .expect("get")
                .as_deref(),
            Some("{}")
        );
    }

    #[tokio::test]
    async fn persist_turn_and_exists_through_the_facade() {
        let store = StoreHandle::open_in_memory().expect("open");
        assert!(!store.conversation_exists(1).await.expect("exists"));
        let conv = store
            .create_conversation("New chat".into())
            .await
            .expect("create");
        assert!(store.conversation_exists(conv.id).await.expect("exists"));
        let (user, reply) = store
            .persist_turn(
                conv.id,
                "hello there".into(),
                "claude".into(),
                "hi".into(),
                None,
            )
            .await
            .expect("turn");
        assert_eq!(user.role, "user");
        assert_eq!(reply.worker_id.as_deref(), Some("claude"));
        let msgs = store.get_messages(conv.id).await.expect("get");
        assert_eq!(msgs.len(), 2);
        let titled = store.list_conversations().await.expect("list");
        assert_eq!(titled[0].title, "hello there");
        // Errors cross the seam as strings.
        let err = store
            .persist_turn(conv.id + 1, "q".into(), "claude".into(), "a".into(), None)
            .await;
        assert!(err.is_err());
    }

    #[tokio::test]
    async fn concurrent_calls_are_serialized_safely() {
        let store = StoreHandle::open_in_memory().expect("open");
        let conv = store.create_conversation("c".into()).await.expect("create");
        let mut handles = Vec::new();
        for i in 0..20 {
            let s = store.clone();
            handles.push(tokio::spawn(async move {
                s.insert_message(conv.id, "user".into(), None, format!("m{}", i))
                    .await
            }));
        }
        for h in handles {
            h.await.expect("join").expect("insert");
        }
        assert_eq!(store.get_messages(conv.id).await.expect("get").len(), 20);
    }
}
