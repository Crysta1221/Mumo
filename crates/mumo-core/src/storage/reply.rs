//! Typed views over the extensible assistant-reply wire format.
//! The wire data remains authoritative so old, partial, and future replies round-trip unchanged.

use crate::{
    document::{DocumentPage, DocumentReply},
    harness::types::{HarnessReplyOutput, VerifyBackOutput},
    quiz::{Quiz, QuizAttempt},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::OnceLock;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Reply {
    wire: Value,
    #[serde(skip)]
    quiz: OnceLock<Option<Box<Quiz>>>,
}

impl Clone for Reply {
    fn clone(&self) -> Self {
        Self::from_value(self.wire.clone())
    }
}
impl PartialEq for Reply {
    fn eq(&self, other: &Self) -> bool {
        self.wire == other.wire
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReplyKind {
    Translation,
    Answer,
    Correction,
    Quiz,
    Document,
    Error,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub enum ReplyBody<'a> {
    Translation(TranslationReply<'a>),
    Answer(AnswerReply<'a>),
    Correction(CorrectionReply<'a>),
    Quiz(QuizReply<'a>),
    Document(StoredDocument<'a>),
    Error(ErrorReply<'a>),
    Other,
}

impl Reply {
    pub fn from_value(wire: Value) -> Self {
        Self {
            wire,
            quiz: OnceLock::new(),
        }
    }
    pub fn from_harness(reply: HarnessReplyOutput) -> Self {
        Self::from_value(serde_json::to_value(reply).unwrap_or_default())
    }
    pub fn from_document(reply: DocumentReply) -> serde_json::Result<Self> {
        serde_json::to_value(reply).map(Self::from_value)
    }
    pub fn error(code: &str, message: String) -> Self {
        Self::from_value(json!({"type": "error", "code": code, "message": message}))
    }
    /// Preserved extension data, not the rendering API.
    pub fn as_value(&self) -> &Value {
        &self.wire
    }
    pub(super) fn wire_mut(&mut self) -> &mut Value {
        self.quiz.take();
        &mut self.wire
    }
    pub fn kind(&self) -> ReplyKind {
        match self.wire["type"].as_str() {
            Some("translation") => ReplyKind::Translation,
            Some("answer") => ReplyKind::Answer,
            Some("correction") => ReplyKind::Correction,
            Some("quiz") => ReplyKind::Quiz,
            Some("document") => ReplyKind::Document,
            Some("error") => ReplyKind::Error,
            _ => ReplyKind::Other,
        }
    }
    pub fn body(&self) -> ReplyBody<'_> {
        match self.kind() {
            ReplyKind::Translation => ReplyBody::Translation(TranslationReply(&self.wire)),
            ReplyKind::Answer => ReplyBody::Answer(AnswerReply(&self.wire)),
            ReplyKind::Correction => ReplyBody::Correction(CorrectionReply(&self.wire)),
            ReplyKind::Quiz => ReplyBody::Quiz(QuizReply(self)),
            ReplyKind::Document => ReplyBody::Document(StoredDocument(&self.wire)),
            ReplyKind::Error => ReplyBody::Error(ErrorReply(&self.wire)),
            ReplyKind::Other => ReplyBody::Other,
        }
    }
    pub fn translation(&self) -> Option<TranslationReply<'_>> {
        match self.body() {
            ReplyBody::Translation(reply) => Some(reply),
            _ => None,
        }
    }
    pub fn quiz(&self) -> Option<QuizReply<'_>> {
        match self.body() {
            ReplyBody::Quiz(reply) => Some(reply),
            _ => None,
        }
    }
    pub fn document(&self) -> Option<StoredDocument<'_>> {
        match self.body() {
            ReplyBody::Document(reply) => Some(reply),
            _ => None,
        }
    }
    pub fn error_body(&self) -> Option<ErrorReply<'_>> {
        match self.body() {
            ReplyBody::Error(reply) => Some(reply),
            _ => None,
        }
    }
    /// The historical fallback order matters for old and unknown replies.
    pub fn history_text(&self) -> Option<&str> {
        [
            "text",
            "markdown",
            "improvedText",
            "cleanText",
            "question",
            "sourceText",
            "error",
        ]
        .into_iter()
        .find_map(|key| self.wire[key].as_str().filter(|text| !text.is_empty()))
    }
    pub fn apply_back_translation(&mut self, result: &Result<VerifyBackOutput, String>) {
        if self.kind() != ReplyKind::Translation {
            return;
        }
        let Some(object) = self.wire.as_object_mut() else {
            return;
        };
        match result {
            Ok(output) => {
                object.insert("back".into(), json!(output.back));
                object.remove("backError");
                if let Some(check) = &output.check {
                    object.insert("check".into(), json!(check));
                } else {
                    object.remove("check");
                }
            }
            Err(error) => {
                object.insert("backError".into(), json!(error));
            }
        }
    }
    /// Keep a previously recorded attempt, including unknown fields from a newer writer.
    pub fn apply_quiz_edit(&mut self, edit: &QuizEdit) -> Option<StoredQuizEdit> {
        if self.kind() != ReplyKind::Quiz {
            return None;
        }
        let fields = match edit {
            QuizEdit::Discussion(turns) => vec![("discussion", json!(turns))],
            QuizEdit::ShowHint => vec![("hintShown", json!(true))],
            QuizEdit::Attempt(attempt) => {
                let stored = &self.wire["attempt"];
                vec![(
                    "attempt",
                    if stored.is_null() {
                        json!(attempt)
                    } else {
                        stored.clone()
                    },
                )]
            }
            QuizEdit::Graded(grade) => {
                if !self.wire["attempt"].is_null()
                    || self.wire["superseded"] == true
                    || self.wire["kind"] != "fill"
                {
                    return None;
                }
                vec![
                    ("attempt", json!(grade.attempt)),
                    ("answers", json!([grade.example])),
                    ("explain", json!(grade.explanation)),
                ]
            }
        };
        let saved = StoredQuizEdit(fields);
        self.apply_saved_quiz_edit(&saved);
        Some(saved)
    }
    pub fn apply_saved_quiz_edit(&mut self, saved: &StoredQuizEdit) {
        if self.kind() != ReplyKind::Quiz {
            return;
        }
        for (field, value) in &saved.0 {
            if self.wire[*field] != *value {
                self.wire_mut()[*field] = value.clone();
            }
        }
    }
    /// Editor changes are text-only when the stored and edited block shapes match.
    pub fn update_document_pages(&mut self, update: &StoredDocumentPages) -> bool {
        if self.kind() != ReplyKind::Document {
            return false;
        }
        let stored_pages = &mut self.wire["pages"];
        let incoming = &update.0;
        if let Some(stored) = stored_pages.as_array_mut()
            && stored.len() == incoming.len()
            && stored.iter().zip(incoming).all(|(old, new)| {
                old["blocks"]
                    .as_array()
                    .zip(new["blocks"].as_array())
                    .is_some_and(|(old, new)| {
                        old.len() == new.len() && old.iter().all(Value::is_object)
                    })
            })
        {
            for (old, new) in stored.iter_mut().zip(incoming) {
                let Some(old) = old["blocks"].as_array_mut() else {
                    continue;
                };
                for (original, edited) in old.iter_mut().zip(array(&new["blocks"])) {
                    if original["translation"] != edited["translation"] {
                        original["translation"] = edited["translation"].clone();
                    }
                }
            }
        } else {
            *stored_pages = Value::Array(incoming.clone());
        }
        true
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuizExchange {
    pub question: String,
    pub answer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

pub enum QuizEdit {
    Discussion(Vec<QuizExchange>),
    ShowHint,
    Attempt(QuizAttempt),
    Graded(crate::quiz::FillGrade),
}
pub struct StoredQuizEdit(Vec<(&'static str, Value)>);

pub struct StoredDocumentPages(Vec<Value>);
impl StoredDocumentPages {
    pub fn encode(pages: &[DocumentPage]) -> serde_json::Result<Self> {
        pages
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<Vec<_>, _>>()
            .map(Self)
    }
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

macro_rules! wire_refs {
    ($($ty:ident),+ $(,)?) => {$(
        #[derive(Clone, Copy, Debug)]
        pub struct $ty<'a>(&'a Value);
    )+};
}
macro_rules! text_fields {
    ($($method:ident => $key:literal),+ $(,)?) => {$(
        pub fn $method(self) -> Option<&'a str> { self.0[$key].as_str() }
    )+};
}
wire_refs!(
    TranslationReply,
    BackCheck,
    ReplyNote,
    AnswerReply,
    CorrectionReply,
    CorrectionAxis,
    CorrectionFeedback,
    CorrectionCard,
    DiffPart,
    StoredDocument,
    StoredDocumentPage,
    StoredDocumentBlock,
    ErrorReply,
);

impl<'a> TranslationReply<'a> {
    text_fields!(
        text => "text", source => "source", source_text => "sourceText", target => "target",
        style => "style", detected_language => "detectedLanguage", model_name => "modelName",
        model_ref => "modelRef", model_id => "modelId", provider_id => "providerId",
        back => "back", back_error => "backError",
    );
    pub fn preferred_source(self) -> Option<&'a str> {
        self.detected_language()
            .filter(|name| !name.is_empty())
            .or_else(|| self.source())
    }
    pub fn translation_only(self) -> bool {
        self.0["translationOnly"] == true
    }
    pub fn notes(self) -> ReplyNotes<'a> {
        ReplyNotes(array(&self.0["notes"]))
    }
    pub fn check(self) -> Option<BackCheck<'a>> {
        let check = &self.0["check"];
        check.is_object().then_some(BackCheck(check))
    }
}
impl<'a> BackCheck<'a> {
    text_fields!(verdict => "verdict");
    pub fn points(self) -> impl Iterator<Item = &'a str> {
        array(&self.0["points"])
            .iter()
            .map(|point| point.as_str().unwrap_or_default())
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct ReplyNotes<'a>(&'a [Value]);
impl<'a> ReplyNotes<'a> {
    pub fn is_empty(self) -> bool {
        self.0.is_empty()
    }
    pub fn iter(self) -> impl Iterator<Item = ReplyNote<'a>> {
        self.0.iter().map(ReplyNote)
    }
}
impl<'a> ReplyNote<'a> {
    text_fields!(term => "term", text => "text");
}
impl<'a> AnswerReply<'a> {
    text_fields!(markdown => "markdown");
}

#[derive(Clone, Copy, Debug)]
pub struct LegacyCorrection<'a> {
    pub before: &'a str,
    pub removed: &'a str,
    pub added: &'a str,
    pub after: &'a str,
    pub note: &'a str,
}

impl<'a> CorrectionReply<'a> {
    text_fields!(source_text => "sourceText", level_label => "levelLabel", verdict => "verdict");
    pub fn legacy(self) -> Option<LegacyCorrection<'a>> {
        Some(LegacyCorrection {
            before: self.0["before"].as_str()?,
            removed: self.0["removed"].as_str().unwrap_or_default(),
            added: self.0["added"].as_str().unwrap_or_default(),
            after: self.0["after"].as_str().unwrap_or_default(),
            note: self.0["note"].as_str().unwrap_or_default(),
        })
    }
    pub fn cards(self) -> Option<impl Iterator<Item = CorrectionCard<'a>>> {
        Some(self.0["cards"].as_array()?.iter().map(CorrectionCard))
    }
    pub fn axes(self) -> impl Iterator<Item = CorrectionAxis<'a>> {
        array(&self.0["axes"]).iter().map(CorrectionAxis)
    }
    pub fn feedback(self) -> impl Iterator<Item = CorrectionFeedback<'a>> {
        array(&self.0["feedback"]).iter().map(CorrectionFeedback)
    }
}
impl<'a> CorrectionAxis<'a> {
    text_fields!(name => "name", mark => "mark");
    pub fn score(self) -> Option<f64> {
        self.0["score"].as_f64()
    }
}
impl<'a> CorrectionFeedback<'a> {
    text_fields!(mark => "mark", lead => "lead", text => "text");
}
impl<'a> CorrectionCard<'a> {
    text_fields!(tab => "tab", sub => "sub", clean_text => "cleanText");
    pub fn notes(self) -> ReplyNotes<'a> {
        ReplyNotes(array(&self.0["notes"]))
    }
    pub fn segments(self) -> Option<impl Iterator<Item = DiffPart<'a>>> {
        Some(self.0["segments"].as_array()?.iter().map(DiffPart))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiffPartKind {
    Equal,
    Deleted,
    Inserted,
}
impl<'a> DiffPart<'a> {
    text_fields!(text => "text");
    pub fn kind(self) -> Option<DiffPartKind> {
        Some(match self.0["type"].as_str()? {
            "equal" => DiffPartKind::Equal,
            "del" => DiffPartKind::Deleted,
            _ => DiffPartKind::Inserted,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct QuizReply<'a>(&'a Reply);
impl<'a> QuizReply<'a> {
    pub fn discussion(self) -> Vec<QuizExchange> {
        self.0
            .wire
            .get("discussion")
            .and_then(|value| Vec::deserialize(value).ok())
            .unwrap_or_default()
    }

    pub fn decoded(self) -> Option<&'a Quiz> {
        self.0
            .quiz
            .get_or_init(|| Quiz::deserialize(&self.0.wire).ok().map(Box::new))
            .as_deref()
    }
    pub fn topic(self) -> Option<&'a str> {
        self.0.wire["topic"].as_str()
    }
    pub fn prompt(self) -> Option<&'a str> {
        self.0.wire["prompt"].as_str()
    }
    pub fn explanation(self) -> Option<&'a str> {
        self.0.wire["explain"].as_str()
    }
    pub fn choices(self) -> impl Iterator<Item = &'a str> {
        array(&self.0.wire["choices"])
            .iter()
            .filter_map(Value::as_str)
    }
}
impl<'a> StoredDocument<'a> {
    text_fields!(target => "target");
    pub fn pages(self) -> impl ExactSizeIterator<Item = StoredDocumentPage<'a>> {
        array(&self.0["pages"]).iter().map(StoredDocumentPage)
    }
    pub fn untranslated_passages(self) -> Option<u64> {
        self.0["untranslatedPassages"].as_u64()
    }
    pub fn decode_for_editor(self) -> serde_json::Result<DocumentReply> {
        DocumentReply::deserialize(self.0)
    }
}
impl<'a> StoredDocumentPage<'a> {
    pub fn blocks(self) -> impl Iterator<Item = StoredDocumentBlock<'a>> {
        array(&self.0["blocks"]).iter().map(StoredDocumentBlock)
    }
    pub fn is_null(self) -> bool {
        self.0.is_null()
    }
    pub fn hash_layout(self, hasher: &mut impl std::hash::Hasher) {
        std::hash::Hash::hash(self.0, hasher);
    }
    pub fn copy_layout(self) -> OwnedDocumentPage {
        OwnedDocumentPage(self.0.clone())
    }
}
pub struct OwnedDocumentPage(Value);
impl OwnedDocumentPage {
    pub fn decode(self) -> serde_json::Result<DocumentPage> {
        serde_json::from_value(self.0)
    }
}
impl<'a> StoredDocumentBlock<'a> {
    text_fields!(translation => "translation");
}
impl<'a> ErrorReply<'a> {
    text_fields!(code => "code", message => "message", legacy_error => "error");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quiz::{QuizResponse, QuizVerdict};

