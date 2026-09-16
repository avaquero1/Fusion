// History windowing and role-alternation normalization, extracted from the
// original commands.rs / claude.rs. The window is count-based AND
// char-budgeted (ported from the current app's send_message).

use crate::limits::HISTORY_CHAR_CAP;
use crate::types::{ChatMessage, Message};

pub const HISTORY_CAP: usize = 40;

/// The history sent to a worker: the pending user message last, preceded by
/// the most recent stored messages — at most `HISTORY_CAP - 1` of them, and
/// only while the running character total (pending message included) stays
/// within `HISTORY_CHAR_CAP`. Count-based AND char-budgeted.
pub fn window(messages: &[Message], pending: &str) -> Vec<ChatMessage> {
    let mut selected = Vec::new();
    let mut chars = pending.chars().count();
    for message in messages.iter().rev().take(HISTORY_CAP.saturating_sub(1)) {
        let message_chars = message.content.chars().count();
        if chars.saturating_add(message_chars) > HISTORY_CHAR_CAP {
            break;
        }
        chars = chars.saturating_add(message_chars);
        selected.push(ChatMessage {
            role: message.role.clone(),
            content: message.content.clone(),
        });
    }
    selected.reverse();
    selected.push(ChatMessage {
        role: "user".into(),
        content: pending.to_string(),
    });
    selected
}

/// Anthropic requires strictly alternating user/assistant roles; merge any
/// consecutive same-role messages with a blank line (original claude.rs).
pub fn normalize_alternation(messages: &[ChatMessage]) -> Vec<ChatMessage> {
    let mut out: Vec<ChatMessage> = Vec::new();
    for m in messages {
        match out.last_mut() {
            Some(last) if last.role == m.role => {
                last.content.push_str("\n\n");
                last.content.push_str(&m.content);
            }
            _ => out.push(m.clone()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: i64, role: &str, content: &str) -> Message {
        Message {
            id,
            conversation_id: 1,
            role: role.into(),
            worker_id: None,
            content: content.into(),
            created_at: 0,
        }
    }

    #[test]
    fn window_keeps_last_39_plus_pending_in_order() {
        let msgs: Vec<Message> = (0..50)
            .map(|i| msg(i, "user", &format!("m{}", i)))
            .collect();
        let w = window(&msgs, "pending");
        assert_eq!(w.len(), HISTORY_CAP);
        assert_eq!(w.first().map(|m| m.content.as_str()), Some("m11"));
        assert_eq!(w[38].content, "m49");
        assert_eq!(w.last().map(|m| m.content.as_str()), Some("pending"));
        assert_eq!(w.last().map(|m| m.role.as_str()), Some("user"));
    }

    #[test]
    fn window_char_budget_drops_older_messages() {
        // Three 50k-char messages plus a 10-char pending message: the newest
        // two fit (100_010), the third would cross HISTORY_CHAR_CAP.
        let big = "x".repeat(50_000);
        let msgs = vec![
            msg(1, "user", &big),
            msg(2, "assistant", &big),
            msg(3, "user", &big),
        ];
        let w = window(&msgs, "0123456789");
        assert_eq!(w.len(), 3);
        assert_eq!(w[0].role, "assistant");
        assert_eq!(w[1].role, "user");
        assert_eq!(w[2].content, "0123456789");

        // A single stored message that alone busts the budget is skipped, but
        // the pending message is always sent.
        let huge = "y".repeat(HISTORY_CHAR_CAP);
        let w = window(&[msg(1, "assistant", &huge)], "q");
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].content, "q");
    }

    #[test]
    fn window_with_no_history_is_pending_alone() {
        let w = window(&[], "  hello  ");
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].role, "user");
        assert_eq!(w[0].content, "  hello  ");
    }

    #[test]
    fn alternation_merges_consecutive_roles() {
        let history = vec![
            ChatMessage {
                role: "user".into(),
                content: "a".into(),
            },
            ChatMessage {
                role: "user".into(),
                content: "b".into(),
            },
            ChatMessage {
                role: "assistant".into(),
                content: "c".into(),
            },
        ];
        let n = normalize_alternation(&history);
        assert_eq!(n.len(), 2);
        assert_eq!(n[0].content, "a\n\nb");
        assert_eq!(n[1].content, "c");
    }
}
