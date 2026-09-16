// OpenAI-compatible chat completions with SSE streaming. Serves both:
//   - NVIDIA NIM (integrate.api.nvidia.com) — the two NVIDIA slots (any
//     model from the operator's live build.nvidia.com list)
//   - MiniMax (api.minimax.io/v1/text/chatcompletion_v2) — MiniMax-M3
// MiniMax signals some failures inside an HTTP-200 body via `base_resp`
// (status_code 0 = ok, 1004 = auth failed), so that convention is handled too.
// All quirks are ports of the original openai_compat.rs, pinned by tests.
// Transport hardening: cancel is honoured while connecting, a stream that
// goes quiet for STREAM_IDLE_TIMEOUT is abandoned, and the reply is capped
// at MAX_RESPONSE_BYTES.

use crate::append_capped;
use crate::sse::SseParser;
use fusion_core::error::WorkerError;
use fusion_core::types::PromptRequest;
use fusion_core::OnDelta;
use futures::StreamExt;
use serde_json::{json, Value};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_TOKENS: u32 = 8192;
// NIM's frontier models (Kimi K3, DeepSeek V4) think before answering and the
// reasoning tokens count against max_tokens — a tight cap surfaces as an
// "empty response" after a long think.
const NVIDIA_MAX_TOKENS: u32 = 32_768;
const TOO_LARGE: &str = "provider response was too large";
const INVALID_UTF8: &str = "provider returned invalid UTF-8";

/// Request body. The system prompt rides as the first message; the token
/// budget depends on the host (see NVIDIA_MAX_TOKENS).
pub fn build_body(url: &str, req: &PromptRequest) -> Value {
    let mut messages: Vec<Value> = Vec::with_capacity(req.messages.len() + 1);
    if !req.system.trim().is_empty() {
        messages.push(json!({ "role": "system", "content": req.system }));
    }
    for m in &req.messages {
        messages.push(json!({ "role": m.role, "content": m.content }));
    }
    let is_nvidia = url.contains("nvidia");
    json!({
        "model": req.model,
        "messages": messages,
        "stream": true,
        "max_tokens": if is_nvidia { NVIDIA_MAX_TOKENS } else { MAX_TOKENS }
    })
}

/// Apply every `data:` payload the parser released: a MiniMax `base_resp`
/// failure ends the call; text deltas are appended under the response cap
/// and forwarded.
fn consume_events(
    events: Vec<String>,
    full: &mut String,
    on_delta: &mut OnDelta<'_>,
) -> Result<(), WorkerError> {
    for data in events {
        let Ok(event) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        if let Some(err) = minimax_base_resp_error(&event) {
            return Err(err);
        }
        for text in extract_texts(&event, full.is_empty()) {
            append_capped(full, &text, TOO_LARGE, on_delta)?;
        }
    }
    Ok(())
}

