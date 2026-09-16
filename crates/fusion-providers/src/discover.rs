// Ambient discovery: where the Claude and Codex CLIs live and whether their
// sign-ins exist. All paths are Windows-specific by design (decision Q2) and
// are ports of the original claude.rs / codex.rs discovery, including the env
// overrides FUSION_CLAUDE_BIN, FUSION_CODEX_BIN, FUSION_DISABLE_CODEX.

use crate::cli_runner::wrap_windows_shim;
use std::path::PathBuf;

/// Resolve the claude CLI. Returns (program, args-prefix) — npm's `claude.cmd`
/// shim must be launched through cmd.exe.
pub fn find_claude_binary() -> Option<(String, Vec<String>)> {
    if let Ok(bin) = std::env::var("FUSION_CLAUDE_BIN") {
        if !bin.trim().is_empty() {
            return Some(wrap_windows_shim(&PathBuf::from(bin)));
        }
    }
    if let Some(home) = dirs::home_dir() {
        let native = home.join(".local").join("bin").join("claude.exe");
        if native.exists() {
            return Some(wrap_windows_shim(&native));
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        let npm = PathBuf::from(appdata).join("npm").join("claude.cmd");
        if npm.exists() {
            return Some(wrap_windows_shim(&npm));
        }
    }
    None
}

/// A signed-in local Claude Code session exists (binary + credentials file).
pub fn claude_ambient_available() -> bool {
    if find_claude_binary().is_none() {
        return false;
    }
    dirs::home_dir()
        .map(|h| h.join(".claude").join(".credentials.json").exists())
        .unwrap_or(false)
}

/// Codex sign-in detected (and not force-disabled).
pub fn codex_available() -> bool {
    if std::env::var("FUSION_DISABLE_CODEX").as_deref() == Ok("1") {
        return false;
    }
    dirs::home_dir()
        .map(|h| h.join(".codex").join("auth.json").exists())
        .unwrap_or(false)
}

/// The Windows installer doesn't add Codex to PATH; the binary lands at
/// %LOCALAPPDATA%\OpenAI\Codex\bin\<hash>\codex.exe — pick the most recently
/// modified version folder. Overridable via FUSION_CODEX_BIN.
pub fn find_codex_binary() -> String {
    if let Ok(bin) = std::env::var("FUSION_CODEX_BIN") {
        if !bin.trim().is_empty() {
            return bin;
        }
    }
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let bin_dir = PathBuf::from(local)
                .join("OpenAI")
                .join("Codex")
                .join("bin");
            if let Ok(entries) = std::fs::read_dir(&bin_dir) {
                let mut candidates: Vec<(std::time::SystemTime, PathBuf)> = entries
                    .flatten()
                    .filter_map(|e| {
                        let exe = e.path().join("codex.exe");
                        if exe.exists() {
                            let mtime = e.metadata().and_then(|m| m.modified()).ok()?;
                            Some((mtime, exe))
                        } else {
                            None
                        }
                    })
                    .collect();
                candidates.sort_by_key(|(mtime, _)| std::cmp::Reverse(*mtime));
                if let Some((_, exe)) = candidates.into_iter().next() {
                    return exe.to_string_lossy().to_string();
                }
            }
        }
    }
    "codex".to_string()
}
