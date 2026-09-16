// The single owner of every event payload shape (NEW-ARCHITECTURE §1.4).
// The original emitted ad-hoc json!() blocks; these structs are the same JSON
// bytes, pinned by round-trip tests.

use fusion_core::types::Message;
use fusion_core::{EventSink, RunEvent};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
pub struct PhasePayload {
    pub conversation_id: i64,
    pub request_id: String,
    pub phase: String,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
pub struct StagePayload {
    pub conversation_id: i64,
    pub request_id: String,
    pub stage: String,
    pub worker: String,
    pub status: String,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
pub struct DeltaPayload {
    pub conversation_id: i64,
    pub request_id: String,
    pub text: String,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
pub struct DonePayload {
    pub conversation_id: i64,
    pub request_id: String,
    pub message: Message,
    pub user_message: Message,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
pub struct ErrorPayload {
    pub conversation_id: i64,
    pub request_id: String,
    pub message: String,
}

#[derive(Serialize, Deserialize, PartialEq, Debug, Clone)]
pub struct CancelledPayload {
    pub conversation_id: i64,
    pub request_id: String,
}

/// Bridges core RunEvents onto the Tauri event bus. Events remain app-wide
/// broadcasts (decision Q3); the frontend filters by conversation_id.
pub struct TauriSink(pub AppHandle);

impl EventSink for TauriSink {
    fn emit(&self, conversation_id: i64, request_id: &str, event: RunEvent) {
        let request_id = request_id.to_string();
        match event {
            RunEvent::Phase { phase } => {
                let _ = self.0.emit(
                    "chat:phase",
                    PhasePayload {
                        conversation_id,
                        request_id,
                        phase: phase.to_string(),
                    },
                );
            }
            RunEvent::Stage {
                stage,
                worker,
                status,
            } => {
                let _ = self.0.emit(
                    "fusion:stage",
                    StagePayload {
                        conversation_id,
                        request_id,
                        stage,
                        worker,
                        status,
                    },
                );
            }
            RunEvent::Delta { text } => {
                let _ = self.0.emit(
                    "chat:delta",
                    DeltaPayload {
                        conversation_id,
                        request_id,
                        text,
                    },
                );
            }
            RunEvent::Done {
                message,
                user_message,
            } => {
                let _ = self.0.emit(
                    "chat:done",
                    DonePayload {
                        conversation_id,
                        request_id,
                        message,
                        user_message,
                    },
                );
            }
            RunEvent::Error { message } => {
                let _ = self.0.emit(
                    "chat:error",
                    ErrorPayload {
                        conversation_id,
                        request_id,
                        message,
                    },
                );
            }
            RunEvent::Cancelled => {
                let _ = self.0.emit(
                    "chat:cancelled",
                    CancelledPayload {
                        conversation_id,
                        request_id,
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Golden: the exact JSON key sets the original frontend listens for.
    #[test]
    fn payload_shapes_round_trip() {
        let phase = PhasePayload {
            conversation_id: 1,
            request_id: "req-1-2".into(),
            phase: "panel".into(),
        };
        let v = serde_json::to_value(&phase).expect("json");
        assert_eq!(v["conversation_id"], 1);
        assert_eq!(v["request_id"], "req-1-2");
        assert_eq!(v["phase"], "panel");
        let back: PhasePayload = serde_json::from_value(v).expect("back");
        assert_eq!(back, phase);

        let stage = StagePayload {
            conversation_id: 1,
            request_id: "r".into(),
            stage: "judge".into(),
            worker: "glm".into(),
            status: "failed".into(),
        };
        let v = serde_json::to_value(&stage).expect("json");
        assert_eq!(
            v.as_object().map(|o| o.len()),
            Some(5),
            "stage payload must have exactly its five fields"
        );

        let done = DonePayload {
            conversation_id: 3,
            request_id: "r".into(),
            message: Message {
                id: 10,
                conversation_id: 3,
                role: "assistant".into(),
                worker_id: Some("fusion".into()),
                content: "text".into(),
                created_at: 5,
            },
            user_message: Message {
                id: 9,
                conversation_id: 3,
                role: "user".into(),
                worker_id: None,
                content: "q".into(),
                created_at: 4,
            },
        };
        let v = serde_json::to_value(&done).expect("json");
        assert_eq!(v["message"]["worker_id"], "fusion");
        assert_eq!(v["user_message"]["worker_id"], serde_json::Value::Null);
        let back: DonePayload = serde_json::from_value(v).expect("back");
        assert_eq!(back, done);
    }
}
