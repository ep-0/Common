//! Reply lints and state-card parsing (§8.9).

use cb_prompts::dialogue::ModeSpec;
use cb_types::DialogueMode;

use crate::phase::ModeState;

/// Parses label lines and map lines into state.card; returns lints that tighten the NEXT guide (no auto-regeneration).
///
/// Lints: more than one `?` in Socratic or Clarify; a missing label line (Dialectic, Quaestio); missing map lines
/// (Toulmin); a reply more than 50% over the word cap; "great question"-style flattery; a closing offer ("Would you like
/// me to ...").
pub fn lint_reply(spec: &ModeSpec, state: &mut ModeState, reply: &str) -> Vec<String> {
    let mut lints = Vec::new();
    let questions = reply.matches('?').count();
    let one_question = matches!(spec.mode, DialogueMode::Socratic | DialogueMode::Clarify);
    let cap = if one_question { 1 } else { spec.max_questions.max(1) as usize };
    if questions > cap {
        lints.push("Ask only one question".to_owned());
    }
    let mut found = 0;
    for line in reply.lines() {
        let line = line.trim().trim_start_matches(['*', '-', '#', ' ']);
        for label in spec.label_lines {
            if let Some(rest) = line
                .strip_prefix(label)
                .and_then(|r| r.trim_start_matches('*').strip_prefix(':'))
            {
                let value = rest.trim().trim_matches('*').trim();
                if !value.is_empty() {
                    state.card.insert((*label).to_owned(), value.to_owned());
                    found += 1;
                }
            }
        }
    }
    if !spec.label_lines.is_empty() && found == 0 {
        lints.push(format!(
            "Include the label line(s): {}",
            spec.label_lines
                .iter()
                .map(|l| format!("{l}:"))
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }
    let words = reply.split_whitespace().count();
    if spec.max_words > 0 && words * 2 > spec.max_words as usize * 3 {
        lints.push(format!("Stay under {} words", spec.max_words));
    }
    let start = reply.trim_start().to_lowercase();
    if ["great question", "what a great", "excellent question", "good question", "what a fascinating"]
        .iter()
        .any(|f| start.starts_with(f))
    {
        lints.push("Do not praise the author or the question".to_owned());
    }
    let end = reply.trim_end().rsplit(['\n', '.', '!']).find(|s| !s.trim().is_empty());
    let end = end.unwrap_or_default().trim().to_lowercase();
    if ["would you like me to", "let me know if", "shall i ", "do you want me to", "i can also"]
        .iter()
        .any(|o| end.starts_with(o))
    {
        lints.push("Do not end with an offer".to_owned());
    }
    state.lints_for_next.clone_from(&lints);
    lints
}
