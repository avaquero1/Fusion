// The worker seam implementation: five workers behind fusion-core's Provider
// trait, plus the ambient Environment probes. Dispatch and error wording are
// ports of the original workers/mod.rs. The `kimi` / `glm` ids are the two
// NVIDIA slots: both go through the same NIM endpoint with the one NVIDIA key,
// and the model each slot runs comes from the saved config.

pub mod claude_api;
pub mod claude_cli;
pub mod cli_runner;
pub mod codex_cli;
pub mod discover;
pub mod models;
pub mod openai_compat;
pub mod sse;

use fusion_core::error::WorkerError;
use fusion_core::limits::MAX_RESPONSE_BYTES;
use fusion_core::types::PromptRequest;
use fusion_core::{Environment, OnDelta, Provider};
use tokio_util::sync::CancellationToken;

const MINIMAX_URL: &str = "https://api.minimax.io/v1/text/chatcompletion_v2";
const NVIDIA_URL: &str = "https://integrate.api.nvidia.com/v1/chat/completions";

/// Append a streamed delta unless it would push the reply past
/// MAX_RESPONSE_BYTES; `too_large` is the provider-specific error text.
/// The delta is forwarded to `on_delta` only when it was accepted.
pub(crate) fn append_capped(
    full: &mut String,
    text: &str,
    too_large: &'static str,
    on_delta: &mut OnDelta<'_>,
) -> Result<(), WorkerError> {
    if full.len().saturating_add(text.len()) > MAX_RESPONSE_BYTES {
        return Err(WorkerError::Provider(too_large.into()));
    }
    full.push_str(text);
    on_delta(text);
    Ok(())
}

/// Live dispatch over the real transports.
pub struct ProviderSet {
    http: reqwest::Client,
}

impl ProviderSet {
    pub fn new(http: reqwest::Client) -> Self {
        ProviderSet { http }
    }
}

#[async_trait::async_trait]
impl Provider for ProviderSet {
    async fn send_prompt(
        &self,
        worker_id: &str,
        req: PromptRequest,
        on_delta: &mut OnDelta<'_>,
        cancel: &CancellationToken,
    ) -> Result<String, WorkerError> {
        match worker_id {
            "claude" => {
                // Keystore credential preferred; ambient CLI session second.
                match fusion_secrets::get("claude") {
                    Some(token) => {
                        claude_api::send(&self.http, &token, req, on_delta, cancel).await
                    }
                    None if discover::claude_ambient_available() => {
                        claude_cli::send(req, on_delta, cancel).await
                    }
                    None => Err(WorkerError::Unauthenticated(
                        "no Claude credential saved and no local Claude Code session found".into(),
                    )),
                }
            }
            "codex" => codex_cli::send(req, on_delta, cancel).await,
            "minimax" => {
                let key = fusion_secrets::get("minimax")
                    .ok_or_else(|| WorkerError::InvalidKey("no MiniMax key saved".into()))?;
                openai_compat::send(&self.http, MINIMAX_URL, &key, req, on_delta, cancel).await
            }
            "kimi" | "glm" => {
                let key = fusion_secrets::get("nvidia")
                    .ok_or_else(|| WorkerError::InvalidKey("no NVIDIA key saved".into()))?;
                openai_compat::send(&self.http, NVIDIA_URL, &key, req, on_delta, cancel).await
            }
            other => Err(WorkerError::Provider(format!("unknown worker '{}'", other))),
        }
    }
}

/// Real ambient probes: keystore + CLI discovery.
pub struct RealEnvironment;

impl Environment for RealEnvironment {
    fn secret_present(&self, account: &str) -> bool {
        fusion_secrets::has(account)
    }
    fn claude_ambient(&self) -> bool {
        discover::claude_ambient_available()
    }
    fn codex_available(&self) -> bool {
        discover::codex_available()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unknown_worker_error_matches_original() {
        let set = ProviderSet::new(reqwest::Client::new());
        let mut sink = |_: &str| {};
        let err = set
            .send_prompt(
                "mystery",
                PromptRequest {
                    system: String::new(),
                    messages: vec![],
                    model: String::new(),
                },
                &mut sink,
                &CancellationToken::new(),
            )
            .await
            .expect_err("must fail");
        assert_eq!(err.to_string(), "Provider error — unknown worker 'mystery'");
    }

    #[test]
    fn append_capped_accepts_under_the_cap_and_forwards_the_delta() {
        let mut full = String::from("ab");
        let mut deltas = String::new();
        let mut sink = |t: &str| deltas.push_str(t);
        append_capped(&mut full, "cd", "too large", &mut sink).expect("under cap");
        assert_eq!(full, "abcd");
        assert_eq!(deltas, "cd");

        // Landing exactly on the cap is still accepted.
        let mut full = "x".repeat(MAX_RESPONSE_BYTES - 1);
        let mut sink = |_: &str| {};
        append_capped(&mut full, "y", "too large", &mut sink).expect("at cap");
        assert_eq!(full.len(), MAX_RESPONSE_BYTES);
    }

    #[test]
    fn append_capped_rejects_past_the_cap_without_forwarding() {
        let mut full = "x".repeat(MAX_RESPONSE_BYTES);
        let mut forwarded = false;
        let mut sink = |_: &str| forwarded = true;
        let err = append_capped(&mut full, "y", "custom too-large text", &mut sink)
            .expect_err("over cap");
        assert_eq!(err, WorkerError::Provider("custom too-large text".into()));
        assert_eq!(full.len(), MAX_RESPONSE_BYTES);
        assert!(!forwarded);
    }
}
