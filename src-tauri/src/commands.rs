// The Tauri command surface: the 22 commands ported from the original app,
// plus live_snapshot, readiness, get_ui_state, set_ui_state, clear_all_secrets
// and open_external (28 in total). Each is a thin translation onto the store
// and run services. The ported commands keep their names, argument shapes,
// return shapes and error strings verbatim (REVIEW.md §3.1).
//
// Input hardening lives at this boundary: `set_config` validates before
// persisting, `set_secret`/`clear_secret` accept only the keystore accounts
// the worker registry declares (and cap the secret length), and
// `send_message` takes the client-generated request id so the live bubble
// exists before the first delta can arrive.

use crate::state::AppState;
use fusion_core::config::{AppConfig, CONFIG_KEY};
use fusion_core::limits::SECRET_CHAR_CAP;
use fusion_core::readiness::Readiness;
use fusion_core::run::LiveSnapshot;
use fusion_core::types::{
    ChatMessage, Conversation, Folder, Message, PromptRequest, RunDetails, WorkerInfo,
};
use fusion_core::ui_state::{UiState, UI_STATE_KEY};
use fusion_core::{workers, Repo};
use serde::Serialize;
use std::collections::BTreeSet;
use tauri::State;

// ---------- Conversations ----------

#[tauri::command]
pub async fn list_conversations(state: State<'_, AppState>) -> Result<Vec<Conversation>, String> {
    state.store.list_conversations().await
}

#[tauri::command]
pub async fn search_conversations(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<Conversation>, String> {
    if query.trim().is_empty() {
        state.store.list_conversations().await
    } else {
        state
            .store
            .search_conversations(query.trim().to_string())
            .await
    }
}

#[tauri::command]
pub async fn create_conversation(state: State<'_, AppState>) -> Result<Conversation, String> {
    state.store.create_conversation("New chat".into()).await
}

#[tauri::command]
pub async fn rename_conversation(
    state: State<'_, AppState>,
    id: i64,
    title: String,
) -> Result<(), String> {
    state.store.rename_conversation(id, title).await
}

/// Cancels any live run first (decision B2), then deletes; FK cascade removes
/// messages and runs.
#[tauri::command]
pub async fn delete_conversation(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    state.runs.cancel(id);
    state.store.delete_conversation(id).await
}

// ---------- Project folders ----------

#[tauri::command]
pub async fn list_folders(state: State<'_, AppState>) -> Result<Vec<Folder>, String> {
    state.store.list_folders().await
}

#[tauri::command]
pub async fn create_folder(state: State<'_, AppState>, name: String) -> Result<Folder, String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("empty name".into());
    }
    state.store.create_folder(name).await
}

#[tauri::command]
pub async fn rename_folder(
    state: State<'_, AppState>,
    id: i64,
    name: String,
) -> Result<(), String> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("empty name".into());
    }
    state.store.rename_folder(id, name).await
}

#[tauri::command]
pub async fn delete_folder(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    state.store.delete_folder(id).await
}

#[tauri::command]
pub async fn set_conversation_folder(
    state: State<'_, AppState>,
    conversation_id: i64,
    folder_id: Option<i64>,
) -> Result<(), String> {
    state
        .store
        .set_conversation_folder(conversation_id, folder_id)
        .await
}

#[tauri::command]
pub async fn get_messages(
    state: State<'_, AppState>,
    conversation_id: i64,
) -> Result<Vec<Message>, String> {
    state.store.get_messages(conversation_id).await
}

#[tauri::command]
pub async fn get_run(
    state: State<'_, AppState>,
    message_id: i64,
) -> Result<Option<RunDetails>, String> {
    state.store.get_run_for_message(message_id).await
}

// ---------- Settings ----------

#[tauri::command]
pub async fn get_config(state: State<'_, AppState>) -> Result<AppConfig, String> {
    Ok(state.runs.load_config().await)
}

#[tauri::command]
pub async fn set_config(state: State<'_, AppState>, config: AppConfig) -> Result<(), String> {
    config.validate()?;
    let raw = serde_json::to_string(&config).map_err(|e| e.to_string())?;
    state.store.set_setting(CONFIG_KEY.into(), raw).await
}

#[tauri::command]
pub fn list_workers() -> Vec<WorkerInfo> {
    workers::worker_infos()
}

/// The keystore accounts Fusion may read or write, derived from the worker
/// registry so a new provider cannot be forgotten here. "codex" is an ambient
/// CLI sign-in, not a stored key, so it is never a keystore account.
fn keystore_accounts() -> BTreeSet<&'static str> {
    workers::worker_infos()
        .iter()
        .map(|w| w.needs)
        .filter(|needs| *needs != "codex")
        .collect()
}

/// Store one provider key. The account must be one the registry declares —
/// the webview must not be able to write arbitrary Credential Manager
/// entries — and the value is capped so a pasted blob cannot be persisted.
#[tauri::command]
pub fn set_secret(account: String, value: String) -> Result<(), String> {
    if !keystore_accounts().contains(account.as_str()) {
        return Err("unsupported secret account".into());
    }
    if value.trim().is_empty() {
        return Err("empty value".into());
    }
    if value.chars().count() > SECRET_CHAR_CAP {
        return Err("secret is too long".into());
    }
    fusion_secrets::set(&account, value.trim())
}

#[tauri::command]
pub fn clear_secret(account: String) -> Result<(), String> {
    if !keystore_accounts().contains(account.as_str()) {
        return Err("unsupported secret account".into());
    }
    fusion_secrets::clear(&account)
}

