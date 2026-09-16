// Codex via the locally installed Codex CLI. The CLI owns "Sign in with
// ChatGPT" (~/.codex/auth.json); Fusion only detects the sign-in and shells
// out:
//   codex exec --skip-git-repo-check --cd <tmp> --output-last-message <file> -
// The prompt goes over STDIN (the trailing "-"), dodging Windows' ~32K
// command-line limit. The clean reply is read from `reply.md` inside a fresh
// per-call scratch dir (removed after the call) because stdout is polluted
// with banner/transcript noise. The model field is ignored (the CLI uses its
// own default). No true streaming — one delta, capped at MAX_RESPONSE_BYTES.

use crate::cli_runner::{self, CliSpec, TempWorkDir};
use crate::discover;
use fusion_core::error::WorkerError;
use fusion_core::limits::MAX_RESPONSE_BYTES;
use fusion_core::prompts::render_cli_conversation;
use fusion_core::types::PromptRequest;
use fusion_core::OnDelta;
use tokio_util::sync::CancellationToken;

pub async fn send(
    req: PromptRequest,
    on_delta: &mut OnDelta<'_>,
    cancel: &CancellationToken,
) -> Result<String, WorkerError> {
    if !discover::codex_available() {
        return Err(WorkerError::Unauthenticated(
            "install the Codex CLI and run `codex login`".into(),
        ));
    }

    let prompt = render_cli_conversation(&req.system, &req.messages);
    // Kept alive until the reply file has been read; dropped (and deleted,
    // reply.md included) after.
    let work_dir = TempWorkDir::create("codex")?;
    let out_file = work_dir.path().join("reply.md");

    let args = vec![
        "exec".to_string(),
        "--skip-git-repo-check".to_string(),
        "--cd".to_string(),
        work_dir.path().to_string_lossy().to_string(),
        "--output-last-message".to_string(),
        out_file.to_string_lossy().to_string(),
        "-".to_string(),
    ];

    let output = cli_runner::run(
        CliSpec {
            display: "codex",
            program: discover::find_codex_binary(),
            args,
            stdin_data: prompt,
            work_dir: work_dir.path().to_path_buf(),
            scrub_env: &[],
        },
        cancel,
    )
    .await?;

    if std::fs::metadata(&out_file)
        .map(|m| m.len() > MAX_RESPONSE_BYTES as u64)
        .unwrap_or(false)
    {
        return Err(WorkerError::Provider("codex response was too large".into()));
    }
    let reply = std::fs::read_to_string(&out_file).unwrap_or_default();

    if reply.trim().is_empty() {
        let combined = format!("{}\n{}", output.stderr, output.stdout);
        if cli_runner::looks_like_auth_failure(&combined, &["401", "unauthorized"]) {
            return Err(WorkerError::Unauthenticated("run `codex login`".into()));
        }
        return Err(WorkerError::Provider(format!(
            "codex produced no reply: {}",
            cli_runner::tail_300(&combined)
        )));
    }

    let reply = reply.trim().to_string();
    on_delta(&reply);
    Ok(reply)
}
