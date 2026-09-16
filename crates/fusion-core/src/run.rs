// RunService: the run lifecycle owner (NEW-ARCHITECTURE §1.2).
//   - atomic slot reservation (one live run per conversation)
//   - CancellationToken instead of a polled flag
//   - one config snapshot per run (the preflighted cast IS the running cast)
//   - LiveState mirror of everything emitted, served via live_snapshot
//   - drop-guard cleanup: the slot is freed on every exit path, panics included
//   - persist-on-success choreography: nothing is written while the reply is
//     in flight; the user message, the assistant reply and its run row commit
//     together in ONE transaction only after the provider succeeds, so an
//     error or a cancel has nothing to delete
//   - input limits: message length, request-id shape, stored-config validity

use crate::config::{AppConfig, CONFIG_KEY};
use crate::error::WorkerError;
use crate::limits::{MESSAGE_CHAR_CAP, REQUEST_ID_MAX_LEN};
use crate::pipeline::{self, Cast};
use crate::types::{ChatMessage, PromptRequest, RunRecord};
use crate::{
    history, ids, prompts, readiness, workers, Environment, EventSink, Provider, Repo, RunEvent,
};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

#[derive(Serialize, Clone, Debug, Default)]
pub struct LiveState {
    pub phase: Option<String>,
    pub text: String,
    pub warnings: Vec<String>,
}

/// What a rejoining frontend needs to rebuild the in-flight bubble.
#[derive(Serialize, Clone, Debug)]
pub struct LiveSnapshot {
    pub request_id: String,
    pub fused: bool,
    pub phase: Option<String>,
    pub text: String,
    pub warnings: Vec<String>,
    pub started_at: i64,
}

struct RunHandle {
    request_id: String,
    token: CancellationToken,
    live: Arc<Mutex<LiveState>>,
    fused: bool,
    started_at: i64,
}

pub struct RunService {
    repo: Arc<dyn Repo>,
    provider: Arc<dyn Provider>,
    env: Arc<dyn Environment>,
    events: Arc<dyn EventSink>,
    runs: Mutex<HashMap<i64, RunHandle>>,
}

/// Frees the conversation slot no matter how the run task exits.
struct SlotGuard {
    service: Arc<RunService>,
    conversation_id: i64,
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        if let Ok(mut runs) = self.service.runs.lock() {
            runs.remove(&self.conversation_id);
        }
    }
}

impl RunService {
    pub fn new(
        repo: Arc<dyn Repo>,
        provider: Arc<dyn Provider>,
        env: Arc<dyn Environment>,
        events: Arc<dyn EventSink>,
    ) -> Arc<Self> {
        Arc::new(RunService {
            repo,
            provider,
            env,
            events,
            runs: Mutex::new(HashMap::new()),
        })
    }

    pub async fn load_config(&self) -> AppConfig {
        // Original load_config swallowed db errors into defaults; preserved.
        // An invalid stored config is likewise replaced by defaults (see
        // AppConfig::from_stored).
        AppConfig::from_stored(
            self.repo
                .get_setting(CONFIG_KEY.into())
                .await
                .ok()
                .flatten(),
        )
    }