    #[test]
    fn discussion_roundtrips_without_entering_drill_history() {
        let mut reply = Reply::from_value(json!({
            "type":"quiz", "kind":"fill", "prompt":"Hello", "answers":["hi"],
            "explain":"Greeting", "future":true
        }));
        let before = reply.quiz().unwrap().decoded().unwrap().history_text();
        assert!(reply.quiz().unwrap().discussion().is_empty());
        let turns = vec![
            QuizExchange {
                question: "Why?".into(),
                answer: "Informal.".into(),
                title: Some("Greeting register".into()),
            },
            QuizExchange {
                question: "Example?".into(),
                answer: "Hi there!".into(),
                title: None,
            },
        ];
        reply
            .apply_quiz_edit(&QuizEdit::Discussion(turns.clone()))
            .unwrap();
        let wire = serde_json::to_value(reply).unwrap();
        assert_eq!(wire["future"], true);
        assert_eq!(wire["discussion"][0]["title"], "Greeting register");
        assert!(wire["discussion"][1].get("title").is_none());
        let restored = Reply::from_value(wire);
        let quiz = restored.quiz().unwrap();
        assert_eq!(quiz.discussion(), turns);
        assert_eq!(quiz.decoded().unwrap().history_text(), before);
    }

    #[test]
    fn known_partial_and_future_replies_roundtrip_exactly() {
        let fixtures = [
            (
                ReplyKind::Translation,
                json!({"type":"translation","text":"Hi","notes":[{"term":"a","text":"b","future":null}],"target":"en","translationOnly":true,"future":{"array":[1,null]}}),
            ),
            (
                ReplyKind::Correction,
                json!({"type":"correction","sourceText":"I are","cards":[{"cleanText":"I am","future":42}],"feedback":null}),
            ),
            (
                ReplyKind::Answer,
                json!({"type":"answer","markdown":"**Hello**","optional":null}),
            ),
            (
                ReplyKind::Quiz,
                json!({"type":"quiz","kind":"fill","prompt":"Hello","answers":["hi"],"explain":"Explanation","other":true}),
            ),
            (
                ReplyKind::Quiz,
                json!({"type":"quiz","kind":"future","prompt":"Partial","missing":true}),
            ),
            (
                ReplyKind::Document,
                json!({"type":"document","target":"en","pages":[{"future":"preserved","blocks":[]}]}),
            ),
            (
                ReplyKind::Error,
                json!({"type":"error","message":"Offline","code":null}),
            ),
            (
                ReplyKind::Other,
                json!({"type":"future","text":"Readable","data":{"opaque":[1,2]}}),
            ),
            (ReplyKind::Other, json!({"kind":"answer","text":"Legacy"})),
        ];
        for (kind, wire) in fixtures {
            let reply: Reply = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(reply.kind(), kind);
            if let Some(quiz) = reply.quiz() {
                let _ = quiz.decoded(); // Materializing typed data cannot affect serialization.
            }
            assert_eq!(serde_json::to_value(&reply).unwrap(), wire);
            assert_eq!(reply.clone(), reply);
        }
    }

