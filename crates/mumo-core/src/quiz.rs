use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quiz {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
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
    Choice { choices: Vec<String>, answer: usize },
    Fill { answers: Vec<String> },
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

impl QuizQuestion {
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Choice { choices, answer } => choices.len() >= 2 && *answer < choices.len(),
            Self::Fill { answers } => !answers.is_empty(),
        }
    }

    pub fn judge(&self, response: &QuizResponse) -> QuizVerdict {
        match self {
            Self::Choice { answer, .. } => {
                if let QuizResponse::Choice(given) = response
                    && usize::try_from(*given).ok() == Some(*answer)
                {
                    QuizVerdict::Correct
                } else {
                    QuizVerdict::Wrong
                }
            }
            Self::Fill { answers } => {
                let given = match response {
                    QuizResponse::Choice(index) => normalize(&index.to_string()),
                    QuizResponse::Text(text) => normalize(text),
                };
                let given_letters: Vec<_> = given.encode_utf16().collect();
                let mut verdict = QuizVerdict::Wrong;
                for answer in answers {
                    let accepted = normalize(answer);
                    if given == accepted {
                        return QuizVerdict::Correct;
                    }
                    let letters: Vec<_> = accepted.encode_utf16().collect();
                    if letters.len() >= 4 && within_one_edit(&given_letters, &letters) {
                        verdict = QuizVerdict::Near;
                    }
                }
                verdict
            }
        }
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
        lines.push(format!(
            "正解: {}",
            self.question.answer_text().unwrap_or_default()
        ));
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

pub fn judge_quiz(question: &QuizQuestion, response: &QuizResponse) -> QuizVerdict {
    question.judge(response)
}

fn normalize(text: &str) -> String {
    text.nfkc()
        .collect::<String>()
        .split(|character: char| {
            character == '\u{feff}' || (character != '\u{85}' && character.is_whitespace())
        })
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn within_one_edit(a: &[u16], b: &[u16]) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let difference = long.len() - short.len();
    if difference > 1 {
        return false;
    }
    let first = short.iter().zip(long).take_while(|(a, b)| a == b).count();
    if first == short.len() {
        return true;
    }
    if difference == 0 {
        short[first + 1..] == long[first + 1..]
    } else {
        short[first..] == long[first + 1..]
    }
}

#[cfg(test)]
mod tests;
