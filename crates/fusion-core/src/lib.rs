// Fusion domain logic. This crate has no I/O and no Tauri dependency: the
// pipeline, prompts, run lifecycle, and config rules live here behind the
// `Provider`, `Repo`, and `EventSink` traits so they are testable with mocks.

pub mod config;
pub mod error;
pub mod history;
pub mod ids;
pub mod limits;
pub mod pipeline;
pub mod prompts;
pub mod readiness;
pub mod run;
pub mod types;
pub mod ui_state;
pub mod workers;

use error::WorkerError;
use tokio_util::sync::CancellationToken;
use types::{Conversation, Folder, Message, PromptRequest, RunDetails, RunRecord};

/// Streamed-text sink. The explicit `for<'a>` keeps the chunk lifetime
/// higher-ranked through async_trait's expansion (which would otherwise pin
/// elided lifetimes to the whole call and reject short-lived chunks).
pub type OnDelta<'d> = dyn for<'a> FnMut(&'a str) + Send + 'd;

/// Sends one prompt to one worker. Implemented by `fusion-providers`; mocked
/// in tests. `on_delta` receives streamed text chunks (workers that cannot
/// stream call it once with the full text). Returns the complete text.
#[async_trait::async_trait]
pub trait Provider: Send + Sync {
    async fn send_prompt(
        &self,
        worker_id: &str,
        req: PromptRequest,
        on_delta: &mut OnDelta<'_>,
        cancel: &CancellationToken,
    ) -> Result<String, WorkerError>;
}

/// Ambient environment probes used by readiness checks. Implemented by
/// `fusion-providers` (keystore + CLI discovery); mocked in tests.
pub trait Environment: Send + Sync {
    fn secret_present(&self, account: &str) -> bool;
    fn claude_ambient(&self) -> bool;
    fn codex_available(&self) -> bool;
}

/// Persistence seam. Implemented by `fusion-store`'s actor; mocked in tests.
/// Errors are already human-readable strings at this boundary (the command
/// layer forwards them verbatim, matching the original `e.to_string()` shape).
#[async_trait::async_trait]
pub trait Repo: Send + Sync {
    async fn list_conversations(&self) -> Result<Vec<Conversation>, String>;
    async fn search_conversations(&self, query: String) -> Result<Vec<Conversation>, String>;
    async fn create_conversation(&self, title: String) -> Result<Conversation, String>;
    async fn rename_conversation(&self, id: i64, title: String) -> Result<(), String>;
    async fn delete_conversation(&self, id: i64) -> Result<(), String>;
    async fn touch_conversation(&self, id: i64) -> Result<(), String>;
    async fn set_conversation_folder(
        &self,
        conversation_id: i64,
        folder_id: Option<i64>,
    ) -> Result<(), String>;
    async fn list_folders(&self) -> Result<Vec<Folder>, String>;
    async fn create_folder(&self, name: String) -> Result<Folder, String>;
    async fn rename_folder(&self, id: i64, name: String) -> Result<(), String>;
    async fn delete_folder(&self, id: i64) -> Result<(), String>;
    async fn conversation_exists(&self, id: i64) -> Result<bool, String>;
    async fn get_messages(&self, conversation_id: i64) -> Result<Vec<Message>, String>;
    async fn insert_message(
        &self,
        conversation_id: i64,
        role: String,
        worker_id: Option<String>,
        content: String,
    ) -> Result<Message, String>;
    async fn delete_message(&self, id: i64) -> Result<(), String>;
    /// Persist-on-success: atomically insert the user message, auto-title the
    /// conversation when this is its first user message (first 48 chars,
    /// trimmed), insert the assistant reply and its optional fusion-run row, and
    /// touch the conversation. Returns (user_message, assistant_message).
    async fn persist_turn(
        &self,
        conversation_id: i64,
        user_content: String,
        worker_id: String,
        content: String,
        run: Option<RunRecord>,
    ) -> Result<(Message, Message), String>;
    async fn get_run_for_message(&self, message_id: i64) -> Result<Option<RunDetails>, String>;
    async fn get_setting(&self, key: String) -> Result<Option<String>, String>;
    async fn set_setting(&self, key: String, value: String) -> Result<(), String>;
}

/// Everything the run lifecycle tells the outside world. The app layer turns
/// these into Tauri events; tests collect them in a Vec.
#[derive(Debug, Clone, PartialEq)]
pub enum RunEvent {
    Phase {
        phase: &'static str,
    },
    Stage {
        stage: String,
        worker: String,
        status: String,
    },
    Delta {
        text: String,
    },
    Done {
        message: Message,
        user_message: Message,
    },
    Error {
        message: String,
    },
    Cancelled,
}

pub trait EventSink: Send + Sync {
    fn emit(&self, conversation_id: i64, request_id: &str, event: RunEvent);
}