    #[test]
    fn quiz_edits_refresh_the_cache_and_preserve_an_existing_attempt() {
        let mut reply = Reply::from_value(json!({
            "type":"quiz","kind":"fill","prompt":"Hello","answers":["hi"],
            "explain":"Explanation","future":null
        }));
        let attempt = QuizAttempt {
            response: QuizResponse::Text("hi".into()),
            verdict: QuizVerdict::Correct,
        };
        let decoded = reply.quiz().unwrap().decoded().unwrap();
        assert!(std::ptr::eq(
            decoded,
            reply.quiz().unwrap().decoded().unwrap()
        ));
        assert!(decoded.attempt.is_none());
        assert!(
            reply
                .apply_quiz_edit(&QuizEdit::Attempt(attempt.clone()))
                .is_some()
        );
        assert_eq!(
            reply.quiz().unwrap().decoded().unwrap().attempt.as_ref(),
            Some(&attempt)
        );
        let preferred = QuizAttempt {
            response: QuizResponse::Text("no".into()),
            verdict: QuizVerdict::Wrong,
        };
        assert!(
            reply
                .apply_quiz_edit(&QuizEdit::Attempt(preferred))
                .is_some()
        );
        assert_eq!(
            reply.quiz().unwrap().decoded().unwrap().attempt.as_ref(),
            Some(&attempt)
        );
        assert!(reply.apply_quiz_edit(&QuizEdit::ShowHint).is_some());
        assert!(reply.quiz().unwrap().decoded().unwrap().hint_shown);
        assert_eq!(reply.as_value()["future"], Value::Null);
        assert!(reply.as_value().get("future").is_some());
    }

