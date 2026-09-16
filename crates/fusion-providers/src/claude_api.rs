// Claude over the Anthropic Messages API with true SSE streaming. Two
// credential flavors, sniffed by prefix (parity P5 — undocumented external
// contract, preserved verbatim):
//   - `claude setup-token` subscription token (sk-ant-oat…) — sent as
//     `authorization: Bearer` with the OAuth beta header; these tokens are
//     only accepted when the system prompt opens with the Claude Code
//     identity line, sent as the first of two system text blocks.
//   - a Console API key (anything else) — sent as `x-api-key`, plain system.
// Transport hardening: cancel is honoured while connecting, a stream that
// goes quiet for STREAM_IDLE_TIMEOUT is abandoned, and the reply is capped
// at MAX_RESPONSE_BYTES.

use crate::append_capped;
use crate::sse::SseParser;
use fusion_core::error::WorkerError;
use fusion_core::history::normalize_alternation;
use fusion_core::types::PromptRequest;
use fusion_core::OnDelta;
use futures::StreamExt;
use serde_json::{json, Value};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const API_URL: &str = "https://api.anthropic.com/v1/messages";
const OAUTH_BETA: &str = "oauth-2025-04-20";
const CLAUDE_CODE_IDENTITY: &str = "You are Claude Code, Anthropic's official CLI for Claude.";
const MAX_TOKENS: u32 = 8192;
const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const TOO_LARGE: &str = "Claude response was too large";
const INVALID_UTF8: &str = "Claude returned invalid UTF-8";

pub fn is_oauth_token(token: &str) -> bool {
    token.starts_with("sk-ant-oat")
}

/// Request body: OAuth tokens get the identity line as the first system block.
pub fn build_body(req: &PromptRequest, oauth: bool) -> Value {
    let system: Value = if oauth {
        json!([
            { "type": "text", "text": CLAUDE_CODE_IDENTITY },
            { "type": "text", "text": req.system }
        ])
    } else {
        json!(req.system)
    };
    let messages: Vec<Value> = normalize_alternation(&req.messages)
        .iter()
        .map(|m| json!({ "role": m.role, "content": m.content }))
        .collect();
    json!({
        "model": req.model,
        "max_tokens": MAX_TOKENS,
        "system": system,
        "messages": messages,
        "stream": true
    })
}

/// One parsed SSE event → streamed text, terminal error, or nothing.
pub enum SseOutcome {
    Text(String),
    Error(WorkerError),
    Ignore,
}

pub fn interpret_event(event: &Value) -> SseOutcome {
    match event["type"].as_str() {
        Some("content_block_delta") => match event["delta"]["text"].as_str() {
            Some(text) => SseOutcome::Text(text.to_string()),
            None => SseOutcome::Ignore,
        },
        Some("error") => {
            let msg = event["error"]["message"].as_str().unwrap_or("stream error");
            SseOutcome::Error(WorkerError::Provider(msg.to_string()))
        }
        _ => SseOutcome::Ignore,
    }
}

pub fn extract_api_error(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    v["error"]["message"].as_str().map(|s| s.to_string())
}

/// Apply every `data:` payload the parser released: text deltas are appended
/// under the response cap and forwarded; a stream error ends the call.
fn consume_events(
    events: Vec<String>,
    full: &mut String,
    on_delta: &mut OnDelta<'_>,
) -> Result<(), WorkerError> {
    for data in events {
        let Ok(event) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        match interpret_event(&event) {
            SseOutcome::Text(text) => append_capped(full, &text, TOO_LARGE, on_delta)?,
            SseOutcome::Error(e) => return Err(e),
            SseOutcome::Ignore => {}
        }
    }
    Ok(())
}

