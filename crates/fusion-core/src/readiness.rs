// Readiness: which workers are usable right now, and which members of the
// CURRENTLY configured cast are missing.
//
// This is the single source of truth for three callers that must never
// disagree: the send-time preflight in `run.rs`, the code that actually picks
// the workers (`run_reply`), and the UI gating that keeps unusable features
// disabled instead of letting them fail.
//
// Deviation from the original prototype (deliberate, see SPEC.md): the
// prototype's preflight branched on `fuse` alone while its runner branched on
// `fuse && !panel.is_empty()`. With Fuse on and every panel chip deselected
// the two disagreed — it demanded a judge and synthesizer, then ran a solo
// chat. Reproducing that faithfully would surface as "Claude is not
// connected" on a configuration that would actually have worked, so the
// condition is unified here on the runner's rule.

use crate::config::AppConfig;
use crate::{workers, Environment};
use serde::Serialize;
use std::collections::HashMap;

/// True when the next reply runs the fusion pipeline rather than a solo chat.
/// Must stay identical to the branch in `run::RunService::run_reply`.
pub fn is_fused(config: &AppConfig) -> bool {
    config.fuse && !config.panel.is_empty()
}

/// Worker ids the next reply will require, sorted and deduplicated.
pub fn required_cast(config: &AppConfig) -> Vec<String> {
    let mut required: Vec<String> = if is_fused(config) {
        let mut r = config.panel.clone();
        if let Some(j) = &config.judge {
            r.push(j.clone());
        }
        r.push(config.synth.clone());
        r
    } else {
        vec![config.chat_worker.clone()]
    };
    required.sort();
    required.dedup();
    required
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Readiness {
    /// Every known worker id -> usable right now (credential or ambient session).
    pub ready: HashMap<String, bool>,
    /// Worker ids the current cast needs but cannot use.
    pub missing_ids: Vec<String>,
    /// Display names for `missing_ids`, in the same order (UI copy).
    pub missing: Vec<String>,
    /// Worker ids the current cast needs (whether ready or not).
    pub required: Vec<String>,
    /// The current configuration can send a message right now.
    pub can_send: bool,
    /// At least one worker anywhere is usable (drives "no credentials at all"
    /// first-run messaging).
    pub any_ready: bool,
}

pub fn compute(config: &AppConfig, env: &dyn Environment) -> Readiness {
    let ready: HashMap<String, bool> = workers::worker_infos()
        .iter()
        .map(|info| (info.id.to_string(), workers::is_ready(info.id, env)))
        .collect();

    let required = required_cast(config);
    let missing_ids: Vec<String> = required
        .iter()
        .filter(|id| !ready.get(*id).copied().unwrap_or(false))
        .cloned()
        .collect();
    let missing: Vec<String> = missing_ids
        .iter()
        .map(|id| workers::display_name(id).to_string())
        .collect();

    Readiness {
        any_ready: ready.values().any(|r| *r),
        can_send: missing_ids.is_empty(),
        missing_ids,
        missing,
        required,
        ready,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Env(Vec<&'static str>);
    impl Environment for Env {
        fn secret_present(&self, account: &str) -> bool {
            self.0.contains(&account)
        }
        fn claude_ambient(&self) -> bool {
            self.0.contains(&"claude_ambient")
        }
        fn codex_available(&self) -> bool {
            self.0.contains(&"codex")
        }
    }

    fn fused_config() -> AppConfig {
        AppConfig {
            fuse: true,
            panel: vec!["claude".into(), "kimi".into()],
            judge: Some("glm".into()),
            synth: "claude".into(),
            ..AppConfig::default()
        }
    }

    #[test]
    fn required_cast_solo_is_chat_worker_only() {
        let config = AppConfig::default(); // fuse off, chat_worker claude
        assert_eq!(required_cast(&config), vec!["claude"]);
    }

    #[test]
    fn required_cast_fused_is_panel_judge_synth_sorted_deduped() {
        assert_eq!(
            required_cast(&fused_config()),
            vec!["claude", "glm", "kimi"]
        );
    }

    #[test]
    fn required_cast_omits_judge_when_none() {
        let config = AppConfig {
            judge: None,
            ..fused_config()
        };
        assert_eq!(required_cast(&config), vec!["claude", "kimi"]);
    }

    // Fuse on with an empty panel runs a SOLO chat (see run_reply), so the
    // cast is the solo chat worker only. The prototype's preflight disagreed
    // with its own runner here and would have blocked a workable setup.
    #[test]
    fn fused_with_empty_panel_falls_back_to_the_solo_worker() {
        let config = AppConfig {
            panel: vec![],
            chat_worker: "minimax".into(),
            ..fused_config()
        };
        assert!(!is_fused(&config));
        assert_eq!(required_cast(&config), vec!["minimax"]);
    }

    #[test]
    fn is_fused_matches_the_runner_branch() {
        assert!(is_fused(&fused_config()));
        assert!(!is_fused(&AppConfig::default())); // fuse off
        assert!(!is_fused(&AppConfig {
            panel: vec![],
            ..fused_config()
        }));
    }

    #[test]
    fn nothing_connected_blocks_sending() {
        let r = compute(&AppConfig::default(), &Env(vec![]));
        assert!(!r.can_send);
        assert!(!r.any_ready);
        assert_eq!(r.missing, vec!["Claude"]);
        assert_eq!(r.missing_ids, vec!["claude"]);
        assert_eq!(r.ready.get("claude"), Some(&false));
    }

    #[test]
    fn ambient_claude_satisfies_solo_chat() {
        let r = compute(&AppConfig::default(), &Env(vec!["claude_ambient"]));
        assert!(r.can_send);
        assert!(r.any_ready);
        assert!(r.missing.is_empty());
    }

    #[test]
    fn shared_nvidia_key_readies_both_kimi_and_glm() {
        let r = compute(&fused_config(), &Env(vec!["nvidia"]));
        assert_eq!(r.ready.get("kimi"), Some(&true));
        assert_eq!(r.ready.get("glm"), Some(&true));
        // Claude is still missing, so the fused cast cannot run.
        assert!(!r.can_send);
        assert_eq!(r.missing, vec!["Claude"]);
    }

    #[test]
    fn full_cast_ready_can_send() {
        let r = compute(&fused_config(), &Env(vec!["claude", "nvidia"]));
        assert!(r.can_send);
        assert!(r.missing.is_empty());
        assert_eq!(r.required, vec!["claude", "glm", "kimi"]);
    }

    #[test]
    fn missing_names_match_preflight_wording() {
        let r = compute(&fused_config(), &Env(vec![]));
        // Same display names the send-time error uses, in sorted cast order.
        assert_eq!(r.missing, vec!["Claude", "NVIDIA slot 2", "NVIDIA slot 1"]);
    }
}
