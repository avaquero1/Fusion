// Secrets live in the OS keystore (Windows Credential Manager via the keyring
// crate), never in SQLite or config files. The frontend can set, clear, and
// query presence — no function ever returns a secret to the webview.
//
// Service and account names are unchanged from the original app, so keys
// saved by the original installation keep working.

use keyring::Entry;

const SERVICE: &str = "fusion-app";

/// Accounts: "claude" (setup-token or sk-ant key), "minimax", "nvidia".
pub fn set(account: &str, value: &str) -> Result<(), String> {
    Entry::new(SERVICE, account)
        .and_then(|e| e.set_password(value))
        .map_err(|e| e.to_string())
}

pub fn get(account: &str) -> Option<String> {
    Entry::new(SERVICE, account)
        .ok()
        .and_then(|e| e.get_password().ok())
        .filter(|s| !s.trim().is_empty())
}

pub fn clear(account: &str) -> Result<(), String> {
    match Entry::new(SERVICE, account) {
        Ok(e) => match e.delete_credential() {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        },
        Err(e) => Err(e.to_string()),
    }
}

pub fn has(account: &str) -> bool {
    get(account).is_some()
}