    #[test]
    fn editing_document_preserves_unknown_page_and_block_fields() {
        let mut reply = Reply::from_value(json!({
            "type":"document", "target":"en", "pages":[{
                "futurePage":7, "blocks":[{
                    "source":"source","translation":"old","x":0,"y":1,"width":2,"height":3,"size":9,"futureBlock":true
                }]
            }]
        }));
        let mut typed = reply.document().unwrap().decode_for_editor().unwrap();
        typed.pages[0].blocks[0].translation = "edited".into();
        assert!(reply.update_document_pages(&StoredDocumentPages::encode(&typed.pages).unwrap()));
        assert_eq!(reply.as_value()["pages"][0]["futurePage"], 7);
        assert_eq!(
            reply.as_value()["pages"][0]["blocks"][0]["futureBlock"],
            true
        );
        let kept = reply.document().unwrap().decode_for_editor().unwrap();
        assert_eq!(kept.pages[0].blocks[0].translation, "edited");
    }
    #[test]
    fn graded_fill_saves_feedback_together_once() {
        use crate::quiz::{FillGrade, QuizAttempt, QuizResponse, QuizVerdict};
        let mut reply = Reply::from_value(
            json!({"type":"quiz","kind":"fill","prompt":"Postpone","targetLanguage":"English"}),
        );
        assert!(reply.quiz().unwrap().decoded().unwrap().question.is_valid());
        let edit = QuizEdit::Graded(FillGrade {
            attempt: QuizAttempt {
                response: QuizResponse::Text("push back".into()),
                verdict: QuizVerdict::Correct,
            },
            example: "push back".into(),
            explanation: "Natural.".into(),
        });
        assert!(reply.apply_quiz_edit(&edit).is_some());
        assert!(reply.apply_quiz_edit(&edit).is_none());
        let quiz = reply.quiz().unwrap().decoded().unwrap();
        assert_eq!(quiz.attempt.as_ref().unwrap().verdict, QuizVerdict::Correct);
        assert_eq!(quiz.question.answer_text(), Some("push back"));
        assert_eq!(quiz.explain, "Natural.");
        assert_eq!(quiz.extra["targetLanguage"], "English");
    }
}
