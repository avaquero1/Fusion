// The fusion pipeline: panel (parallel, identical prompt) → judge (optional,
// COMPARES — never merges) → synthesizer (writes the one final reply).
// Degradation rules (ported exactly):
//   - failed panelists are recorded and skipped; an empty panel is the only
//     fatal panel outcome
//   - a failed judge degrades silently (raw drafts flow forward)
//   - chat needs exactly one reply, so a failed synth fails the run and
//     nothing is persisted (the composer restores the draft)

use crate::error::WorkerError;
use crate::prompts::{self, Draft};
use crate::types::{ChatMessage, PromptRequest};
use crate::Provider;
use futures::future::join_all;
use serde::Serialize;
use tokio_util::sync::CancellationToken;

#[derive(Serialize, Clone, Debug)]
pub struct PanelMember {
    pub worker: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub struct FusionResult {
    pub drafts: Vec<Draft>,
    pub panel: Vec<PanelMember>,
    pub judge_analysis: Option<String>,
    pub final_text: String,
}

#[derive(Clone)]
pub struct Cast {
    pub panel: Vec<String>,
    pub judge: Option<String>,
    pub synth: String,
}

/// Stage progress hook: (stage, worker, status) where status is
/// "active" | "done" | "failed" | "skipped". Synth text streams separately.
pub type OnStage<'a> = &'a (dyn Fn(&str, &str, &str) + Send + Sync);

pub async fn run_fusion(
    provider: &dyn Provider,
    cast: &Cast,
    history: &[ChatMessage],
    model_for: &(dyn Fn(&str) -> String + Send + Sync),
    on_stage: OnStage<'_>,
    on_synth_delta: &mut crate::OnDelta<'_>,
    cancel: &CancellationToken,
) -> Result<FusionResult, WorkerError> {
    // --- Stage 1: panel, truly parallel, identical prompt -------------------
    let tasks = cast.panel.iter().map(|worker_id| {
        let worker_id = worker_id.clone();
        let model = model_for(&worker_id);
        let history = history.to_vec();
        on_stage("panel", &worker_id, "active");
        async move {
            let mut sink = |_: &str| {};
            let result = provider
                .send_prompt(
                    &worker_id,
                    PromptRequest {
                        system: prompts::BRAINSTORM_PREAMBLE.to_string(),
                        messages: history,
                        model,
                    },
                    &mut sink,
                    cancel,
                )
                .await;
            (worker_id, result)
        }
    });

    let settled = join_all(tasks).await;
    if cancel.is_cancelled() {
        return Err(WorkerError::Cancelled);
    }

    let mut drafts: Vec<Draft> = Vec::new();
    let mut panel: Vec<PanelMember> = Vec::new();
    let mut first_error: Option<WorkerError> = None;
    for (worker_id, result) in settled {
        match result {
            Ok(text) => {
                on_stage("panel", &worker_id, "done");
                panel.push(PanelMember {
                    worker: worker_id.clone(),
                    ok: true,
                    error: None,
                });
                drafts.push(Draft {
                    worker: worker_id,
                    text,
                });
            }
            Err(WorkerError::Cancelled) => return Err(WorkerError::Cancelled),
            Err(e) => {
                on_stage("panel", &worker_id, "failed");
                if first_error.is_none() {
                    first_error = Some(e.clone());
                }
                panel.push(PanelMember {
                    worker: worker_id,
                    ok: false,
                    error: Some(e.to_string()),
                });
            }
        }
    }

    // Empty panel is the only fatal panel outcome.
    if drafts.is_empty() {
        return Err(first_error.unwrap_or(WorkerError::Provider(
            "no panelists produced a draft".into(),
        )));
    }

    let operator_message = history
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.content.clone())
        .unwrap_or_default();

    // --- Stage 2: judge (optional; compares, never merges) ------------------
    let mut judge_analysis: Option<String> = None;
    if let Some(judge_id) = &cast.judge {
        on_stage("judge", judge_id, "active");
        let mut sink = |_: &str| {};
        let judge_result = provider
            .send_prompt(
                judge_id,
                PromptRequest {
                    system: String::new(),
                    messages: vec![ChatMessage {
                        role: "user".to_string(),
                        content: prompts::judge_prompt(&operator_message, &drafts),
                    }],
                    model: model_for(judge_id),
                },
                &mut sink,
                cancel,
            )
            .await;
        match judge_result {
            Ok(text) => {
                on_stage("judge", judge_id, "done");
                judge_analysis = Some(text);
            }
            Err(WorkerError::Cancelled) => return Err(WorkerError::Cancelled),
            Err(_) => {
                // Degrade silently: raw drafts flow forward.
                on_stage("judge", judge_id, "failed");
            }
        }
    } else {
        on_stage("judge", "", "skipped");
    }

