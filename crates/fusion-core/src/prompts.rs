// Every prompt string in one place. These are byte-for-byte ports from the
// original fusion.rs / claude.rs / codex.rs — the tests below are the goldens.

use crate::types::ChatMessage;
use crate::workers::display_name;

pub const BRAINSTORM_PREAMBLE: &str = "You are brainstorming with the operator. Be a sharp, concrete thinking partner — surface ideas, sharp questions, and trade-offs. Do not summarize; move the thinking forward. Reply in markdown, in a natural conversational voice.";

pub const DRAFT_LETTERS: [&str; 8] = ["A", "B", "C", "D", "E", "F", "G", "H"];

#[derive(serde::Serialize, Clone, Debug)]
pub struct Draft {
    pub worker: String,
    pub text: String,
}

fn drafts_block(drafts: &[Draft]) -> String {
    drafts
        .iter()
        .enumerate()
        .map(|(i, d)| {
            format!(
                "## Draft {} ({})\n\n{}",
                DRAFT_LETTERS.get(i).unwrap_or(&"?"),
                display_name(&d.worker),
                d.text
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn judge_prompt(operator_message: &str, drafts: &[Draft]) -> String {
    format!(
        "Several thinking partners answered the operator's message. Compare their replies — do NOT merge or rewrite them.\n\n\
         Return exactly these markdown sections:\n\
         ## Consensus\n## Contradictions\n## Coverage gaps\n## Unique insights\n## Blind spots\n\n\
         Be specific: name which draft (by its letter) said what. Be brief — this guides the final reply, it is not shown to the operator.\n\n\
         # The operator's message\n\n{}\n\n# The drafts\n\n{}",
        operator_message,
        drafts_block(drafts)
    )
}

pub fn synth_prompt(
    operator_message: &str,
    drafts: &[Draft],
    judge_analysis: Option<&str>,
) -> String {
    let judge_section = match judge_analysis {
        Some(analysis) => format!("\n\n# A judge compared the drafts\n\n{}", analysis),
        None => String::new(),
    };
    format!(
        "{}\n\n---\n\n[Internal — not visible to the operator]\n\
         Your panel drafted {} candidate replies to the message above:\n\n{}{}\n\n\
         Write the SINGLE best reply to the operator's message — one voice, natural and direct, \
         as if you personally thought it through. Merge the strongest ideas, drop the weak ones, \
         keep any sharp question worth asking. Do not mention the panel, the drafts, or the judge. \
         Output ONLY the reply, in markdown.",
        operator_message,
        drafts.len(),
        drafts_block(drafts),
        judge_section
    )
}

/// The single conversation renderer shared by both CLI workers (dedupes the
/// original claude.rs/codex.rs copy-paste — same output, one copy).
pub fn render_cli_conversation(system: &str, messages: &[ChatMessage]) -> String {
    let mut prompt = String::new();
    if !system.trim().is_empty() {
        prompt.push_str(system);
        prompt.push_str("\n\n");
    }
    if messages.len() > 1 {
        prompt.push_str("# Conversation so far\n\n");
        for m in &messages[..messages.len() - 1] {
            let who = if m.role == "user" { "Operator" } else { "You" };
            prompt.push_str(&format!("{}: {}\n\n", who, m.content));
        }
    }
    if let Some(last) = messages.last() {
        prompt.push_str("# The operator's message — reply to this\n\n");
        prompt.push_str(&last.content);
    }
    prompt
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_drafts() -> Vec<Draft> {
        vec![
            Draft {
                worker: "claude".into(),
                text: "idea one".into(),
            },
            Draft {
                worker: "kimi".into(),
                text: "idea two".into(),
            },
        ]
    }

    // Golden: byte-identical to the original fusion.rs output for the same input.
    #[test]
    fn judge_prompt_golden() {
        let p = judge_prompt("What next?", &sample_drafts());
        let expected = "Several thinking partners answered the operator's message. Compare their replies — do NOT merge or rewrite them.\n\nReturn exactly these markdown sections:\n## Consensus\n## Contradictions\n## Coverage gaps\n## Unique insights\n## Blind spots\n\nBe specific: name which draft (by its letter) said what. Be brief — this guides the final reply, it is not shown to the operator.\n\n# The operator's message\n\nWhat next?\n\n# The drafts\n\n## Draft A (Claude)\n\nidea one\n\n## Draft B (NVIDIA slot 1)\n\nidea two";
        assert_eq!(p, expected);
    }

    #[test]
    fn synth_prompt_golden_with_judge() {
        let p = synth_prompt("What next?", &sample_drafts(), Some("analysis here"));
        let expected = "What next?\n\n---\n\n[Internal — not visible to the operator]\nYour panel drafted 2 candidate replies to the message above:\n\n## Draft A (Claude)\n\nidea one\n\n## Draft B (NVIDIA slot 1)\n\nidea two\n\n# A judge compared the drafts\n\nanalysis here\n\nWrite the SINGLE best reply to the operator's message — one voice, natural and direct, as if you personally thought it through. Merge the strongest ideas, drop the weak ones, keep any sharp question worth asking. Do not mention the panel, the drafts, or the judge. Output ONLY the reply, in markdown.";
        assert_eq!(p, expected);
    }

    #[test]
    fn synth_prompt_golden_without_judge() {
        let p = synth_prompt("Q", &sample_drafts(), None);
        assert!(!p.contains("# A judge compared the drafts"));
        assert!(p.contains("Your panel drafted 2 candidate replies"));
    }

    #[test]
    fn ninth_draft_gets_question_mark() {
        let drafts: Vec<Draft> = (0..9)
            .map(|i| Draft {
                worker: "claude".into(),
                text: format!("d{}", i),
            })
            .collect();
        let p = judge_prompt("m", &drafts);
        assert!(p.contains("## Draft H (Claude)"));
        assert!(p.contains("## Draft ? (Claude)"));
    }

    // Golden: byte-identical to the original claude.rs/codex.rs rendering.
    #[test]
    fn cli_conversation_golden() {
        let messages = vec![
            crate::types::ChatMessage {
                role: "user".into(),
                content: "hi".into(),
            },
            crate::types::ChatMessage {
                role: "assistant".into(),
                content: "hello".into(),
            },
            crate::types::ChatMessage {
                role: "user".into(),
                content: "and now?".into(),
            },
        ];
        let p = render_cli_conversation("SYS", &messages);
        let expected = "SYS\n\n# Conversation so far\n\nOperator: hi\n\nYou: hello\n\n# The operator's message — reply to this\n\nand now?";
        assert_eq!(p, expected);
    }

    #[test]
    fn cli_conversation_single_message_no_history_header() {
        let messages = vec![crate::types::ChatMessage {
            role: "user".into(),
            content: "solo".into(),
        }];
        let p = render_cli_conversation("", &messages);
        assert_eq!(p, "# The operator's message — reply to this\n\nsolo");
    }
}
