// Worker registry: ids, display names, credential needs, default models,
// readiness. Same data as the original workers/mod.rs (with the two NVIDIA
// entries now generic slots); readiness probes are injected via the
// `Environment` trait so this stays I/O-free.

use crate::types::WorkerInfo;
use crate::Environment;

pub fn worker_infos() -> Vec<WorkerInfo> {
    vec![
        WorkerInfo {
            id: "claude",
            name: "Claude",
            needs: "claude",
            default_model: "claude-sonnet-5",
        },
        WorkerInfo {
            id: "codex",
            name: "Codex",
            needs: "codex",
            default_model: "",
        },
        WorkerInfo {
            id: "minimax",
            name: "MiniMax M3",
            needs: "minimax",
            default_model: "MiniMax-M3",
        },
        // Two NVIDIA-hosted slots. The ids stay "kimi"/"glm" for saved-config
        // and run-history compatibility, but a slot runs whatever model the
        // operator picks from the live build.nvidia.com list — NIM retires
        // third-party models often (Kimi K2.6 and GLM-5.2 both went end-of-
        // life in Aug 2026), so no version number lives in the label.
        WorkerInfo {
            id: "kimi",
            name: "NVIDIA slot 1",
            needs: "nvidia",
            default_model: "moonshotai/kimi-k3",
        },
        WorkerInfo {
            id: "glm",
            name: "NVIDIA slot 2",
            needs: "nvidia",
            default_model: "deepseek-ai/deepseek-v4-pro-0813",
        },
    ]
}

/// Whether a worker is usable RIGHT NOW (credential saved or ambient session
/// present). The pre-flight check uses this to fail loud before a run starts —
/// a panel must never silently shrink.
pub fn is_ready(worker_id: &str, env: &dyn Environment) -> bool {
    match worker_id {
        "claude" => env.secret_present("claude") || env.claude_ambient(),
        "codex" => env.codex_available(),
        "minimax" => env.secret_present("minimax"),
        "kimi" | "glm" => env.secret_present("nvidia"),
        _ => false,
    }
}

pub fn display_name(worker_id: &str) -> &'static str {
    match worker_id {
        "claude" => "Claude",
        "codex" => "Codex",
        "minimax" => "MiniMax M3",
        "kimi" => "NVIDIA slot 1",
        "glm" => "NVIDIA slot 2",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeEnv {
        secrets: Vec<&'static str>,
        claude_ambient: bool,
        codex: bool,
    }
    impl Environment for FakeEnv {
        fn secret_present(&self, account: &str) -> bool {
            self.secrets.contains(&account)
        }
        fn claude_ambient(&self) -> bool {
            self.claude_ambient
        }
        fn codex_available(&self) -> bool {
            self.codex
        }
    }

    // Golden: ids, order and credential needs are part of the saved-config
    // contract; the NVIDIA entries are generic slots with swappable defaults.
    #[test]
    fn registry_pins_ids_order_needs_and_slot_defaults() {
        let infos = worker_infos();
        let ids: Vec<_> = infos.iter().map(|w| w.id).collect();
        assert_eq!(ids, vec!["claude", "codex", "minimax", "kimi", "glm"]);
        assert_eq!(infos[1].default_model, "");
        assert_eq!(infos[3].needs, "nvidia");
        assert_eq!(infos[4].needs, "nvidia");
        assert_eq!(infos[3].name, "NVIDIA slot 1");
        assert_eq!(infos[3].default_model, "moonshotai/kimi-k3");
        assert_eq!(infos[4].name, "NVIDIA slot 2");
        assert_eq!(infos[4].default_model, "deepseek-ai/deepseek-v4-pro-0813");
    }

    #[test]
    fn readiness_rules() {
        let none = FakeEnv {
            secrets: vec![],
            claude_ambient: false,
            codex: false,
        };
        assert!(!is_ready("claude", &none));
        assert!(!is_ready("kimi", &none));
        assert!(!is_ready("unknown", &none));

        let ambient = FakeEnv {
            secrets: vec![],
            claude_ambient: true,
            codex: true,
        };
        assert!(is_ready("claude", &ambient));
        assert!(is_ready("codex", &ambient));

        let keyed = FakeEnv {
            secrets: vec!["nvidia", "minimax"],
            claude_ambient: false,
            codex: false,
        };
        assert!(is_ready("kimi", &keyed));
        assert!(is_ready("glm", &keyed));
        assert!(is_ready("minimax", &keyed));
    }

    // Golden: display names feed the preflight error and the prompt drafts
    // block, so they are pinned here.
    #[test]
    fn display_names_pin_slot_labels() {
        assert_eq!(display_name("claude"), "Claude");
        assert_eq!(display_name("minimax"), "MiniMax M3");
        assert_eq!(display_name("kimi"), "NVIDIA slot 1");
        assert_eq!(display_name("glm"), "NVIDIA slot 2");
        assert_eq!(display_name("bogus"), "Unknown");
    }
}
