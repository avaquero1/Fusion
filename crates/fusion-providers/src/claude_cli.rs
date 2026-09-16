// The ambient Claude path: `claude -p --output-format text` with the rendered
// conversation on stdin, run from a fresh per-call scratch dir (removed when
// the call finishes) so no project context leaks in. The CLI performs the API
// call with its own session. No true streaming — the reply arrives as one
// delta, capped at MAX_RESPONSE_BYTES.

use crate::cli_runner::{self, CliSpec, TempWorkDir};
use crate::discover;
use fusion_core::error::WorkerError;
use fusion_core::limits::MAX_RESPONSE_BYTES;
use fusion_core::prompts::render_cli_conversation;
use fusion_core::types::PromptRequest;
use fusion_core::OnDelta;
use tokio_util::sync::CancellationToken;

/// The CLI must use the ambient session, not a stray env key.
const SCRUBBED_ENV: [&str; 3] = [
    "ANTHROPIC_API_KEY",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_AUTH_TOKEN",
];

pub async fn send(
    req: PromptRequest,
    on_delta: &mut OnDelta<'_>,
    cancel: &CancellationToken,
) -> Result<String, WorkerError> {
    let (program, prefix) = discover::find_claude_binary()
        .ok_or_else(|| WorkerError::Unauthenticated("claude CLI not found".into()))?;

    let prompt = render_cli_conversation(&req.system, &req.messages);

    let mut args = prefix;
    args.extend(
        ["-p", "--output-format", "text", "--max-turns", "1"]
            .iter()
            .map(|s| s.to_string()),
    );
    if !req.model.trim().is_empty() {
        args.push("--model".into());
        args.push(req.model.trim().to_string());
    }

    // Kept alive until the output has been read; dropped (and deleted) after.
    let work_dir = TempWorkDir::create("claude")?;

    let output = cli_runner::run(
        CliSpec {
            display: "claude",
            program,
            args,
            stdin_data: prompt,
            work_dir: work_dir.path().to_path_buf(),
            scrub_env: &SCRUBBED_ENV,
        },
        cancel,
    )
    .await?;

    if output.stdout.len() > MAX_RESPONSE_BYTES {
        return Err(WorkerError::Provider(
            "claude response was too large".into(),
        ));
    }

    let reply = output.stdout.trim().to_string();
    if reply.is_empty() || !output.success {
        let combined = format!("{}\n{}", output.stderr, output.stdout);
        if cli_runner::looks_like_auth_failure(&combined, &[]) {
            return Err(WorkerError::Unauthenticated(
                "sign in to Claude Code once".into(),
            ));
        }
        return Err(WorkerError::Provider(format!(
            "claude produced no reply: {}",
            cli_runner::tail_300(&output.stderr)
        )));
    }

    on_delta(&reply);
    Ok(reply)
}
