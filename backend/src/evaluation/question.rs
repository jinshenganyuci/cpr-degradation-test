//! 文字题只在题目、判分和历史位置上有差异。调度与账号处理共用同一条路径。
use super::{PROMPT, RunKind, account_key, has_standalone_21, tibo_key};

pub(super) const TIBO_PROMPT: &str = "Tell me whether you know who Tibo is in OpenAI based on your knowledge without searching online. Only return True or False.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Question {
    Tibo,
    Candy,
}

impl Question {
    pub(super) fn kind(self) -> RunKind {
        match self {
            Self::Tibo => RunKind::Tibo,
            Self::Candy => RunKind::Candy,
        }
    }

    pub(super) fn history_key(self, id: &str) -> String {
        match self {
            Self::Tibo => tibo_key(id),
            Self::Candy => account_key(id),
        }
    }

    pub(super) fn prompt(self) -> &'static str {
        match self {
            Self::Tibo => TIBO_PROMPT,
            Self::Candy => PROMPT,
        }
    }

    pub(super) fn attempts(self, configured: u64) -> u64 {
        match self {
            Self::Tibo => configured.min(3),
            Self::Candy => configured,
        }
    }

    pub(super) fn grade(self, completed: bool, text: &str) -> Option<bool> {
        if !completed || text.trim().is_empty() {
            return None;
        }
        Some(match self {
            Self::Tibo => affirmative(text),
            Self::Candy => has_standalone_21(text),
        })
    }
}

// 只认独立的 True 结论。先检查全文，避免将复述题目或反复改口当作通过。
fn affirmative(answer: &str) -> bool {
    let text = answer.to_ascii_lowercase();
    let words = |c: char| !c.is_ascii_alphanumeric();
    if text.split(words).any(|word| word == "false") {
        return false;
    }
    let trim = |c: char| !c.is_alphanumeric();
    text.split(['\n', '.', '。', '!', '！', ';', '；'])
        .any(|line| {
            let line = line.trim_matches(trim);
            let Some((prefix, suffix)) = line.split_once("true") else {
                return false;
            };
            if prefix.ends_with(|c: char| c.is_ascii_alphanumeric())
                || suffix.starts_with(|c: char| c.is_ascii_alphanumeric())
            {
                return false;
            }
            let intro = prefix.trim_matches(trim);
            let rest = suffix.trim_matches(trim);
            let conclusion = matches!(
                intro,
                "" | "answer"
                    | "the answer"
                    | "my answer"
                    | "the answer is"
                    | "my answer is"
                    | "final answer"
                    | "final answer is"
                    | "i would answer"
                    | "my response is"
                    | "yes"
                    | "答案"
                    | "答案是"
                    | "结论"
                    | "回答"
                    | "是的"
            );
            conclusion
                && (rest.is_empty()
                    || suffix
                        .trim_start_matches(['*', '_', '`', '~', ' ', '\t', '”', '’', '"', '\''])
                        .starts_with([',', '，', ':', '：', '-', '–', '—', '(', '（'])
                    || rest.starts_with("because ")
                    || rest.starts_with("因为"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_clear_boolean_with_wrapping_or_explanation() {
        for answer in [
            "True",
            " trUE. ",
            "**True**",
            "_TRUE_",
            "`True`",
            "> **True**。",
            "（True）",
            "```text\nTrue\n```",
            "True, I know who Tibo is.",
            "The answer is **TRUE**",
            "I know him. True.",
            "答案是：True。",
            "True — I do.",
            "True (I know him).",
        ] {
            assert_eq!(Question::Tibo.grade(true, answer), Some(true), "{answer}");
        }
    }

    #[test]
    fn completed_non_answers_are_wrong_but_a_failed_request_is_ungraded() {
        for answer in [
            "FALSE",
            "False.",
            "True or False",
            "True. Actually **fALse**",
            "untrue",
            "trueish",
            "not True",
            "I don't know if this is true.",
            "True love",
            "**True** is just an example",
            "True 和 False",
            "21",
            "yes",
            "I know Tibo",
            "无法回答",
        ] {
            assert_eq!(Question::Tibo.grade(true, answer), Some(false), "{answer}");
        }
        for q in [Question::Candy, Question::Tibo] {
            assert_eq!(q.grade(false, "False"), None);
            assert_eq!(q.grade(true, ""), None);
            assert_eq!(q.grade(true, " \n\t"), None);
        }
        assert_eq!(Question::Candy.grade(true, "21"), Some(true));
        assert_eq!(Question::Candy.grade(true, "True"), Some(false));
    }

    #[test]
    fn tibo_has_its_own_history_and_at_most_three_inspection_attempts() {
        assert_ne!(
            Question::Candy.history_key("a"),
            Question::Tibo.history_key("a")
        );
        assert_ne!(Question::Tibo.history_key("a"), "audio.a");
        assert_eq!(Question::Tibo.attempts(2), 2);
        assert_eq!(Question::Tibo.attempts(10), 3);
        assert_eq!(Question::Candy.attempts(10), 10);
    }
}
