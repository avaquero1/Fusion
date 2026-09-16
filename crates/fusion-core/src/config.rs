// AppConfig: shape, defaults, load-normalization and validation. Defaults
// mirror the original commands.rs (with the NVIDIA slots' current default
// models). Normalization adds the panel dedupe from NEW-ARCHITECTURE §5.1
// (duplicate entries were representable via hand-edited config even though
// the UI prevented them); `validate` ports the current app's validate_config
// so the command layer and the run service reject the same shapes with the
// same messages.

use crate::limits::{MAX_PANELISTS, MODEL_NAME_CHAR_CAP};
use crate::workers;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const CONFIG_KEY: &str = "config";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AppConfig {
    pub fuse: bool,
    pub chat_worker: String,
    pub panel: Vec<String>,
    pub judge: Option<String>,
    pub synth: String,
    pub models: HashMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut models = HashMap::new();
        for info in workers::worker_infos() {
            if !info.default_model.is_empty() {
                models.insert(info.id.to_string(), info.default_model.to_string());
            }
        }
        AppConfig {
            fuse: false,
            chat_worker: "claude".into(),
            panel: vec![
                "claude".into(),
                "kimi".into(),
                "glm".into(),
                "minimax".into(),
            ],
            judge: Some("glm".into()),
            synth: "claude".into(),
            models,
        }
    }
}

/// "Known" means present in the worker registry.
fn known_worker(id: &str) -> bool {
    workers::worker_infos().iter().any(|worker| worker.id == id)
}

impl AppConfig {
    /// Parse a stored config; corrupt or missing JSON silently falls back to
    /// defaults (original behavior). The result is normalized, then validated:
    /// a hand-edited config that names an unknown worker (or breaks any other
    /// rule in `validate`) is replaced by `AppConfig::default()` rather than
    /// leaving the app without a usable config — the UI cannot open Settings
    /// without one, so there would be no way to repair it from inside the app.
    pub fn from_stored(raw: Option<String>) -> AppConfig {
        let mut config = raw
            .and_then(|s| serde_json::from_str::<AppConfig>(&s).ok())
            .unwrap_or_default();
        config.normalize();
        if config.validate().is_err() {
            return AppConfig::default();
        }
        config
    }

    /// Order-preserving panel dedupe.
    pub fn normalize(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.panel.retain(|id| seen.insert(id.clone()));
    }

    /// Reject a config the runner could not honour: every cast member must be
    /// a known worker, the panel must be non-empty, bounded and free of
    /// duplicates, and model overrides must name known workers and stay
    /// within `MODEL_NAME_CHAR_CAP`. Messages are user-facing (Settings shows
    /// them verbatim).
    pub fn validate(&self) -> Result<(), String> {
        if !known_worker(&self.chat_worker) {
            return Err("Solo chat worker is invalid".into());
        }
        if !known_worker(&self.synth) {
            return Err("Synthesizer is invalid".into());
        }
        if self.panel.is_empty() {
            return Err("Select at least one panelist".into());
        }
        if self.panel.len() > MAX_PANELISTS {
            return Err(format!(
                "A panel can contain at most {} workers",
                MAX_PANELISTS
            ));
        }
        let mut unique = std::collections::HashSet::new();
        for worker in &self.panel {
            if !known_worker(worker) {
                return Err(format!("Unknown panel worker '{}'", worker));
            }
            if !unique.insert(worker) {
                return Err(format!("Panel worker '{}' is duplicated", worker));
            }
        }
        if let Some(judge) = &self.judge {
            if !known_worker(judge) {
                return Err("Judge is invalid".into());
            }
        }
        for (worker, model) in &self.models {
            if !known_worker(worker) {
                return Err(format!("Unknown model worker '{}'", worker));
            }
            if model.chars().count() > MODEL_NAME_CHAR_CAP {
                return Err(format!("Model name for '{}' is too long", worker));
            }
        }
        Ok(())
    }