    /// Fold an event into the run's LiveState mirror, then emit it.
    fn emit_folded(&self, conversation_id: i64, request_id: &str, event: RunEvent) {
        if let Ok(runs) = self.runs.lock() {
            if let Some(handle) = runs.get(&conversation_id) {
                if handle.request_id == request_id {
                    if let Ok(mut live) = handle.live.lock() {
                        match &event {
                            RunEvent::Phase { phase } => live.phase = Some((*phase).to_string()),
                            RunEvent::Delta { text } => live.text.push_str(text),
                            RunEvent::Stage {
                                stage,
                                worker,
                                status,
                            } if status == "failed" => {
                                let name = workers::display_name(worker);
                                let warning = match stage.as_str() {
                                    "panel" => format!("{} dropped out of the panel", name),
                                    "judge" => format!(
                                        "The judge ({}) failed — drafts go forward unweighed",
                                        name
                                    ),
                                    _ => format!("{} (synthesizer) failed", name),
                                };
                                if !live.warnings.contains(&warning) {
                                    live.warnings.push(warning);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        self.events.emit(conversation_id, request_id, event);
    }

    /// Accept a message: validate the input, preflight the cast, reserve the
    /// slot, build the history window, spawn the reply task. Returns the
    /// request id immediately. Nothing is persisted until the reply succeeds.
    pub async fn send_message(
        self: &Arc<Self>,
        conversation_id: i64,
        content: String,
        request_id: Option<String>,
    ) -> Result<String, String> {
        let content = content.trim().to_string();
        if content.is_empty() {
            return Err("empty message".into());
        }
        if content.chars().count() > MESSAGE_CHAR_CAP {
            return Err(format!(
                "message is too long (maximum {} characters)",
                MESSAGE_CHAR_CAP
            ));
        }

        // The frontend generates `req-<conversation>-<uuid>` so its live
        // bubble exists before the first delta can arrive; a caller without
        // one gets a server-side id.
        let request_id = match request_id {
            Some(id) => {
                if id.len() > REQUEST_ID_MAX_LEN || !id.starts_with("req-") {
                    return Err("invalid request id".into());
                }
                id
            }
            None => ids::request_id(conversation_id),
        };

        // One snapshot; the preflighted cast is the cast that runs.
        let config = self.load_config().await;
        config.validate()?;

        // Pre-flight: every cast member must be ready BEFORE the run starts. A
        // panel must never silently shrink — a missing connection fails loud.
        // This is the same computation the UI gates on, so the disabled-state
        // shown to the user and the error raised here can never disagree.
        let readiness = readiness::compute(&config, self.env.as_ref());
        if !readiness.can_send {
            return Err(format!(
                "Not connected: {}. Connect them in Settings or take them out of the cast — Fusion won't run a diminished panel silently.",
                readiness.missing.join(", ")
            ));
        }

        let fused = config.fuse && !config.panel.is_empty();

        // Atomic slot reservation (one live run per conversation).
        {
            let mut runs = self
                .runs
                .lock()
                .map_err(|_| "run registry poisoned".to_string())?;
            if runs.contains_key(&conversation_id) {
                return Err("a reply is already in progress for this conversation".into());
            }
            runs.insert(
                conversation_id,
                RunHandle {
                    request_id: request_id.clone(),
                    token: CancellationToken::new(),
                    live: Arc::new(Mutex::new(LiveState {
                        phase: fused.then(|| "panel".to_string()),
                        ..LiveState::default()
                    })),
                    fused,
                    started_at: ids::now_ms(),
                },
            );
        }
        let token = self
            .runs
            .lock()
            .ok()
            .and_then(|runs| runs.get(&conversation_id).map(|h| h.token.clone()))
            .unwrap_or_default();

        // Build the history window without persisting anything. Any failure
        // here must release the slot.
        let prep = self.prepare_turn(conversation_id, &content).await;
        let history = match prep {
            Ok(v) => v,
            Err(e) => {
                if let Ok(mut runs) = self.runs.lock() {
                    runs.remove(&conversation_id);
                }
                return Err(e);
            }
        };

        let service = Arc::clone(self);
        let req = request_id.clone();
        tokio::spawn(async move {
            // The guard frees the slot on every exit path, panics included.
            let _guard = SlotGuard {
                service: Arc::clone(&service),
                conversation_id,
            };
            let outcome = service
                .run_reply(&config, conversation_id, &req, &history, &token)
                .await;
            service
                .settle(conversation_id, &req, content, outcome)
                .await;
        });

        Ok(request_id)
    }

    /// Build the history window for a turn. Nothing is written here: the
    /// user message is committed together with the reply in `settle`.
    async fn prepare_turn(
        &self,
        conversation_id: i64,
        content: &str,
    ) -> Result<Vec<ChatMessage>, String> {
        if !self.repo.conversation_exists(conversation_id).await? {
            return Err("conversation not found".into());
        }
        let messages = self.repo.get_messages(conversation_id).await?;
        Ok(history::window(&messages, content))
    }

    async fn run_reply(
        self: &Arc<Self>,
        config: &AppConfig,
        conversation_id: i64,
        request_id: &str,
        hist: &[ChatMessage],
        token: &CancellationToken,
    ) -> Result<(String, String, Option<RunRecord>), WorkerError> {
        if config.fuse && !config.panel.is_empty() {
            // Fused reply: phase words + one streamed reply.
            self.emit_folded(
                conversation_id,
                request_id,
                RunEvent::Phase { phase: "panel" },
            );
            let cast = Cast {
                panel: config.panel.clone(),
                judge: config.judge.clone(),
                synth: config.synth.clone(),
            };
            let seen_judge = AtomicBool::new(false);
            let seen_synth = AtomicBool::new(false);
            let stage_service = Arc::clone(self);
            let stage_req = request_id.to_string();
            let on_stage = move |stage: &str, worker: &str, status: &str| {
                stage_service.emit_folded(
                    conversation_id,
                    &stage_req,
                    RunEvent::Stage {
                        stage: stage.to_string(),
                        worker: worker.to_string(),
                        status: status.to_string(),
                    },
                );
                if stage == "judge"
                    && status == "active"
                    && !seen_judge.swap(true, Ordering::Relaxed)
                {
                    stage_service.emit_folded(
                        conversation_id,
                        &stage_req,
                        RunEvent::Phase { phase: "judge" },
                    );
                }
                if stage == "synth"
                    && status == "active"
                    && !seen_synth.swap(true, Ordering::Relaxed)
                {
                    stage_service.emit_folded(
                        conversation_id,
                        &stage_req,
                        RunEvent::Phase { phase: "synth" },
                    );
                }
            };
            let delta_service = Arc::clone(self);
            let delta_req = request_id.to_string();
            let mut on_delta = move |text: &str| {
                delta_service.emit_folded(
                    conversation_id,
                    &delta_req,
                    RunEvent::Delta {
                        text: text.to_string(),
                    },
                );
            };
            let model_config = config.clone();
            let model_for = move |id: &str| model_config.model_for(id);

            let result = pipeline::run_fusion(
                self.provider.as_ref(),
                &cast,
                hist,
                &model_for,
                &on_stage,
                &mut on_delta,
                token,
            )
            .await?;

            let panel_json = serde_json::to_string(&result.panel).unwrap_or_else(|_| "[]".into());
            let drafts_json = serde_json::to_string(&result.drafts).unwrap_or_else(|_| "[]".into());
            Ok((
                "fusion".to_string(),
                result.final_text,
                Some(RunRecord {
                    panel_json,
                    judge_worker: cast.judge.clone(),
                    synth_worker: cast.synth.clone(),
                    drafts_json,
                    judge_analysis: result.judge_analysis,
                    status: "complete".into(),
                }),
            ))
        } else {
            // Single-worker chat with live streaming.
            let worker_id = config.chat_worker.clone();
            let delta_service = Arc::clone(self);
            let delta_req = request_id.to_string();
            let mut on_delta = move |text: &str| {
                delta_service.emit_folded(
                    conversation_id,
                    &delta_req,
                    RunEvent::Delta {
                        text: text.to_string(),
                    },
                );
            };
            let text = self
                .provider
                .send_prompt(
                    &worker_id,
                    PromptRequest {
                        system: prompts::BRAINSTORM_PREAMBLE.to_string(),
                        messages: hist.to_vec(),
                        model: config.model_for(&worker_id),
                    },
                    &mut on_delta,
                    token,
                )
                .await?;
            Ok((worker_id, text, None))
        }
    }

    /// Persist-on-success: the user message, the reply and its run row commit
    /// together only now. On error or cancel nothing was written, so there is
    /// nothing to delete (the composer restores the draft).
    async fn settle(
        &self,
        conversation_id: i64,
        request_id: &str,
        user_content: String,
        result: Result<(String, String, Option<RunRecord>), WorkerError>,
    ) {
        match result {
            Ok((worker_id, text, run)) => {
                match self
                    .repo
                    .persist_turn(conversation_id, user_content, worker_id, text, run)
                    .await
                {
                    Ok((user_message, message)) => self.emit_folded(
                        conversation_id,
                        request_id,
                        RunEvent::Done {
                            message,
                            user_message,
                        },
                    ),
                    Err(e) => self.emit_folded(
                        conversation_id,
                        request_id,
                        RunEvent::Error {
                            message: format!("failed to save reply: {}", e),
                        },
                    ),
                }
            }
            Err(WorkerError::Cancelled) => {
                self.emit_folded(conversation_id, request_id, RunEvent::Cancelled);
            }
            Err(e) => {
                self.emit_folded(
                    conversation_id,
                    request_id,
                    RunEvent::Error {
                        message: e.to_string(),
                    },
                );
            }
        }
    }

    /// Readiness of the configured cast, computed with the injected
    /// environment (so tests and the app agree).
    pub fn readiness(&self, config: &AppConfig) -> readiness::Readiness {
        readiness::compute(config, self.env.as_ref())
    }

    /// Cancel the live run for a conversation (no-op when idle).
    pub fn cancel(&self, conversation_id: i64) {
        if let Ok(runs) = self.runs.lock() {
            if let Some(handle) = runs.get(&conversation_id) {
                handle.token.cancel();
            }
        }
    }

    /// Authoritative in-flight state for frontend resync (new command).
    pub fn live_snapshot(&self, conversation_id: i64) -> Option<LiveSnapshot> {
        let runs = self.runs.lock().ok()?;
        let handle = runs.get(&conversation_id)?;
        let live = handle.live.lock().ok()?;
        Some(LiveSnapshot {
            request_id: handle.request_id.clone(),
            fused: handle.fused,
            phase: live.phase.clone(),
            text: live.text.clone(),
            warnings: live.warnings.clone(),
            started_at: handle.started_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Conversation, Folder, Message, RunDetails};
    use std::sync::Mutex as StdMutex;
    use tokio::sync::mpsc;

    // ---------- mocks ----------

    #[derive(Default)]
    struct MemRepo {
        messages: StdMutex<Vec<Message>>,
        settings: StdMutex<HashMap<String, String>>,
        next_id: StdMutex<i64>,
        titles: StdMutex<Vec<String>>,
        fail_persist: bool,
        /// Simulate a conversation id that is not in the database.
        missing_conversation: bool,
    }

    impl MemRepo {
        fn bump(&self) -> i64 {
            let mut id = self.next_id.lock().expect("lock");
            *id += 1;
            *id
        }
    }

    #[async_trait::async_trait]
    impl Repo for MemRepo {
        async fn list_conversations(&self) -> Result<Vec<Conversation>, String> {
            Ok(vec![])
        }
        async fn search_conversations(&self, _q: String) -> Result<Vec<Conversation>, String> {
            Ok(vec![])
        }
        async fn create_conversation(&self, _t: String) -> Result<Conversation, String> {
            Err("unused".into())
        }
        async fn rename_conversation(&self, _id: i64, title: String) -> Result<(), String> {
            self.titles.lock().expect("lock").push(title);
            Ok(())
        }
        async fn delete_conversation(&self, _id: i64) -> Result<(), String> {
            Ok(())
        }
        async fn touch_conversation(&self, _id: i64) -> Result<(), String> {
            Ok(())
        }
        async fn set_conversation_folder(&self, _c: i64, _f: Option<i64>) -> Result<(), String> {
            Ok(())
        }
        async fn list_folders(&self) -> Result<Vec<Folder>, String> {
            Ok(vec![])
        }
        async fn create_folder(&self, _n: String) -> Result<Folder, String> {
            Err("unused".into())
        }
        async fn rename_folder(&self, _id: i64, _n: String) -> Result<(), String> {
            Ok(())
        }
        async fn delete_folder(&self, _id: i64) -> Result<(), String> {
            Ok(())
        }
        async fn conversation_exists(&self, _id: i64) -> Result<bool, String> {
            Ok(!self.missing_conversation)
        }
        async fn get_messages(&self, conversation_id: i64) -> Result<Vec<Message>, String> {
            Ok(self
                .messages
                .lock()
                .expect("lock")
                .iter()
                .filter(|m| m.conversation_id == conversation_id)
                .cloned()
                .collect())
        }
        async fn insert_message(
            &self,
            conversation_id: i64,
            role: String,
            worker_id: Option<String>,
            content: String,
        ) -> Result<Message, String> {
            let msg = Message {
                id: self.bump(),
                conversation_id,
                role,
                worker_id,
                content,
                created_at: 0,
            };
            self.messages.lock().expect("lock").push(msg.clone());
            Ok(msg)
        }
        async fn delete_message(&self, id: i64) -> Result<(), String> {
            self.messages.lock().expect("lock").retain(|m| m.id != id);
            Ok(())
        }
        async fn persist_turn(
            &self,
            conversation_id: i64,
            user_content: String,
            worker_id: String,
            content: String,
            _run: Option<RunRecord>,
        ) -> Result<(Message, Message), String> {
            if self.fail_persist {
                return Err("disk full".into());
            }
            let first_user = !self
                .messages
                .lock()
                .expect("lock")
                .iter()
                .any(|m| m.conversation_id == conversation_id && m.role == "user");
            let user_message = self
                .insert_message(conversation_id, "user".into(), None, user_content.clone())
                .await?;
            if first_user {
                let title: String = user_content.chars().take(48).collect();
                let title = title.trim().to_string();
                self.titles.lock().expect("lock").push(title);
            }
            let message = self
                .insert_message(
                    conversation_id,
                    "assistant".into(),
                    Some(worker_id),
                    content,
                )
                .await?;
            Ok((user_message, message))
        }
        async fn get_run_for_message(&self, _m: i64) -> Result<Option<RunDetails>, String> {
            Ok(None)
        }
        async fn get_setting(&self, key: String) -> Result<Option<String>, String> {
            Ok(self.settings.lock().expect("lock").get(&key).cloned())
        }
        async fn set_setting(&self, key: String, value: String) -> Result<(), String> {
            self.settings.lock().expect("lock").insert(key, value);
            Ok(())
        }
    }

    enum Script {
        Reply(String),
        Fail(WorkerError),
        /// Wait for the token, then return Cancelled.
        BlockUntilCancel,
        Panic,
    }

    struct ScriptedProvider(Script);

    #[async_trait::async_trait]
    impl Provider for ScriptedProvider {
        async fn send_prompt(
            &self,
            _worker_id: &str,
            _req: PromptRequest,
            on_delta: &mut crate::OnDelta<'_>,
            cancel: &CancellationToken,
        ) -> Result<String, WorkerError> {
            match &self.0 {
                Script::Reply(text) => {
                    on_delta(text);
                    Ok(text.clone())
                }
                Script::Fail(e) => Err(e.clone()),
                Script::BlockUntilCancel => {
                    cancel.cancelled().await;
                    Err(WorkerError::Cancelled)
                }
                Script::Panic => panic!("provider exploded"),
            }
        }
    }

    struct ReadyEnv;
    impl Environment for ReadyEnv {
        fn secret_present(&self, _a: &str) -> bool {
            true
        }
        fn claude_ambient(&self) -> bool {
            true
        }
        fn codex_available(&self) -> bool {
            true
        }
    }

    struct NotReadyEnv;
    impl Environment for NotReadyEnv {
        fn secret_present(&self, _a: &str) -> bool {
            false
        }
        fn claude_ambient(&self) -> bool {
            false
        }
        fn codex_available(&self) -> bool {
            false
        }
    }

    struct ChannelSink(mpsc::UnboundedSender<(i64, String, RunEvent)>);
    impl EventSink for ChannelSink {
        fn emit(&self, conversation_id: i64, request_id: &str, event: RunEvent) {
            let _ = self
                .0
                .send((conversation_id, request_id.to_string(), event));
        }
    }

    type EventRx = mpsc::UnboundedReceiver<(i64, String, RunEvent)>;

    fn service(
        script: Script,
        env: Arc<dyn Environment>,
    ) -> (Arc<RunService>, Arc<MemRepo>, EventRx) {
        let repo = Arc::new(MemRepo::default());
        let (tx, rx) = mpsc::unbounded_channel();
        let svc = RunService::new(
            repo.clone(),
            Arc::new(ScriptedProvider(script)),
            env,
            Arc::new(ChannelSink(tx)),
        );
        (svc, repo, rx)
    }

    async fn next_event(rx: &mut EventRx) -> (i64, String, RunEvent) {
        tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .expect("event timeout")
            .expect("channel open")
    }

    async fn next_terminal(rx: &mut EventRx) -> RunEvent {
        loop {
            let (_, _, ev) = next_event(rx).await;
            match ev {
                RunEvent::Done { .. } | RunEvent::Error { .. } | RunEvent::Cancelled => return ev,
                _ => continue,
            }
        }
    }

    #[tokio::test]
    async fn solo_happy_path_persists_and_emits_done() {
        let (svc, repo, mut rx) = service(Script::Reply("hello!".into()), Arc::new(ReadyEnv));
        let req = svc
            .send_message(1, "  hi there  ".into(), None)
            .await
            .expect("accepted");
        assert!(req.starts_with("req-1-"));
        match next_terminal(&mut rx).await {
            RunEvent::Done {
                message,
                user_message,
            } => {
                assert_eq!(message.content, "hello!");
                assert_eq!(message.worker_id.as_deref(), Some("claude"));
                assert_eq!(user_message.content, "hi there"); // trimmed
                assert_eq!(user_message.role, "user");
            }
            other => panic!("expected Done, got {:?}", other),
        }
        // User + assistant messages persisted together; slot freed.
        assert_eq!(repo.get_messages(1).await.expect("msgs").len(), 2);
        assert!(svc.live_snapshot(1).is_none());
        // Auto-title from first user message.
        assert_eq!(repo.titles.lock().expect("lock").as_slice(), ["hi there"]);
    }

    #[tokio::test]
    async fn empty_message_rejected() {
        let (svc, _, _) = service(Script::Reply("x".into()), Arc::new(ReadyEnv));
        assert_eq!(
            svc.send_message(1, "   ".into(), None).await,
            Err("empty message".into())
        );
    }

    #[tokio::test]
    async fn oversized_message_rejected() {
        let (svc, _, _) = service(Script::Reply("x".into()), Arc::new(ReadyEnv));
        let content = "x".repeat(MESSAGE_CHAR_CAP + 1);
        assert_eq!(
            svc.send_message(1, content, None).await,
            Err(format!(
                "message is too long (maximum {} characters)",
                MESSAGE_CHAR_CAP
            ))
        );
        // Exactly at the cap is accepted.
        let content = "x".repeat(MESSAGE_CHAR_CAP);
        assert!(svc.send_message(1, content, None).await.is_ok());
    }

    #[tokio::test]
    async fn client_request_id_is_used_and_validated() {
        let (svc, _, mut rx) = service(Script::Reply("ok".into()), Arc::new(ReadyEnv));
        let accepted = svc
            .send_message(1, "hi".into(), Some("req-1-client-uuid".into()))
            .await
            .expect("accepted");
        assert_eq!(accepted, "req-1-client-uuid");
        // Every event carries the client's id, so the bubble it created
        // before invoking matches the stream it receives.
        loop {
            let (_, req, ev) = next_event(&mut rx).await;
            assert_eq!(req, "req-1-client-uuid");
            if matches!(ev, RunEvent::Done { .. }) {
                break;
            }
        }

        assert_eq!(
            svc.send_message(1, "hi".into(), Some("bad".into())).await,
            Err("invalid request id".into())
        );

        let too_long = format!("req-{}", "x".repeat(REQUEST_ID_MAX_LEN - 3));
        assert_eq!(too_long.len(), REQUEST_ID_MAX_LEN + 1);
        assert_eq!(
            svc.send_message(1, "hi".into(), Some(too_long)).await,
            Err("invalid request id".into())
        );

        // Exactly at the cap is accepted.
        let id = format!("req-{}", "x".repeat(REQUEST_ID_MAX_LEN - 4));
        assert_eq!(id.len(), REQUEST_ID_MAX_LEN);
        let accepted = svc.send_message(2, "hi".into(), Some(id.clone())).await;
        assert_eq!(accepted, Ok(id));
    }

    #[tokio::test]
    async fn preflight_failure_message_exact() {
        let (svc, _, _) = service(Script::Reply("x".into()), Arc::new(NotReadyEnv));
        let err = svc
            .send_message(1, "hi".into(), None)
            .await
            .expect_err("must fail");
        assert_eq!(
            err,
            "Not connected: Claude. Connect them in Settings or take them out of the cast — Fusion won't run a diminished panel silently."
        );
    }

    #[tokio::test]
    async fn unknown_conversation_is_rejected() {
        let repo = Arc::new(MemRepo {
            missing_conversation: true,
            ..MemRepo::default()
        });
        let (tx, _rx) = mpsc::unbounded_channel();
        let svc = RunService::new(
            repo.clone(),
            Arc::new(ScriptedProvider(Script::Reply("ok".into()))),
            Arc::new(ReadyEnv),
            Arc::new(ChannelSink(tx)),
        );
        assert_eq!(
            svc.send_message(5, "hi".into(), None).await,
            Err("conversation not found".into())
        );
        // The slot was released and nothing was written.
        assert!(svc.live_snapshot(5).is_none());
        assert!(repo.get_messages(5).await.expect("msgs").is_empty());
    }

    #[tokio::test]
    async fn invalid_stored_config_is_replaced_by_defaults_so_the_send_proceeds() {
        let repo = Arc::new(MemRepo::default());
        // A hand-edited config with an empty panel fails validation; the
        // service must not be wedged by it.
        let cfg = AppConfig {
            fuse: true,
            panel: vec![],
            chat_worker: "minimax".into(),
            ..AppConfig::default()
        };
        repo.set_setting(
            CONFIG_KEY.into(),
            serde_json::to_string(&cfg).expect("json"),
        )
        .await
        .expect("set");
        let (tx, mut rx) = mpsc::unbounded_channel();
        let svc = RunService::new(
            repo.clone(),
            Arc::new(ScriptedProvider(Script::Reply("default cast".into()))),
            Arc::new(ReadyEnv),
            Arc::new(ChannelSink(tx)),
        );
        assert_eq!(svc.load_config().await.chat_worker, "claude");
        svc.send_message(4, "hello".into(), None)
            .await
            .expect("accepted");
        match next_terminal(&mut rx).await {
            RunEvent::Done { message, .. } => {
                // Default cast: fuse off, solo Claude — not the stored minimax.
                assert_eq!(message.worker_id.as_deref(), Some("claude"));
                assert_eq!(message.content, "default cast");
            }
            other => panic!("expected Done, got {:?}", other),
        }
    }

    #[tokio::test]
    async fn second_send_is_busy_and_cancel_persists_nothing() {
        let (svc, repo, mut rx) = service(Script::BlockUntilCancel, Arc::new(ReadyEnv));
        svc.send_message(1, "first".into(), None)
            .await
            .expect("accepted");
        let err = svc
            .send_message(1, "second".into(), None)
            .await
            .expect_err("busy");
        assert_eq!(err, "a reply is already in progress for this conversation");

        svc.cancel(1);
        assert!(matches!(next_terminal(&mut rx).await, RunEvent::Cancelled));
        // Persist-on-success: a cancelled run never wrote its user message.
        assert!(repo.get_messages(1).await.expect("msgs").is_empty());
        assert!(svc.live_snapshot(1).is_none());
        // Slot freed — a new send is accepted.
        svc.send_message(1, "third".into(), None)
            .await
            .expect("slot free after cancel");
    }

    #[tokio::test]
    async fn worker_error_persists_nothing_and_emits_error() {
        let (svc, repo, mut rx) = service(
            Script::Fail(WorkerError::Provider("model melted".into())),
            Arc::new(ReadyEnv),
        );
        svc.send_message(7, "hi".into(), None)
            .await
            .expect("accepted");
        match next_terminal(&mut rx).await {
            RunEvent::Error { message } => assert_eq!(message, "Provider error — model melted"),
            other => panic!("expected Error, got {:?}", other),
        }
        assert!(repo.get_messages(7).await.expect("msgs").is_empty());
        assert!(repo.titles.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn persist_failure_leaves_nothing_behind() {
        let repo = Arc::new(MemRepo {
            fail_persist: true,
            ..MemRepo::default()
        });
        let (tx, mut rx) = mpsc::unbounded_channel();
        let svc = RunService::new(
            repo.clone(),
            Arc::new(ScriptedProvider(Script::Reply("ok".into()))),
            Arc::new(ReadyEnv),
            Arc::new(ChannelSink(tx)),
        );
        svc.send_message(1, "hi".into(), None)
            .await
            .expect("accepted");
        match next_terminal(&mut rx).await {
            RunEvent::Error { message } => {
                assert_eq!(message, "failed to save reply: disk full")
            }
            other => panic!("expected Error, got {:?}", other),
        }
        // Nothing persisted on failure: the turn is all-or-nothing.
        assert!(repo.get_messages(1).await.expect("msgs").is_empty());
    }

    #[tokio::test]
    async fn panicking_provider_still_frees_the_slot() {
        let (svc, _, _rx) = service(Script::Panic, Arc::new(ReadyEnv));
        svc.send_message(3, "boom".into(), None)
            .await
            .expect("accepted");
        // Wait for the spawned task to die.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        // Fixes REVIEW §5.8: the conversation is not wedged.
        let again = svc.send_message(3, "alive?".into(), None).await;
        assert!(
            again.is_ok(),
            "slot must be free after a panic, got {:?}",
            again
        );
    }

    #[tokio::test]
    async fn live_snapshot_mirrors_streamed_text() {
        let (svc, _, mut rx) = service(Script::BlockUntilCancel, Arc::new(ReadyEnv));
        svc.send_message(9, "stream me".into(), None)
            .await
            .expect("accepted");
        let snap = svc.live_snapshot(9).expect("live run visible");
        assert!(snap.request_id.starts_with("req-9-"));
        assert!(!snap.fused);
        svc.cancel(9);
        assert!(matches!(next_terminal(&mut rx).await, RunEvent::Cancelled));
        assert!(svc.live_snapshot(9).is_none());
    }

    #[tokio::test]
    async fn fused_run_uses_pipeline_and_persists_run_record() {
        let repo = Arc::new(MemRepo::default());
        // Turn fuse on via stored config.
        let cfg = AppConfig {
            fuse: true,
            panel: vec!["claude".into()],
            judge: None,
            synth: "claude".into(),
            ..AppConfig::default()
        };
        repo.set_setting(
            CONFIG_KEY.into(),
            serde_json::to_string(&cfg).expect("json"),
        )
        .await
        .expect("set");
        let (tx, mut rx) = mpsc::unbounded_channel();
        let svc = RunService::new(
            repo.clone(),
            Arc::new(ScriptedProvider(Script::Reply("fused answer".into()))),
            Arc::new(ReadyEnv),
            Arc::new(ChannelSink(tx)),
        );
        svc.send_message(2, "question".into(), None)
            .await
            .expect("accepted");
        match next_terminal(&mut rx).await {
            RunEvent::Done { message, .. } => {
                assert_eq!(message.worker_id.as_deref(), Some("fusion"));
                assert_eq!(message.content, "fused answer");
            }
            other => panic!("expected Done, got {:?}", other),
        }
    }
}
