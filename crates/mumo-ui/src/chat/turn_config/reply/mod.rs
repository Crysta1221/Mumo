use mumo_core::storage::Reply;
use std::borrow::Cow;

pub(super) fn history_text(reply: &Reply) -> Option<Cow<'_, str>> {
    if let Some(quiz) = reply.quiz() {
        let quiz = quiz.decoded()?;
        (!quiz.superseded).then(|| Cow::Owned(quiz.history_text()))
    } else {
        reply.history_text().map(Cow::Borrowed)
    }
}

#[cfg(test)]
mod tests;