pub async fn send(
    http: &reqwest::Client,
    url: &str,
    key: &str,
    req: PromptRequest,
    on_delta: &mut OnDelta<'_>,
    cancel: &CancellationToken,
) -> Result<String, WorkerError> {
    let body = build_body(url, &req);

    // Cancellation is honored even while connecting (fix for REVIEW §5.7).
    let send_fut = http
        .post(url)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", key))
        .json(&body)
        .send();
    let resp = tokio::select! {
        r = send_fut => r.map_err(|e| WorkerError::Unreachable(e.to_string()))?,
        _ = cancel.cancelled() => return Err(WorkerError::Cancelled),
    };

    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        let detail = http_error_detail(url, status.as_u16(), &status.to_string(), &text);
        return Err(match status.as_u16() {
            401 | 403 => WorkerError::InvalidKey(detail),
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
                return Err(WorkerError::Unreachable("provider stream timed out".into()));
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

/// Delta extraction with the original's fallback: some providers deliver the
/// last chunk as a full `message` instead of a `delta`; only take it if
/// nothing has streamed yet.
fn extract_texts(event: &Value, nothing_streamed: bool) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(text) = event["choices"][0]["delta"]["content"].as_str() {
        if !text.is_empty() {
            out.push(text.to_string());
        }
    }
    if out.is_empty() && nothing_streamed {
        if let Some(text) = event["choices"][0]["message"]["content"].as_str() {
            if !text.is_empty() {
                out.push(text.to_string());
            }
        }
    }
    out
}

/// Non-2xx error text, with a hint appended for NVIDIA "not found" replies.
/// NIM returns "Function '…' not found for account '…'" both when the key's
/// account isn't entitled to the model and when the model has been retired
/// from the catalog (404/410) — the fix is on their site either way.
pub fn http_error_detail(url: &str, _status: u16, status_text: &str, body: &str) -> String {
    let mut detail = extract_error(body).unwrap_or_else(|| status_text.to_string());
    if url.contains("nvidia") && detail.to_lowercase().contains("not found") {
        detail.push_str(
            " — this NVIDIA slot's model is unavailable to your key: it may have been retired from build.nvidia.com, or your key may not be entitled to it. Pick a different model for the slot from the live list in Settings, or generate a fresh key from that model's page on build.nvidia.com.",
        );
    }
    detail
}

pub fn minimax_base_resp_error(event: &Value) -> Option<WorkerError> {
    let base = event.get("base_resp")?;
    let code = base["status_code"].as_i64()?;
    if code == 0 {
        return None;
    }
    let msg = base["status_msg"].as_str().unwrap_or("provider error");
    Some(match code {
        1004 => WorkerError::InvalidKey(msg.to_string()),
        _ => WorkerError::Provider(format!("{} ({})", msg, code)),
    })
}

fn extract_error(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    v["error"]["message"]
        .as_str()
        .or_else(|| v["message"].as_str())
        .or_else(|| v["detail"].as_str())
        .or_else(|| v["title"].as_str())
        .or_else(|| v["base_resp"]["status_msg"].as_str())
        .map(|s| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fusion_core::limits::MAX_RESPONSE_BYTES;
    use fusion_core::types::ChatMessage;

    fn req() -> PromptRequest {
        PromptRequest {
            system: "SYS".into(),
            messages: vec![ChatMessage {
                role: "user".into(),
                content: "hi".into(),
            }],
            model: "some/model".into(),
        }
    }

    #[test]
    fn max_tokens_depends_on_host() {
        let nvidia = build_body(
            "https://integrate.api.nvidia.com/v1/chat/completions",
            &req(),
        );
        assert_eq!(nvidia["max_tokens"], 32_768);
        let minimax = build_body("https://api.minimax.io/v1/text/chatcompletion_v2", &req());
        assert_eq!(minimax["max_tokens"], 8192);
        // Common shape: system prompt first, then the conversation, streaming.
        assert_eq!(nvidia["model"], "some/model");
        assert_eq!(nvidia["stream"], true);
        assert_eq!(nvidia["messages"][0]["role"], "system");
        assert_eq!(nvidia["messages"][0]["content"], "SYS");
        assert_eq!(nvidia["messages"][1]["role"], "user");
        assert_eq!(nvidia["messages"].as_array().map(|a| a.len()), Some(2));
    }

    #[test]
    fn blank_system_prompt_is_omitted() {
        let mut r = req();
        r.system = "  ".into();
        let body = build_body("https://api.minimax.io", &r);
        assert_eq!(body["messages"].as_array().map(|a| a.len()), Some(1));
        assert_eq!(body["messages"][0]["role"], "user");
    }

    #[test]
    fn delta_content_extracted() {
        let ev: Value =
            serde_json::from_str(r#"{"choices":[{"delta":{"content":"hi"}}]}"#).expect("json");
        assert_eq!(extract_texts(&ev, true), vec!["hi"]);
        assert_eq!(extract_texts(&ev, false), vec!["hi"]);
    }

    #[test]
    fn message_fallback_only_when_nothing_streamed() {
        let ev: Value =
            serde_json::from_str(r#"{"choices":[{"message":{"content":"full reply"}}]}"#)
                .expect("json");
        assert_eq!(extract_texts(&ev, true), vec!["full reply"]);
        assert!(extract_texts(&ev, false).is_empty());
    }

    // SSE line consumption end to end: parser bytes → delta text + forwarded.
    #[test]
    fn consumes_delta_and_full_message_events() {
        let mut full = String::new();
        // Mutex rather than RefCell: the delta sink must be Send.
        let deltas = std::sync::Mutex::new(String::new());
        let mut sink = |t: &str| deltas.lock().expect("lock").push_str(t);
        let mut parser = SseParser::new();
        let events = parser
            .push(b"data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n")
            .expect("utf-8");
        consume_events(events, &mut full, &mut sink).expect("delta");
        assert_eq!(full, "hello");
        assert_eq!(deltas.lock().expect("lock").as_str(), "hello");

        // A full `message` event is ignored once something has streamed.
        let events = vec![r#"{"choices":[{"message":{"content":"again"}}]}"#.to_string()];
        consume_events(events, &mut full, &mut sink).expect("message");
        assert_eq!(full, "hello");
        assert_eq!(deltas.lock().expect("lock").as_str(), "hello");
    }

    #[test]
    fn minimax_failure_in_stream_ends_the_call() {
        let mut full = String::new();
        let mut sink = |_: &str| {};
        let events = vec![
            r#"{"base_resp":{"status_code":1004,"status_msg":"invalid api key"}}"#.to_string(),
        ];
        assert_eq!(
            consume_events(events, &mut full, &mut sink),
            Err(WorkerError::InvalidKey("invalid api key".into()))
        );
    }

    #[test]
    fn rejects_oversized_responses() {
        let mut full = "x".repeat(MAX_RESPONSE_BYTES);
        let mut sink = |_: &str| {};
        let events = vec![r#"{"choices":[{"delta":{"content":"x"}}]}"#.to_string()];
        let result = consume_events(events, &mut full, &mut sink);
        assert_eq!(
            result,
            Err(WorkerError::Provider(
                "provider response was too large".into()
            ))
        );
    }

    #[test]
    fn minimax_base_resp_ok_and_errors() {
        let ok: Value =
            serde_json::from_str(r#"{"base_resp":{"status_code":0,"status_msg":"ok"}}"#)
                .expect("json");
        assert!(minimax_base_resp_error(&ok).is_none());

        let auth: Value = serde_json::from_str(
            r#"{"base_resp":{"status_code":1004,"status_msg":"invalid api key"}}"#,
        )
        .expect("json");
        assert_eq!(
            minimax_base_resp_error(&auth),
            Some(WorkerError::InvalidKey("invalid api key".into()))
        );

        let other: Value = serde_json::from_str(
            r#"{"base_resp":{"status_code":1008,"status_msg":"insufficient balance"}}"#,
        )
        .expect("json");
        assert_eq!(
            minimax_base_resp_error(&other),
            Some(WorkerError::Provider("insufficient balance (1008)".into()))
        );

        let none: Value = serde_json::from_str(r#"{"choices":[]}"#).expect("json");
        assert!(minimax_base_resp_error(&none).is_none());
    }

    #[test]
    fn error_extraction_chain() {
        assert_eq!(
            http_error_detail("https://x", 500, "500", r#"{"error":{"message":"top"}}"#),
            "top"
        );
        assert_eq!(
            http_error_detail("https://x", 500, "500", r#"{"message":"flat"}"#),
            "flat"
        );
        assert_eq!(
            http_error_detail("https://x", 500, "500", r#"{"detail":"d"}"#),
            "d"
        );
        assert_eq!(
            http_error_detail("https://x", 500, "500", r#"{"title":"t"}"#),
            "t"
        );
        assert_eq!(
            http_error_detail(
                "https://x",
                500,
                "500",
                r#"{"base_resp":{"status_msg":"b"}}"#
            ),
            "b"
        );
        assert_eq!(
            http_error_detail("https://x", 500, "500 oops", "not json"),
            "500 oops"
        );
    }

    #[test]
    fn nvidia_entitlement_hint_appended() {
        let d = http_error_detail(
            "https://integrate.api.nvidia.com/v1/chat/completions",
            404,
            "404",
            r#"{"detail":"Function 'abc' not found for account 'xyz'"}"#,
        );
        assert!(d.starts_with(
            "Function 'abc' not found for account 'xyz' — this NVIDIA slot's model is unavailable to your key:"
        ));
        assert!(d.contains("retired from build.nvidia.com"));
        assert!(d.contains("Pick a different model for the slot from the live list in Settings"));
        assert!(d.ends_with("generate a fresh key from that model's page on build.nvidia.com."));
        // Same body from a non-NVIDIA host: no hint.
        let plain = http_error_detail(
            "https://api.minimax.io",
            404,
            "404",
            r#"{"detail":"not found"}"#,
        );
        assert_eq!(plain, "not found");
    }
}