    // --- Stage 3: synthesizer (required for chat) ---------------------------
    on_stage("synth", &cast.synth, "active");
    let mut synth_messages: Vec<ChatMessage> = history.to_vec();
    if let Some(last) = synth_messages.last_mut() {
        if last.role == "user" {
            last.content = prompts::synth_prompt(&last.content, &drafts, judge_analysis.as_deref());
        }
    }
    let final_text = provider
        .send_prompt(
            &cast.synth,
            PromptRequest {
                system: prompts::BRAINSTORM_PREAMBLE.to_string(),
                messages: synth_messages,
                model: model_for(&cast.synth),
            },
            on_synth_delta,
            cancel,
        )
        .await
        .inspect_err(|_| on_stage("synth", &cast.synth, "failed"))?;
    on_stage("synth", &cast.synth, "done");

    Ok(FusionResult {
        drafts,
        panel,
        judge_analysis,
        final_text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// Scripted provider: per-worker canned results, records every request.
    struct MockProvider {
        replies: HashMap<String, Result<String, WorkerError>>,
        pub requests: Mutex<Vec<(String, String, String)>>, // (worker, system, last message)
    }

    impl MockProvider {
        fn new(replies: Vec<(&str, Result<String, WorkerError>)>) -> Self {
            MockProvider {
                replies: replies
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v))
                    .collect(),
                requests: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait::async_trait]
    impl Provider for MockProvider {
        async fn send_prompt(
            &self,
            worker_id: &str,
            req: PromptRequest,
            on_delta: &mut crate::OnDelta<'_>,
            _cancel: &CancellationToken,
        ) -> Result<String, WorkerError> {
            if let Ok(mut r) = self.requests.lock() {
                r.push((
                    worker_id.to_string(),
                    req.system.clone(),
                    req.messages
                        .last()
                        .map(|m| m.content.clone())
                        .unwrap_or_default(),
                ));
            }
            let result =
                self.replies
                    .get(worker_id)
                    .cloned()
                    .unwrap_or(Err(WorkerError::Provider(format!(
                        "unscripted worker '{}'",
                        worker_id
                    ))));
            if let Ok(text) = &result {
                on_delta(text);
            }
            result
        }
    }

    fn history() -> Vec<ChatMessage> {
        vec![ChatMessage {
            role: "user".into(),
            content: "the question".into(),
        }]
    }

    type StageLog = Vec<(String, String, String)>;

    async fn run(
        provider: &MockProvider,
        cast: &Cast,
    ) -> (Result<FusionResult, WorkerError>, StageLog, String) {
        let stages: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());
        let on_stage = |stage: &str, worker: &str, status: &str| {
            if let Ok(mut s) = stages.lock() {
                s.push((stage.into(), worker.into(), status.into()));
            }
        };
        let mut synth_text = String::new();
        let mut on_delta = |t: &str| synth_text.push_str(t);
        let cancel = CancellationToken::new();
        let result = run_fusion(
            provider,
            cast,
            &history(),
            &|_| "model-x".to_string(),
            &on_stage,
            &mut on_delta,
            &cancel,
        )
        .await;
        let collected = stages.into_inner().unwrap_or_default();
        (result, collected, synth_text)
    }

    fn full_cast() -> Cast {
        Cast {
            panel: vec!["claude".into(), "kimi".into()],
            judge: Some("glm".into()),
            synth: "claude".into(),
        }
    }

    #[tokio::test]
    async fn happy_path_produces_drafts_judge_and_final() {
        let p = MockProvider::new(vec![
            ("claude", Ok("claude draft".into())),
            ("kimi", Ok("kimi draft".into())),
            ("glm", Ok("the analysis".into())),
        ]);
        let (result, stages, streamed) = run(&p, &full_cast()).await;
        let r = result.expect("run ok");
        assert_eq!(r.drafts.len(), 2);
        assert_eq!(r.judge_analysis.as_deref(), Some("the analysis"));
        // synth is claude — the mock returns "claude draft" for it too
        assert_eq!(r.final_text, "claude draft");
        assert_eq!(streamed, "claude draft"); // synth deltas streamed
        assert!(stages.contains(&("judge".into(), "glm".into(), "done".into())));
        assert!(stages.contains(&("synth".into(), "claude".into(), "done".into())));
        // Panel deltas are discarded: only the synth call streamed.
    }

    #[tokio::test]
    async fn failed_panelist_is_recorded_and_skipped() {
        let p = MockProvider::new(vec![
            ("claude", Ok("claude draft".into())),
            ("kimi", Err(WorkerError::Provider("boom".into()))),
            ("glm", Ok("analysis".into())),
        ]);
        let (result, stages, _) = run(&p, &full_cast()).await;
        let r = result.expect("run ok despite dropout");
        assert_eq!(r.drafts.len(), 1);
        let failed: Vec<_> = r.panel.iter().filter(|m| !m.ok).collect();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].worker, "kimi");
        assert_eq!(failed[0].error.as_deref(), Some("Provider error — boom"));
        assert!(stages.contains(&("panel".into(), "kimi".into(), "failed".into())));
    }

    #[tokio::test]
    async fn empty_panel_is_fatal_with_first_error() {
        let p = MockProvider::new(vec![
            ("claude", Err(WorkerError::Unreachable("net down".into()))),
            ("kimi", Err(WorkerError::Provider("boom".into()))),
        ]);
        let (result, _, _) = run(&p, &full_cast()).await;
        assert_eq!(
            result.err(),
            Some(WorkerError::Unreachable("net down".into()))
        );
    }

    #[tokio::test]
    async fn failed_judge_degrades_silently() {
        let p = MockProvider::new(vec![
            ("claude", Ok("draft".into())),
            ("kimi", Ok("draft2".into())),
            ("glm", Err(WorkerError::Provider("judge died".into()))),
        ]);
        let (result, stages, _) = run(&p, &full_cast()).await;
        let r = result.expect("run survives judge failure");
        assert!(r.judge_analysis.is_none());
        assert!(stages.contains(&("judge".into(), "glm".into(), "failed".into())));
        assert!(!r.final_text.is_empty());
    }

    #[tokio::test]
    async fn no_judge_emits_skipped() {
        let p = MockProvider::new(vec![("claude", Ok("draft".into()))]);
        let cast = Cast {
            panel: vec!["claude".into()],
            judge: None,
            synth: "claude".into(),
        };
        let (result, stages, _) = run(&p, &cast).await;
        assert!(result.is_ok());
        assert!(stages.contains(&("judge".into(), "".into(), "skipped".into())));
    }

    #[tokio::test]
    async fn failed_synth_fails_the_run() {
        let p = MockProvider::new(vec![
            ("claude", Ok("draft".into())),
            ("kimi", Err(WorkerError::Provider("synth down".into()))),
        ]);
        let cast = Cast {
            panel: vec!["claude".into()],
            judge: None,
            synth: "kimi".into(),
        };
        let (result, stages, _) = run(&p, &cast).await;
        assert_eq!(
            result.err(),
            Some(WorkerError::Provider("synth down".into()))
        );
        assert!(stages.contains(&("synth".into(), "kimi".into(), "failed".into())));
    }

    #[tokio::test]
    async fn synth_receives_rewritten_last_message_and_preamble() {
        let p = MockProvider::new(vec![
            ("claude", Ok("draft".into())),
            ("glm", Ok("judged".into())),
            ("kimi", Ok("final".into())),
        ]);
        let cast = Cast {
            panel: vec!["claude".into()],
            judge: Some("glm".into()),
            synth: "kimi".into(),
        };
        let (result, _, _) = run(&p, &cast).await;
        assert!(result.is_ok());
        let requests = p.requests.lock().expect("lock");
        let synth_req = requests
            .iter()
            .find(|(w, _, _)| w == "kimi")
            .expect("synth called");
        assert_eq!(synth_req.1, prompts::BRAINSTORM_PREAMBLE);
        assert!(synth_req
            .2
            .starts_with("the question\n\n---\n\n[Internal — not visible to the operator]"));
        assert!(synth_req.2.contains("# A judge compared the drafts"));
        // Judge got no system prompt (original behavior).
        let judge_req = requests
            .iter()
            .find(|(w, _, _)| w == "glm")
            .expect("judge called");
        assert_eq!(judge_req.1, "");
    }

    #[tokio::test]
    async fn cancelled_panelist_propagates() {
        let p = MockProvider::new(vec![
            ("claude", Err(WorkerError::Cancelled)),
            ("kimi", Ok("draft".into())),
        ]);
        let (result, _, _) = run(&p, &full_cast()).await;
        assert_eq!(result.err(), Some(WorkerError::Cancelled));
    }
}
