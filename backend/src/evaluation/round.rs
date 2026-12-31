//! 一轮只从当前请求的结果推进，不回读或拼接历史错题。
use super::question::Question;
use serde::Serialize;

const STAGE_LIMIT: u64 = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Stage {
    Tibo,
    CandyReview,
    Candy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Attempt {
    pub stage: Stage,
    pub number: u64,
    limit: u64,
}

#[derive(Debug, Eq, PartialEq)]
pub(super) enum Decision {
    Next(Attempt),
    Normal,
    Degraded,
    Inconclusive,
}

impl Attempt {
    pub fn first(tibo: bool, candy_limit: u64) -> Self {
        if tibo {
            Self {
                stage: Stage::Tibo,
                number: 1,
                limit: STAGE_LIMIT,
            }
        } else {
            Self {
                stage: Stage::Candy,
                number: 1,
                limit: candy_limit,
            }
        }
    }

    pub fn question(self) -> Question {
        match self.stage {
            Stage::Tibo => Question::Tibo,
            Stage::CandyReview | Stage::Candy => Question::Candy,
        }
    }

    pub fn decide(self, grade: Option<bool>) -> Decision {
        match grade {
            None => Decision::Inconclusive,
            Some(true) => Decision::Normal,
            Some(false) if self.number < self.limit => Decision::Next(Self {
                number: self.number + 1,
                ..self
            }),
            Some(false) if self.stage == Stage::Tibo => Decision::Next(Self {
                stage: Stage::CandyReview,
                number: 1,
                limit: STAGE_LIMIT,
            }),
            Some(false) => Decision::Degraded,
        }
    }
}

impl Decision {
    pub fn verdict(&self) -> Option<&'static str> {
        match self {
            Self::Normal => Some("normal"),
            Self::Degraded => Some("degraded"),
            Self::Inconclusive | Self::Next(_) => None,
        }
    }

    pub fn history_label(&self) -> &'static str {
        match self {
            Self::Next(next) if next.number == 1 => "review",
            Self::Next(_) => "retry",
            Self::Inconclusive => "inconclusive",
            Self::Normal => "normal",
            Self::Degraded => "degraded",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tibo_requires_three_misses_then_three_more_in_the_same_round() {
        for configured in 1..=10 {
            let mut attempt = Attempt::first(true, configured);
            for i in 0..6 {
                assert_eq!(attempt.number, i % 3 + 1);
                assert_eq!(
                    attempt.stage,
                    if i < 3 {
                        Stage::Tibo
                    } else {
                        Stage::CandyReview
                    }
                );
                assert_eq!(
                    attempt.question(),
                    if i < 3 {
                        Question::Tibo
                    } else {
                        Question::Candy
                    }
                );
                assert_eq!(attempt.decide(None), Decision::Inconclusive);
                assert_eq!(attempt.decide(Some(true)), Decision::Normal);
                let miss = attempt.decide(Some(false));
                if i == 5 {
                    assert_eq!(miss, Decision::Degraded);
                } else {
                    assert_eq!(miss.verdict(), None);
                    assert_eq!(
                        miss.history_label(),
                        if i == 2 { "review" } else { "retry" }
                    );
                    let Decision::Next(next) = miss else {
                        panic!("premature end")
                    };
                    attempt = next;
                }
            }
        }
    }

    #[test]
    fn candy_alone_keeps_its_own_limit() {
        for limit in 1..=10 {
            let mut attempt = Attempt::first(false, limit);
            for n in 1..=limit {
                assert_eq!((attempt.stage, attempt.number), (Stage::Candy, n));
                assert_eq!(attempt.decide(None).verdict(), None);
                assert_eq!(attempt.decide(Some(true)).verdict(), Some("normal"));
                match attempt.decide(Some(false)) {
                    Decision::Next(next) if n < limit => attempt = next,
                    Decision::Degraded if n == limit => (),
                    _ => panic!("wrong candy limit"),
                }
            }
        }
    }
}
