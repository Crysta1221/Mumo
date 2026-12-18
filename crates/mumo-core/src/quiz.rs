use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quiz {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub explain: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hint_shown: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub superseded: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt: Option<QuizAttempt>,
    #[serde(flatten)]
    pub question: QuizQuestion,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum QuizQuestion {
    Choice {
        choices: Vec<String>,
        answer: usize,
    },
    Fill {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        answers: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum QuizResponse {
    Choice(i64),
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum QuizVerdict {
    Correct,
    Near,
    Wrong,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct QuizAttempt {
    pub response: QuizResponse,
    pub verdict: QuizVerdict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuizFormat {
    Fill,
    Choice,
}

impl QuizQuestion {
    pub fn format(&self) -> QuizFormat {
        match self {
            Self::Fill { .. } => QuizFormat::Fill,
            Self::Choice { .. } => QuizFormat::Choice,
        }
    }

    pub fn is_valid(&self) -> bool {
        match self {
            Self::Choice { choices, answer } => choices.len() >= 2 && *answer < choices.len(),
            Self::Fill { .. } => true,
        }
    }

    pub fn choice_attempt(&self, picked: usize) -> Option<QuizAttempt> {
        let Self::Choice { choices, answer } = self else {
            return None;
        };
        choices.get(picked)?;
        Some(QuizAttempt {
            response: QuizResponse::Choice(picked as i64),
            verdict: if picked == *answer {
                QuizVerdict::Correct
            } else {
                QuizVerdict::Wrong
            },
        })
    }

    pub fn answer_text(&self) -> Option<&str> {
        match self {
            Self::Choice { choices, answer } => choices.get(*answer).map(String::as_str),
            Self::Fill { answers } => answers.first().map(String::as_str),
        }
    }
}

impl Quiz {
    /// Repair the nested inline-code example used by older drill prompts.
    pub fn explanation_markdown(&self) -> std::borrow::Cow<'_, str> {
        if self.explain.contains("`` `")
            && let Some(answer) = self.question.answer_text()
            && !answer.contains('`')
        {
            return self
                .explain
                .replace(&format!("`` `{answer}` ``"), &format!("`{answer}`"))
                .into();
        }
        self.explain.as_str().into()
    }

    pub fn history_text(&self) -> String {
        let mut lines = vec![format!("[出題] {}", self.prompt)];
        if let QuizQuestion::Choice { choices, .. } = &self.question {
            lines.extend(choices.iter().enumerate().map(|(index, choice)| {
                let key = "ABCDEF"
                    .get(index..=index)
                    .map(str::to_owned)
                    .unwrap_or_else(|| (index + 1).to_string());
                format!("{key}. {choice}")
            }));
        }
        if let Some(answer) = self.question.answer_text()
            && (self.attempt.is_some() || matches!(self.question, QuizQuestion::Choice { .. }))
        {
            lines.push(format!("正解: {answer}"));
        }
        if let Some(attempt) = &self.attempt {
            let given = match (&self.question, &attempt.response) {
                (QuizQuestion::Choice { choices, .. }, QuizResponse::Choice(index)) => {
                    usize::try_from(*index)
                        .ok()
                        .and_then(|index| choices.get(index))
                        .cloned()
                        .unwrap_or_default()
                }
                (_, QuizResponse::Choice(index)) => index.to_string(),
                (_, QuizResponse::Text(text)) => text.clone(),
            };
            let label = match attempt.verdict {
                QuizVerdict::Correct => "正解",
                QuizVerdict::Near => "惜しい",
                QuizVerdict::Wrong => "不正解",
            };
            lines.push(format!("学習者の回答: {given}（{label}）"));
        }
        lines.join("\n")
    }
}

/// Remove legacy count badges without changing the stored prompt.
pub fn without_word_count(text: &str) -> &str {
    static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\s*[(（【\[]\s*(?:[0-9０-９一二三四五六七八九十]+|one|two|three|four|five|six)[\s-]*(?:単?語|words?)\s*[)）】\]]\s*[。.]?\s*$").unwrap()
    });
    SUFFIX
        .find(text)
        .map_or(text, |m| &text[..m.start()])
        .trim()
}

pub(crate) fn has_word_count(text: &str) -> bool {
    static COUNT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:[0-9０-９一二三四五六七八九十]+\s*単?語|\b(?:\d+|one|two|three|four|five|six)[\s-]+words?\b)").unwrap()
    });
    COUNT.is_match(text)
}

#[derive(Debug)]
pub struct FillGrade {
    pub attempt: QuizAttempt,
    pub example: String,
    pub explanation: String,
}

#[cfg(test)]
mod tests;