/// Remove every stored credential. Uninstalling Windows software does not
/// touch the Credential Manager, so this is the in-app way to leave nothing
/// behind (documented in Settings → Help & data).
#[tauri::command]
pub fn clear_all_secrets() -> Result<(), String> {
    let mut first_error: Option<String> = None;
    for account in keystore_accounts() {
        if let Err(e) = fusion_secrets::clear(account) {
            first_error.get_or_insert(e);
        }
    }
    match first_error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Open one of a fixed set of provider/help pages in the user's browser.
///
/// An allowlist rather than a general "open any URL" bridge: this webview
/// renders model-authored markdown, so a generic opener would be an abuse
/// surface. Everything the UI links to is listed here.
const ALLOWED_LINKS: [&str; 4] = [
    "https://console.anthropic.com/settings/keys",
    "https://platform.minimax.io",
    "https://build.nvidia.com",
    "https://developer.microsoft.com/microsoft-edge/webview2/",
];

#[tauri::command]
pub fn open_external(url: String) -> Result<(), String> {
    if !ALLOWED_LINKS.contains(&url.as_str()) {
        return Err("that link is not on Fusion's allowed list".into());
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let verb: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: both buffers are NUL-terminated and outlive the call; the
        // remaining pointer arguments are optional and passed as null.
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        // ShellExecuteW reports success with a value greater than 32.
        if (result as isize) <= 32 {
            return Err("could not open your browser".into());
        }
    }
    Ok(())
}

#[tauri::command]
pub fn secret_status() -> std::collections::HashMap<String, bool> {
    let mut map = std::collections::HashMap::new();
    map.insert("claude".into(), fusion_secrets::has("claude"));
    map.insert(
        "claude_ambient".into(),
        fusion_providers::discover::claude_ambient_available(),
    );
    map.insert("minimax".into(), fusion_secrets::has("minimax"));
    map.insert("nvidia".into(), fusion_secrets::has("nvidia"));
    map.insert(
        "codex".into(),
        fusion_providers::discover::codex_available(),
    );
    map
}

/// Which workers are usable right now and which members of the configured
/// cast are missing. Drives feature gating in the UI — the same computation
/// the send-time preflight uses.
#[tauri::command]
pub async fn readiness(state: State<'_, AppState>) -> Result<Readiness, String> {
    let config = state.runs.load_config().await;
    Ok(state.runs.readiness(&config))
}

/// First-run/onboarding flags (separate from AppConfig so the config IPC
/// contract is unchanged).
#[tauri::command]
pub async fn get_ui_state(state: State<'_, AppState>) -> Result<UiState, String> {
    Ok(UiState::from_stored(
        state
            .store
            .get_setting(UI_STATE_KEY.into())
            .await
            .ok()
            .flatten(),
    ))
}

#[tauri::command]
pub async fn set_ui_state(state: State<'_, AppState>, ui: UiState) -> Result<(), String> {
    let raw = serde_json::to_string(&ui).map_err(|e| e.to_string())?;
    state.store.set_setting(UI_STATE_KEY.into(), raw).await
}

#[tauri::command]
pub async fn list_models(
    state: State<'_, AppState>,
    provider: String,
) -> Result<Vec<String>, String> {
    fusion_providers::models::list_models(&state.http, &provider).await
}

#[derive(Serialize)]
pub struct TestResult {
    pub ok: bool,
    pub latency_ms: Option<u128>,
    pub detail: String,
}

/// Real one-shot prompt through the normal worker path. Any non-empty reply
/// counts as connected (parity P4 / decision Q6).
#[tauri::command]
pub async fn test_worker(
    state: State<'_, AppState>,
    worker_id: String,
) -> Result<TestResult, String> {
    use fusion_core::Provider;
    let config = state.runs.load_config().await;
    let model = config.model_for(&worker_id);
    let started = std::time::Instant::now();
    let cancel = tokio_util::sync::CancellationToken::new();
    let provider = fusion_providers::ProviderSet::new(state.http.clone());
    let mut sink = |_: &str| {};
    let result = provider
        .send_prompt(
            &worker_id,
            PromptRequest {
                system: "Health check. Reply with exactly: pong".into(),
                messages: vec![ChatMessage {
                    role: "user".into(),
                    content: "ping".into(),
                }],
                model,
            },
            &mut sink,
            &cancel,
        )
        .await;
    Ok(match result {
        Ok(_) => TestResult {
            ok: true,
            latency_ms: Some(started.elapsed().as_millis()),
            detail: "Connected".into(),
        },
        Err(e) => TestResult {
            ok: false,
            latency_ms: None,
            detail: e.to_string(),
        },
    })
}

// ---------- Chat ----------

/// The frontend generates `request_id` (`req-<conversation>-<uuid>`) so the
/// live bubble exists before the first delta arrives; the run service
/// validates its shape and echoes it back.
#[tauri::command]
pub async fn send_message(
    state: State<'_, AppState>,
    conversation_id: i64,
    content: String,
    request_id: String,
) -> Result<String, String> {
    state
        .runs
        .send_message(conversation_id, content, Some(request_id))
        .await
}

#[tauri::command]
pub fn cancel_reply(state: State<'_, AppState>, conversation_id: i64) {
    state.runs.cancel(conversation_id);
}

/// NEW: authoritative in-flight state so the frontend can resync on
/// conversation switch (NEW-ARCHITECTURE §1.2).
#[tauri::command]
pub fn live_snapshot(state: State<'_, AppState>, conversation_id: i64) -> Option<LiveSnapshot> {
    state.runs.live_snapshot(conversation_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keystore_accounts_are_exactly_the_registry_key_accounts() {
        let accounts: Vec<&str> = keystore_accounts().into_iter().collect();
        assert_eq!(accounts, vec!["claude", "minimax", "nvidia"]);
    }

    #[test]
    fn codex_is_never_a_keystore_account() {
        assert!(!keystore_accounts().contains("codex"));
        assert!(keystore_accounts().contains("nvidia"));
    }
}
