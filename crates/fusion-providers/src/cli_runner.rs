// Shared subprocess harness for the Claude and Codex CLI workers — one copy
// of what the original app duplicated across claude.rs and codex.rs: the
// per-call scratch directory, hidden console window, stdin feed, env
// scrubbing, timeout, cancel-kill, output capture, and the auth-failure text
// sniffing (parity P6 — heuristics preserved verbatim).

use fusion_core::error::WorkerError;
use fusion_core::ids::now_ms;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

pub const CLI_TIMEOUT: Duration = Duration::from_secs(180);

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A unique scratch directory per CLI call, removed when dropped. The CLI
/// runs with this as its cwd so no project context leaks into the session,
/// and concurrent calls (a panel run) never share or clobber a directory.
pub struct TempWorkDir(PathBuf);

impl TempWorkDir {
    /// `<temp>/fusion-<prefix>-<pid>-<now_ms>-<seq>`; the directory must not
    /// already exist (create_dir, not create_dir_all).
    pub fn create(prefix: &str) -> Result<Self, WorkerError> {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "fusion-{}-{}-{}-{}",
            prefix,
            std::process::id(),
            now_ms(),
            sequence
        ));
        std::fs::create_dir(&path)
            .map_err(|e| WorkerError::Provider(format!("temp dir: {}", e)))?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempWorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A GUI app must not flash a console window every time it shells out.
#[cfg(windows)]
fn hide_console(cmd: &mut Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_cmd: &mut Command) {}

pub struct CliSpec<'a> {
    /// Short name used in error messages ("claude" / "codex").
    pub display: &'a str,
    pub program: String,
    pub args: Vec<String>,
    pub stdin_data: String,
    /// The cwd for the child. Callers pass a `TempWorkDir`'s path and keep
    /// that guard alive until they have read the output.
    pub work_dir: PathBuf,
    /// Env vars removed so the CLI uses its own ambient session.
    pub scrub_env: &'a [&'a str],
}

pub struct CliOutput {
    pub stdout: String,
    pub stderr: String,
    pub success: bool,
}

/// Run the CLI to completion with a 180 s timeout; cancellation kills the
/// child (kill_on_drop) and returns Cancelled. The caller guarantees that
/// `work_dir` exists.
pub async fn run(spec: CliSpec<'_>, cancel: &CancellationToken) -> Result<CliOutput, WorkerError> {
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .current_dir(&spec.work_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for var in spec.scrub_env {
        cmd.env_remove(var);
    }
    hide_console(&mut cmd);

    let mut child = cmd.spawn().map_err(|e| {
        WorkerError::Unreachable(format!("could not launch {}: {}", spec.display, e))
    })?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(spec.stdin_data.as_bytes())
            .await
            .map_err(|e| WorkerError::Provider(format!("{} stdin: {}", spec.display, e)))?;
        drop(stdin);
    }

    let output = tokio::select! {
        out = child.wait_with_output() => {
            out.map_err(|e| WorkerError::Provider(e.to_string()))?
        }
        _ = tokio::time::sleep(CLI_TIMEOUT) => {
            return Err(WorkerError::Unreachable(format!("{} timed out", spec.display)));
        }
        _ = cancel.cancelled() => {
            return Err(WorkerError::Cancelled);
        }
    };

    Ok(CliOutput {
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        success: output.status.success(),
    })
}

/// The original substring heuristics for "this failed because you're not
/// signed in", applied to combined output (lowercased).
pub fn looks_like_auth_failure(combined: &str, extra_markers: &[&str]) -> bool {
    let lower = combined.to_lowercase();
    if lower.contains("auth") || lower.contains("log in") || lower.contains("login") {
        return true;
    }
    extra_markers.iter().any(|m| lower.contains(m))
}

/// Last 300 characters (char-based, like the original).
pub fn tail_300(text: &str) -> String {
    let tail: String = text
        .chars()
        .rev()
        .take(300)
        .collect::<Vec<_>>()
        .iter()
        .rev()
        .collect();
    tail.trim().to_string()
}

