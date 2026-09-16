// Persisted UI state: has the first-run setup wizard been completed, has the
// onboarding tour been seen. Stored as its own JSON blob under the settings
// key "ui_state" so the AppConfig shape (and therefore the get_config /
// set_config IPC contract) is untouched.
//
// `#[serde(default)]` is deliberate: a future field must not invalidate the
// state written by an older build — an unknown-shaped or corrupt blob falls
// back to defaults, which simply means "show onboarding again" rather than an
// error the user cannot clear.

use serde::{Deserialize, Serialize};

pub const UI_STATE_KEY: &str = "ui_state";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct UiState {
    /// The first-run setup wizard has been completed or explicitly skipped.
    pub setup_complete: bool,
    /// The onboarding tour has been finished or skipped.
    pub tour_completed: bool,
}

impl UiState {
    pub fn from_stored(raw: Option<String>) -> UiState {
        raw.and_then(|s| serde_json::from_str::<UiState>(&s).ok())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_state_means_first_run() {
        let s = UiState::from_stored(None);
        assert!(!s.setup_complete);
        assert!(!s.tour_completed);
    }

    #[test]
    fn corrupt_state_falls_back_to_first_run() {
        assert_eq!(
            UiState::from_stored(Some("{not json".into())),
            UiState::default()
        );
    }

    #[test]
    fn partial_state_keeps_known_fields() {
        // Written by a build that only knew about setup_complete.
        let s = UiState::from_stored(Some(r#"{"setup_complete":true}"#.into()));
        assert!(s.setup_complete);
        assert!(!s.tour_completed);
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let s = UiState::from_stored(Some(
            r#"{"setup_complete":true,"tour_completed":true,"from_the_future":42}"#.into(),
        ));
        assert!(s.setup_complete && s.tour_completed);
    }

    #[test]
    fn round_trips() {
        let s = UiState {
            setup_complete: true,
            tour_completed: true,
        };
        let raw = serde_json::to_string(&s).expect("json");
        assert_eq!(UiState::from_stored(Some(raw)), s);
    }
}
