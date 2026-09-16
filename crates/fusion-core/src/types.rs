// Domain records shared across crates. Field names and JSON shapes must stay
// byte-compatible with the original frontend contract (REVIEW.md §3.1).

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Conversation {
    pub id: i64,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub folder_id: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Folder {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Message {
    pub id: i64,
    pub conversation_id: i64,
    pub role: String,
    pub worker_id: Option<String>,
    pub content: String,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ChatMessage {
    pub role: String, // "user" | "assistant"
    pub content: String,
}

pub struct PromptRequest {
    pub system: String,
    pub messages: Vec<ChatMessage>,
    pub model: String,
}

/// A fusion run to persist alongside its assistant message.
#[derive(Clone, Debug)]
pub struct RunRecord {
    pub panel_json: String,
    pub judge_worker: Option<String>,
    pub synth_worker: String,
    pub drafts_json: String,
    pub judge_analysis: Option<String>,
    pub status: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct RunDetails {
    pub id: i64,
    pub message_id: Option<i64>,
    pub panel: serde_json::Value,
    pub judge_worker: Option<String>,
    pub synth_worker: String,
    pub drafts: serde_json::Value,
    pub judge_analysis: Option<String>,
    pub status: String,
    pub created_at: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct WorkerInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// Which credential the worker needs: keystore account name, or "codex"
    /// for ambient Codex CLI sign-in.
    pub needs: &'static str,
    pub default_model: &'static str,
}