/// `.cmd`/`.bat` shims (npm) must be launched through cmd.exe.
pub fn wrap_windows_shim(path: &Path) -> (String, Vec<String>) {
    let p = path.to_string_lossy().to_string();
    if p.to_lowercase().ends_with(".cmd") || p.to_lowercase().ends_with(".bat") {
        ("cmd".to_string(), vec!["/C".to_string(), p])
    } else {
        (p, Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_sniffing_matches_original() {
        assert!(looks_like_auth_failure("Error: please LOG IN first", &[]));
        assert!(looks_like_auth_failure("authentication expired", &[]));
        assert!(looks_like_auth_failure(
            "HTTP 401 Unauthorized",
            &["401", "unauthorized"]
        ));
        assert!(!looks_like_auth_failure("HTTP 401", &[])); // claude's list has no "401"
        assert!(!looks_like_auth_failure(
            "model overloaded",
            &["401", "unauthorized"]
        ));
    }

    #[test]
    fn tail_is_300_chars_trimmed() {
        let long = format!("{}end", "x".repeat(500));
        let t = tail_300(&long);
        assert_eq!(t.chars().count(), 300);
        assert!(t.ends_with("end"));
        assert_eq!(tail_300("  short  "), "short");
    }

    // Paths here are synthetic; they avoid the real %APPDATA% shape so the
    // release scanner's "no user-profile paths" rule needs no exceptions.
    #[test]
    fn windows_shims_wrapped_through_cmd() {
        const SHIM: &str = r"D:\tools\npm\claude.CMD";
        let (prog, args) = wrap_windows_shim(Path::new(SHIM));
        assert_eq!(prog, "cmd");
        assert_eq!(args, vec!["/C".to_string(), SHIM.to_string()]);

        let (prog, args) = wrap_windows_shim(Path::new(r"D:\bin\claude.exe"));
        assert_eq!(prog, r"D:\bin\claude.exe");
        assert!(args.is_empty());
    }

    #[test]
    fn temp_work_dir_is_unique_and_removed_on_drop() {
        let a = TempWorkDir::create("test").expect("create a");
        let b = TempWorkDir::create("test").expect("create b");
        assert_ne!(a.path(), b.path());
        assert!(a.path().is_dir());
        assert!(b.path().is_dir());
        assert!(a
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.starts_with("fusion-test-"))
            .unwrap_or(false));

        // Contents go with the directory.
        let inner = a.path().join("reply.md");
        std::fs::write(&inner, "x").expect("write");
        let (path_a, path_b) = (a.path().to_path_buf(), b.path().to_path_buf());
        drop(a);
        drop(b);
        assert!(!path_a.exists());
        assert!(!inner.exists());
        assert!(!path_b.exists());
    }

    #[tokio::test]
    async fn runs_a_real_process_and_captures_output() {
        // cmd.exe is always present on the Windows target this app supports.
        let temp = TempWorkDir::create("test").expect("temp dir");
        let spec = CliSpec {
            display: "probe",
            program: "cmd".into(),
            args: vec!["/C".into(), "echo hello-from-cli".into()],
            stdin_data: String::new(),
            work_dir: temp.path().to_path_buf(),
            scrub_env: &[],
        };
        let out = run(spec, &CancellationToken::new()).await.expect("run");
        assert!(out.success);
        assert!(out.stdout.contains("hello-from-cli"));
    }

    #[tokio::test]
    async fn missing_binary_is_unreachable() {
        let temp = TempWorkDir::create("test").expect("temp dir");
        let spec = CliSpec {
            display: "ghost",
            program: "definitely-not-a-real-binary-远".into(),
            args: vec![],
            stdin_data: String::new(),
            work_dir: temp.path().to_path_buf(),
            scrub_env: &[],
        };
        match run(spec, &CancellationToken::new()).await {
            Err(WorkerError::Unreachable(msg)) => {
                assert!(msg.starts_with("could not launch ghost:"))
            }
            other => panic!("expected Unreachable, got {:?}", other.map(|_| ())),
        }
    }

    #[tokio::test]
    async fn cancellation_kills_the_child() {
        let cancel = CancellationToken::new();
        let temp = TempWorkDir::create("test").expect("temp dir");
        let spec = CliSpec {
            display: "sleeper",
            program: "cmd".into(),
            // A ping loop as a portable "sleep 30" on Windows.
            args: vec!["/C".into(), "ping -n 30 127.0.0.1 > NUL".into()],
            stdin_data: String::new(),
            work_dir: temp.path().to_path_buf(),
            scrub_env: &[],
        };
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            c2.cancel();
        });
        let started = std::time::Instant::now();
        let result = run(spec, &cancel).await;
        assert!(matches!(result, Err(WorkerError::Cancelled)));
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