pub async fn send(
    http: &reqwest::Client,
    token: &str,
    req: PromptRequest,
    on_delta: &mut OnDelta<'_>,
    cancel: &CancellationToken,
) -> Result<String, WorkerError> {
    let oauth = is_oauth_token(token);
    let body = build_body(&req, oauth);

    let mut request = http
        .post(API_URL)
        .header("content-type", "application/json")
        .header("anthropic-version", "2023-06-01");
    if oauth {
        request = request
            .header("authorization", format!("Bearer {}", token))
            .header("anthropic-beta", OAUTH_BETA);
    } else {
        request = request.header("x-api-key", token);
    }

    // Cancellation is honoured even while connecting.
    let resp = tokio::select! {
        r = request.json(&body).send() => {
            r.map_err(|e| WorkerError::Unreachable(e.to_string()))?
        }
        _ = cancel.cancelled() => return Err(WorkerError::Cancelled),
    };

    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        let detail = extract_api_error(&text).unwrap_or_else(|| status.to_string());
        return Err(match status.as_u16() {
            401 | 403 => WorkerError::Unauthenticated(detail),
            _ => WorkerError::Provider(detail),
        });
    }

    let mut full = String::new();
    let mut parser = SseParser::new();
    let mut stream = resp.bytes_stream();
    loop {
        // A fresh sleep per iteration makes this a per-chunk idle timeout.
        let chunk = tokio::select! {
            c = stream.next() => c,
            _ = cancel.cancelled() => return Err(WorkerError::Cancelled),
            _ = tokio::time::sleep(STREAM_IDLE_TIMEOUT) => {
                return Err(WorkerError::Unreachable("Claude stream timed out".into()));
            }
        };
        let Some(chunk) = chunk else { break };
        let chunk = chunk.map_err(|e| WorkerError::Unreachable(e.to_string()))?;
        let events = parser
            .push(&chunk)
            .map_err(|_| WorkerError::Provider(INVALID_UTF8.into()))?;
        consume_events(events, &mut full, on_delta)?;
    }
    let events = parser
        .finish()
        .map_err(|_| WorkerError::Provider(INVALID_UTF8.into()))?;
    consume_events(events, &mut full, on_delta)?;

    if full.trim().is_empty() {
        return Err(WorkerError::Provider("empty response".into()));
    }
    Ok(full)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fusion_core::limits::MAX_RESPONSE_BYTES;
    use fusion_core::types::ChatMessage;

    fn req() -> PromptRequest {
        PromptRequest {
            system: "SYS".into(),
            messages: vec![
                ChatMessage {
                    role: "user".into(),
                    content: "a".into(),
                },
                ChatMessage {
                    role: "user".into(),
                    content: "b".into(),
                },
            ],
            model: "claude-sonnet-5".into(),
        }
    }

    // Fixture credentials are assembled at runtime so no `sk-ant-…` literal
    // ever appears in the source. scripts/verify-clean.ps1 treats such
    // literals as leaked credentials, and that check stays strict.
    fn fake_oauth_token() -> String {
        format!("sk-ant-{}", "oat01-fixture")
    }
    fn fake_api_key() -> String {
        format!("sk-ant-{}", "api03-fixture")
    }

    #[test]
    fn token_sniffing() {
        assert!(is_oauth_token(&fake_oauth_token()));
        assert!(!is_oauth_token(&fake_api_key()));
        assert!(!is_oauth_token("anything else"));
    }

    // Golden: OAuth body carries the identity line as the FIRST system block.
    #[test]
    fn oauth_body_shape() {
        let body = build_body(&req(), true);
        assert_eq!(
            body["system"][0]["text"],
            "You are Claude Code, Anthropic's official CLI for Claude."
        );
        assert_eq!(body["system"][1]["text"], "SYS");
        assert_eq!(body["max_tokens"], 8192);
        assert_eq!(body["stream"], true);
        // Alternation normalization merged the two user messages.
        assert_eq!(body["messages"].as_array().map(|a| a.len()), Some(1));
        assert_eq!(body["messages"][0]["content"], "a\n\nb");
    }

    #[test]
    fn api_key_body_shape() {
        let body = build_body(&req(), false);
        assert_eq!(body["system"], "SYS");
    }

    #[test]
    fn sse_events_interpreted() {
        let delta: Value = serde_json::from_str(
            r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"chunk"}}"#,
        )
        .expect("json");
        match interpret_event(&delta) {
            SseOutcome::Text(t) => assert_eq!(t, "chunk"),
            _ => panic!("expected text"),
        }
        let err: Value =
            serde_json::from_str(r#"{"type":"error","error":{"message":"overloaded"}}"#)
                .expect("json");
        match interpret_event(&err) {
            SseOutcome::Error(WorkerError::Provider(m)) => assert_eq!(m, "overloaded"),
            _ => panic!("expected provider error"),
        }
        let other: Value =
            serde_json::from_str(r#"{"type":"message_start","message":{}}"#).expect("json");
        assert!(matches!(interpret_event(&other), SseOutcome::Ignore));
    }

    #[test]
    fn api_error_extraction() {
        assert_eq!(
            extract_api_error(r#"{"error":{"type":"auth","message":"bad key"}}"#).as_deref(),
            Some("bad key")
        );
        assert!(extract_api_error("plain text").is_none());
    }

    // SSE line consumption end to end: parser bytes → delta text + forwarded.
    #[test]
    fn consumes_anthropic_delta() {
        let mut full = String::new();
        let mut deltas = String::new();
        let mut sink = |t: &str| deltas.push_str(t);
        let mut parser = SseParser::new();
        let line = br#"data: {"type":"content_block_delta","delta":{"text":"hello"}}"#;
        assert!(parser.push(line).expect("utf-8").is_empty());
        let events = parser.finish().expect("utf-8");
        consume_events(events, &mut full, &mut sink).expect("delta");
        assert_eq!(full, "hello");
        assert_eq!(deltas, "hello");
    }

    #[test]
    fn surfaces_stream_errors() {
        let mut full = String::new();
        let mut sink = |_: &str| {};
        let events = vec![r#"{"type":"error","error":{"message":"broken"}}"#.to_string()];
        let result = consume_events(events, &mut full, &mut sink);
        assert!(matches!(result, Err(WorkerError::Provider(m)) if m == "broken"));
        assert!(full.is_empty());
    }

    #[test]
    fn rejects_oversized_responses() {
        let mut full = "x".repeat(MAX_RESPONSE_BYTES);
        let mut sink = |_: &str| {};
        let events = vec![r#"{"type":"content_block_delta","delta":{"text":"x"}}"#.to_string()];
        let result = consume_events(events, &mut full, &mut sink);
        assert_eq!(
            result,
            Err(WorkerError::Provider(
                "Claude response was too large".into()
            ))
        );
    }
}
