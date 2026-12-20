//! The `Result:` line a job's agent ends its final message with.

/// Asks the agent to end its answer with a line [`TaskResult::parse`] reads.
pub const RESULT_INSTRUCTION: &str = "When you are done, end your final message with one line \
of its own: `Result: success — <one-sentence summary>` if you did the task, or \
`Result: failure — <one-sentence reason>` if you couldn't.";

const MARKUP: [char; 3] = ['*', '`', '_'];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskResult {
    pub success: bool,
    pub summary: Option<String>,
}

impl TaskResult {
    /// The `Result:` line that ends `text`, if it has one.
    pub fn parse(text: &str) -> Option<Self> {
        let line = text.lines().rev().find(|l| !l.trim().is_empty())?;
        let line = line.trim().trim_matches(MARKUP);
        let (label, rest) = line.split_once(':')?;
        if !label.trim().eq_ignore_ascii_case("result") {
            return None;
        }
        let rest = rest.trim_start_matches(|c: char| c == ' ' || MARKUP.contains(&c));
        let word_end = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let success = match rest[..word_end].to_ascii_lowercase().as_str() {
            "success" => true,
            "failure" => false,
            _ => return None,
        };
        let summary = rest[word_end..]
            .trim_start_matches(|c: char| {
                c.is_whitespace() || MARKUP.contains(&c) || matches!(c, '—' | '–' | '-' | ':')
            })
            .trim_end_matches(|c: char| c.is_whitespace() || MARKUP.contains(&c));
        Some(Self {
            success,
            summary: (!summary.is_empty()).then(|| summary.to_owned()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Option<(bool, Option<String>)> {
        TaskResult::parse(text).map(|r| (r.success, r.summary))
    }

    #[test]
    fn reads_the_result_line_that_ends_the_answer() {
        assert_eq!(
            parse("Updated 4 packages.\n\nResult: success — opened PR #12\n"),
            Some((true, Some("opened PR #12".into())))
        );
        assert_eq!(
            parse("**Result: failure** - tests fail on main"),
            Some((false, Some("tests fail on main".into())))
        );
        assert_eq!(parse("`result: Success`"), Some((true, None)));
    }

    #[test]
    fn ignores_answers_without_a_final_result_line() {
        assert_eq!(parse("Result: success — done\nAnything else?"), None);
        assert_eq!(parse("Result: partial"), None);
        assert_eq!(parse("The result: successful"), None);
        assert_eq!(parse(""), None);
    }
}
