//! Local syntactic JSON repair, rung 2 of the failure ladder (DESIGN §8.10). No model call.

/// Strips code fences, cuts to the outermost `{...}` and drops trailing commas. `None` when no object can be
/// recovered (the result must parse as a JSON object). No model call.
#[must_use]
pub fn local_json_repair(raw: &str) -> Option<String> {
    let text = fenced_body(raw).unwrap_or(raw);
    let object = outermost_object(text)?;
    let fixed = drop_trailing_commas(object);
    match serde_json::from_str::<serde_json::Value>(&fixed) {
        Ok(v) if v.is_object() => Some(fixed),
        _ => None,
    }
}

/// The body of the first fenced block (```` ``` ```` or ```` ```json ````) that contains a `{`, if any.
fn fenced_body(raw: &str) -> Option<&str> {
    let mut rest = raw;
    while let Some(open) = rest.find("```") {
        let after = &rest[open + 3..];
        // Skip the info string (`json`, `JSON`, ...) up to the end of the line.
        let body_start = after.find('\n').map_or(after.len(), |n| n + 1);
        let body = &after[body_start..];
        let Some(close) = body.find("```") else {
            // An unclosed fence: everything after it.
            return body.contains('{').then_some(body);
        };
        let inner = &body[..close];
        if inner.contains('{') {
            return Some(inner);
        }
        rest = &body[close + 3..];
    }
    None
}

/// From the first `{` to its matching `}` (string-aware), or to the last `}` when the braces do not balance.
fn outermost_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let mut depth = 0u32;
    let mut in_string = false;
    let mut escaped = false;
    for (i, c) in text[start..].char_indices() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&text[start..=start + i]);
                }
            }
            _ => {}
        }
    }
    let end = text.rfind('}')?;
    (end > start).then(|| &text[start..=end])
}

/// Removes commas (outside strings) that are followed only by whitespace and then `}` or `]`.
fn drop_trailing_commas(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;
    for (i, &c) in chars.iter().enumerate() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            out.push(c);
            continue;
        }
        match c {
            '"' => in_string = true,
            ',' => {
                let next = chars[i + 1..].iter().find(|n| !n.is_whitespace());
                if matches!(next, Some('}' | ']')) {
                    continue;
                }
            }
            _ => {}
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_fences_and_prose() {
        let raw = "Sure! Here is the {result}:\n```json\n{\"a\": 1, \"b\": [1, 2,],}\n```\nHope it helps.";
        assert_eq!(
            local_json_repair(raw).as_deref(),
            Some("{\"a\": 1, \"b\": [1, 2]}")
        );
        assert_eq!(
            local_json_repair("```\n{\"x\": \"y\"}\n```").as_deref(),
            Some("{\"x\": \"y\"}")
        );
    }

    #[test]
    fn cuts_to_the_balanced_object_and_keeps_strings_intact() {
        let raw = r#"noise {"t": "a, } b,]", "n": {"k": [1,],},} trailing {"other": 1}"#;
        assert_eq!(
            local_json_repair(raw).as_deref(),
            Some(r#"{"t": "a, } b,]", "n": {"k": [1]}}"#)
        );
        // Escaped quotes inside strings do not end them.
        let raw = r#"{"q": "he said \"hi,}\"",}"#;
        assert_eq!(
            local_json_repair(raw).as_deref(),
            Some(r#"{"q": "he said \"hi,}\""}"#)
        );
    }

    #[test]
    fn already_valid_json_passes_through() {
        let raw = r#"{"tags": ["a", "b"], "n": 3}"#;
        assert_eq!(local_json_repair(raw).as_deref(), Some(raw));
    }

    #[test]
    fn unrecoverable_input_is_none() {
        assert_eq!(local_json_repair(""), None);
        assert_eq!(local_json_repair("no braces here"), None);
        assert_eq!(local_json_repair("[1, 2, 3]"), None);
        assert_eq!(local_json_repair("{\"a\": "), None);
        assert_eq!(local_json_repair("} {"), None);
        assert_eq!(local_json_repair("{\"a\" 1}"), None);
    }
}