    /// Model for a worker: the configured override when non-blank, else the
    /// worker's compiled-in default, else empty.
    pub fn model_for(&self, worker_id: &str) -> String {
        if let Some(m) = self.models.get(worker_id) {
            if !m.trim().is_empty() {
                return m.clone();
            }
        }
        workers::worker_infos()
            .iter()
            .find(|w| w.id == worker_id)
            .map(|w| w.default_model.to_string())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Golden: the default cast from the original commands.rs, with the NVIDIA
    // slots' current default models.
    #[test]
    fn defaults_pin_cast_and_slot_models() {
        let c = AppConfig::default();
        assert!(!c.fuse);
        assert_eq!(c.chat_worker, "claude");
        assert_eq!(c.panel, vec!["claude", "kimi", "glm", "minimax"]);
        assert_eq!(c.judge.as_deref(), Some("glm"));
        assert_eq!(c.synth, "claude");
        assert_eq!(
            c.models.get("claude").map(String::as_str),
            Some("claude-sonnet-5")
        );
        assert_eq!(
            c.models.get("kimi").map(String::as_str),
            Some("moonshotai/kimi-k3")
        );
        assert_eq!(
            c.models.get("glm").map(String::as_str),
            Some("deepseek-ai/deepseek-v4-pro-0813")
        );
        assert_eq!(
            c.models.get("minimax").map(String::as_str),
            Some("MiniMax-M3")
        );
        assert!(!c.models.contains_key("codex"));
    }

    #[test]
    fn corrupt_config_falls_back_to_defaults() {
        let c = AppConfig::from_stored(Some("{not json".into()));
        assert_eq!(c.chat_worker, "claude");
        assert!(AppConfig::from_stored(None).panel.len() == 4);
    }

    #[test]
    fn invalid_stored_config_falls_back_to_defaults() {
        // Well-formed JSON that names a worker the registry does not know.
        let stored = AppConfig {
            chat_worker: "nope".into(),
            ..AppConfig::default()
        };
        let raw = serde_json::to_string(&stored).expect("json");
        let c = AppConfig::from_stored(Some(raw));
        assert_eq!(c.chat_worker, "claude");
        assert!(c.validate().is_ok());

        // An empty panel is equally unusable and is replaced the same way.
        let stored = AppConfig {
            panel: vec![],
            ..AppConfig::default()
        };
        let raw = serde_json::to_string(&stored).expect("json");
        let c = AppConfig::from_stored(Some(raw));
        assert_eq!(c.panel.len(), 4);

        // A valid stored config survives untouched.
        let stored = AppConfig {
            chat_worker: "minimax".into(),
            ..AppConfig::default()
        };
        let raw = serde_json::to_string(&stored).expect("json");
        assert_eq!(AppConfig::from_stored(Some(raw)).chat_worker, "minimax");
    }

    #[test]
    fn panel_dedupe_preserves_order() {
        let mut c = AppConfig {
            panel: vec!["glm".into(), "claude".into(), "glm".into(), "kimi".into()],
            ..AppConfig::default()
        };
        c.normalize();
        assert_eq!(c.panel, vec!["glm", "claude", "kimi"]);
    }

    #[test]
    fn blank_model_override_falls_back_to_default() {
        let mut c = AppConfig::default();
        c.models.insert("claude".into(), "  ".into());
        assert_eq!(c.model_for("claude"), "claude-sonnet-5");
        c.models.insert("claude".into(), "claude-opus-4-8".into());
        assert_eq!(c.model_for("claude"), "claude-opus-4-8");
        assert_eq!(c.model_for("nope"), "");
    }

    /// The validation message for a config that must be rejected.
    fn err(config: &AppConfig) -> String {
        config.validate().expect_err("config must be rejected")
    }

    #[test]
    fn default_config_is_valid() {
        assert!(AppConfig::default().validate().is_ok());
    }

    #[test]
    fn empty_and_duplicate_panels_are_rejected() {
        let mut config = AppConfig::default();
        config.panel.clear();
        assert_eq!(err(&config), "Select at least one panelist");

        config.panel = vec!["claude".into(), "claude".into()];
        assert_eq!(err(&config), "Panel worker 'claude' is duplicated");

        config.panel = vec!["claude".to_string(); MAX_PANELISTS + 1];
        assert_eq!(
            err(&config),
            format!("A panel can contain at most {} workers", MAX_PANELISTS)
        );
    }

    #[test]
    fn unknown_workers_and_oversized_models_are_rejected() {
        let mut config = AppConfig {
            chat_worker: "unknown".into(),
            ..AppConfig::default()
        };
        assert_eq!(err(&config), "Solo chat worker is invalid");

        config = AppConfig {
            synth: "unknown".into(),
            ..AppConfig::default()
        };
        assert_eq!(err(&config), "Synthesizer is invalid");

        config = AppConfig {
            panel: vec!["claude".into(), "unknown".into()],
            ..AppConfig::default()
        };
        assert_eq!(err(&config), "Unknown panel worker 'unknown'");

        config = AppConfig {
            judge: Some("unknown".into()),
            ..AppConfig::default()
        };
        assert_eq!(err(&config), "Judge is invalid");

        config = AppConfig::default();
        config.models.insert("unknown".into(), "m".into());
        assert_eq!(err(&config), "Unknown model worker 'unknown'");

        config = AppConfig::default();
        config
            .models
            .insert("claude".into(), "x".repeat(MODEL_NAME_CHAR_CAP + 1));
        assert_eq!(err(&config), "Model name for 'claude' is too long");

        // Exactly at the cap is fine.
        config
            .models
            .insert("claude".into(), "x".repeat(MODEL_NAME_CHAR_CAP));
        assert!(config.validate().is_ok());
    }
}
