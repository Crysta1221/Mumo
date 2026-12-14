use crate::paths::AppPaths;
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use super::{
    atomic, invalid_data,
    session_pdfs::{PdfLocation, SessionPdfs, is_hyphenated_id, is_pdf},
};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Translate,
    Talk,
    Learn,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Translate, Self::Talk, Self::Learn];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Translate => "translate",
            Self::Talk => "talk",
            Self::Learn => "learn",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub mode: Mode,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFile {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
    pub messages: Vec<ChatMessage>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "role", rename_all = "lowercase")]
pub enum ChatMessage {
    User {
        id: String,
        mode: Mode,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attachment: Option<Value>,
        #[serde(flatten)]
        extra: BTreeMap<String, Value>,
    },
    Assistant {
        id: String,
        mode: Mode,
        #[serde(rename = "modelRef", default, skip_serializing_if = "Option::is_none")]
        model_ref: Option<String>,
        reply: Option<Value>,
        #[serde(flatten)]
        extra: BTreeMap<String, Value>,
    },
}

impl ChatMessage {
    pub fn id(&self) -> &str {
        match self {
            Self::User { id, .. } | Self::Assistant { id, .. } => id,
        }
    }

    pub fn mode(&self) -> Mode {
        match self {
            Self::User { mode, .. } | Self::Assistant { mode, .. } => *mode,
        }
    }
}

impl SessionFile {
    pub fn append_turn(&mut self, messages: [ChatMessage; 2], updated_at: i64) {
        if !self
            .messages
            .iter()
            .any(|message| message.id() == messages[1].id())
        {
            self.messages.extend(messages);
        }
        self.touch(updated_at);
    }

    pub fn replace_assistant(&mut self, replacement: ChatMessage, updated_at: i64) -> bool {
        if !matches!(replacement, ChatMessage::Assistant { .. }) {
            return false;
        }
        let Some(message) = self.messages.iter_mut().find(|message| {
            matches!(message, ChatMessage::Assistant { .. }) && message.id() == replacement.id()
        }) else {
            return false;
        };
        *message = replacement;
        self.touch(updated_at);
        true
    }

    pub fn edit_reply<T>(
        &mut self,
        message_id: &str,
        updated_at: i64,
        edit: impl FnOnce(&mut Value) -> T,
    ) -> Option<T> {
        if let Some(ChatMessage::Assistant {
            reply: Some(reply), ..
        }) = self
            .messages
            .iter_mut()
            .find(|message| message.id() == message_id)
        {
            let result = edit(reply);
            self.touch(updated_at);
            return Some(result);
        }
        None
    }

    fn touch(&mut self, updated_at: i64) {
        self.updated_at = Some(self.updated_at.unwrap_or(self.created_at).max(updated_at));
    }

    fn entry(&self) -> Option<Session> {
        Some(Session {
            id: self.id.clone(),
            title: self.title.clone(),
            created_at: self.created_at,
            updated_at: self.updated_at.unwrap_or(self.created_at),
            mode: self.messages.last()?.mode(),
            extra: BTreeMap::new(),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SessionIndex {
    #[serde(rename = "sessions")]
    pub entries: Vec<Session>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
    #[serde(skip)]
    pub repaired: bool,
}

#[derive(Clone, Debug)]
pub struct SessionStore {
    directory: PathBuf,
    pdfs: SessionPdfs,
    operation: Arc<Mutex<()>>,
}

impl SessionStore {
    pub fn new(paths: &AppPaths) -> Self {
        Self {
            directory: paths.sessions_dir(),
            pdfs: SessionPdfs::new(paths),
            operation: Arc::new(Mutex::new(())),
        }
    }

    pub fn pdfs(&self) -> &SessionPdfs {
        &self.pdfs
    }

    pub fn load_index(&self) -> io::Result<SessionIndex> {
        let _guard = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut index = self.reconcile_index()?;
        if index.repaired {
            self.write_index(&mut index)?;
        }
        Ok(index)
    }

    pub fn load(&self, id: &str) -> io::Result<SessionFile> {
        let _guard = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.load_locked(id)
    }

    /// Search uses the titles already loaded by the workspace. Avoid reading
    /// and deserializing the entire index again for each conversation.
    pub fn load_for_search(&self, id: &str) -> io::Result<SessionFile> {
        let _guard = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.load_body_locked(id)
    }

    fn load_locked(&self, id: &str) -> io::Result<SessionFile> {
        let mut session = self.load_body_locked(id)?;
        let index = self.read_index()?;
        if let Some(entry) = index.entries.iter().find(|entry| entry.id == id) {
            session.title.clone_from(&entry.title);
        }
        Ok(session)
    }

    fn load_body_locked(&self, id: &str) -> io::Result<SessionFile> {
        let path = self.path(id)?;
        let mut session = read_session(&path, id)?;
        let mut migrated = false;
        for message in &mut session.messages {
            if let ChatMessage::User {
                id: message_id,
                attachment: Some(attachment),
                ..
            } = message
            {
                migrated |= self.migrate_pdf(id, message_id, attachment)?;
            }
        }
        if migrated {
            atomic::write_json(&path, &session)?;
        }
        Ok(session)
    }

    pub fn save(&self, file: &SessionFile) -> io::Result<()> {
        let _guard = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.save_locked(file.clone())
    }

    /// Appends a completed turn without replacing edits made while it was running.
    pub fn append_turn(
        &self,
        session_id: &str,
        new_session: Option<SessionFile>,
        messages: [ChatMessage; 2],
        updated_at: i64,
    ) -> io::Result<()> {
        let _guard = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut file = match self.load_locked(session_id) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => new_session.ok_or(error)?,
            result => result?,
        };
        file.append_turn(messages, updated_at);
        self.save_locked(file)
    }

    /// Updates a retried answer in place, preserving edits and intervening turns.
    pub fn replace_assistant(
        &self,
        session_id: &str,
        replacement: ChatMessage,
        updated_at: i64,
    ) -> io::Result<()> {
        let _guard = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut file = self.load_locked(session_id)?;
        if !file.replace_assistant(replacement, updated_at) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "No matching assistant message",
            ));
        }
        self.save_locked(file)
    }

    /// Edits an existing reply, including one in a conversation that is no longer visible.
    pub fn edit_reply<T>(
        &self,
        session_id: &str,
        message_id: &str,
        updated_at: i64,
        edit: impl FnOnce(&mut Value) -> T,
    ) -> io::Result<Option<T>> {
        let _guard = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut file = match self.load_locked(session_id) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        let Some(result) = file.edit_reply(message_id, updated_at, edit) else {
            return Ok(None);
        };
        self.save_locked(file)?;
        Ok(Some(result))
    }

    fn save_locked(&self, mut stored: SessionFile) -> io::Result<()> {
        let path = self.path(&stored.id)?;
        let mut index = self.reconcile_index()?;
        for message in &mut stored.messages {
            if let ChatMessage::User {
                id: message_id,
                attachment: Some(attachment),
                ..
            } = message
            {
                self.migrate_pdf(&stored.id, message_id, attachment)?;
            }
        }
        atomic::write_json(&path, &stored)?;
        if let Some(mut entry) = stored.entry() {
            if let Some(existing) = index.entries.iter_mut().find(|old| old.id == stored.id) {
                entry.extra = std::mem::take(&mut existing.extra);
                *existing = entry;
            } else {
                index.entries.push(entry);
            }
        }
        self.write_index(&mut index)
    }

    pub fn rename(&self, id: &str, title: &str) -> io::Result<bool> {
        let title = title.trim();
        if title.is_empty() {
            return Ok(false);
        }
        let _guard = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let path = self.path(id)?;
        let mut index = self.reconcile_index()?;
        let Some(entry) = index.entries.iter_mut().find(|entry| entry.id == id) else {
            return Ok(false);
        };
        let mut body: Value = atomic::read_json(&path)?;
        let object = body
            .as_object_mut()
            .ok_or_else(|| invalid_data("Invalid session body"))?;
        if object.get("id").and_then(Value::as_str) != Some(id) {
            return Err(invalid_data("Session ID does not match its file name"));
        }
        object.insert("title".into(), json!(title));
        atomic::write_json(&path, &body)?;
        entry.title = title.to_owned();
        self.write_index(&mut index)?;
        Ok(true)
    }

    pub fn delete(&self, id: &str) -> io::Result<()> {
        let _guard = self
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let path = self.path(id)?;
        let mut index = self.reconcile_index()?;
        atomic::ignore_missing(fs::remove_file(path))?;
        index.entries.retain(|entry| entry.id != id);
        let index_result = self.write_index(&mut index);
        let pdf_result = self.pdfs.delete_session(id);
        index_result.and(pdf_result)
    }

    fn path(&self, id: &str) -> io::Result<PathBuf> {
        if !is_hyphenated_id(id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid session ID",
            ));
        }
        Ok(self.directory.join(format!("{id}.json")))
    }

    fn index_path(&self) -> PathBuf {
        self.directory.join("index.json")
    }

    fn read_index(&self) -> io::Result<SessionIndex> {
        let value: Value = match atomic::read_json(&self.index_path()) {
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                ) =>
            {
                return Ok(SessionIndex {
                    repaired: true,
                    ..SessionIndex::default()
                });
            }
            result => result?,
        };
        let Value::Object(mut extra) = value else {
            return Ok(SessionIndex {
                repaired: true,
                ..SessionIndex::default()
            });
        };
        let mut index = SessionIndex::default();
        if let Some(Value::Array(sessions)) = extra.remove("sessions") {
            for row in sessions {
                match serde_json::from_value(row) {
                    Ok(entry) => index.entries.push(entry),
                    Err(_) => index.repaired = true,
                }
            }
        } else {
            index.repaired = true;
        }
        index.extra = extra;
        Ok(index)
    }

    fn reconcile_index(&self) -> io::Result<SessionIndex> {
        let mut index = self.read_index()?;
        let files = match fs::read_dir(&self.directory) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(index),
            result => result?,
        };
        let mut on_disk = BTreeSet::new();
        for file in files {
            let file = file?;
            let name = file.file_name();
            if let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".json"))
                && is_hyphenated_id(id)
                && file.file_type()?.is_file()
            {
                on_disk.insert(id.to_owned());
            }
        }
        let before = index.entries.len();
        index.entries.retain(|entry| on_disk.remove(&entry.id));
        index.repaired |= before != index.entries.len();
        for id in on_disk {
            match read_session(&self.path(&id)?, &id) {
                Ok(session) => {
                    index.entries.extend(session.entry());
                    index.repaired = true;
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                    ) => {}
                Err(error) => return Err(error),
            }
        }
        sort_entries(&mut index.entries);
        Ok(index)
    }

    fn write_index(&self, index: &mut SessionIndex) -> io::Result<()> {
        sort_entries(&mut index.entries);
        atomic::write_json(&self.index_path(), index)
    }

    fn migrate_pdf(
        &self,
        session_id: &str,
        message_id: &str,
        attachment: &mut Value,
    ) -> io::Result<bool> {
        if attachment["mimeType"] != "application/pdf" || !is_hyphenated_id(message_id) {
            return Ok(false);
        }
        let Some(data) = attachment.get("data").and_then(Value::as_str) else {
            return Ok(false);
        };
        let encoded: Vec<_> = data
            .bytes()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect();
        let Ok(bytes) = STANDARD
            .decode(&encoded)
            .or_else(|_| STANDARD_NO_PAD.decode(&encoded))
        else {
            return Ok(false);
        };
        if !is_pdf(&bytes) {
            return Ok(false);
        }
        let location = PdfLocation {
            session_id: session_id.to_owned(),
            message_id: message_id.to_owned(),
        };
        self.pdfs.save(&location, &bytes)?;
        let object = attachment
            .as_object_mut()
            .expect("an attachment with data is an object");
        object.remove("data");
        object.insert("size".into(), json!(bytes.len()));
        object.insert("storage".into(), json!(location));
        Ok(true)
    }
}

fn sort_entries(entries: &mut [Session]) {
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.updated_at));
}

fn read_session(path: &Path, id: &str) -> io::Result<SessionFile> {
    let mut session: SessionFile = atomic::read_json(path)?;
    if session.id != id {
        return Err(invalid_data("Session ID does not match its file name"));
    }
    session.updated_at = Some(session.updated_at.unwrap_or(session.created_at));
    session
        .messages
        .retain(|message| !matches!(message, ChatMessage::Assistant { reply: None, .. }));
    for message in &mut session.messages {
        match message {
            ChatMessage::Assistant {
                reply: Some(reply),
                model_ref,
                ..
            } => {
                normalize_reply(reply)?;
                if reply["type"] == "translation" {
                    // Both reply formats carry the actual model, even if an early GPUI
                    // build wrote the pre-routing model on the assistant message.
                    if let Some(reference) =
                        reply["modelRef"].as_str().filter(|value| !value.is_empty())
                    {
                        *model_ref = Some(reference.to_owned());
                    } else if let (Some(provider), Some(model)) =
                        (reply["providerId"].as_str(), reply["modelId"].as_str())
                        && !provider.is_empty()
                        && !model.is_empty()
                    {
                        *model_ref = Some(format!("{provider}:{model}"));
                    }
                }
            }
            ChatMessage::User {
                id: message_id,
                attachment,
                extra,
                ..
            } => {
                if attachment.is_none()
                    && extra
                        .get("image")
                        .is_some_and(|image| valid_attachment(image, id, message_id))
                {
                    *attachment = extra.remove("image");
                }
                // Early GPUI builds wrote the same on-disk PDF location under `pdfRef`.
                if let Some(object) = attachment.as_mut().and_then(Value::as_object_mut)
                    && object.get("mimeType").and_then(Value::as_str) == Some("application/pdf")
                    && !object.contains_key("storage")
                    && let Some(location) = object.remove("pdfRef")
                {
                    object.insert("storage".into(), location);
                }
                if attachment
                    .as_ref()
                    .is_some_and(|value| !valid_attachment(value, id, message_id))
                {
                    *attachment = None;
                }
            }
            ChatMessage::Assistant { reply: None, .. } => {
                unreachable!("incomplete replies were removed")
            }
        }
    }
    Ok(session)
}

fn valid_attachment(attachment: &Value, session_id: &str, message_id: &str) -> bool {
    const MAX_ENCODED_BYTES: usize = (10 * 1024 * 1024_usize).div_ceil(3) * 4;
    if !attachment.get("name").is_some_and(Value::is_string) {
        return false;
    }
    let kind = attachment["mimeType"].as_str();
    if kind == Some("application/pdf") && attachment.get("storage").is_some() {
        let storage = &attachment["storage"];
        return is_hyphenated_id(session_id)
            && is_hyphenated_id(message_id)
            && storage["sessionId"] == session_id
            && storage["messageId"] == message_id
            && attachment["size"].as_u64().is_some_and(|size| size > 0);
    }
    matches!(
        kind,
        Some("image/png" | "image/jpeg" | "image/webp" | "image/gif" | "application/pdf")
    ) && attachment["data"]
        .as_str()
        .is_some_and(|data| !data.is_empty() && data.len() <= MAX_ENCODED_BYTES)
}

fn normalize_reply(reply: &mut Value) -> io::Result<()> {
    let reply = reply
        .as_object_mut()
        .ok_or_else(|| invalid_data("Invalid session reply"))?;
    let kind = reply
        .get("type")
        .filter(|kind| !kind.is_null())
        .or_else(|| reply.get("kind"))
        .and_then(Value::as_str)
        .ok_or_else(|| invalid_data("Missing session reply type"))?
        .to_owned();
    match kind.as_str() {
        "translation" => {
            if !reply.get("text").is_some_and(Value::is_string)
                || !reply.get("notes").is_some_and(Value::is_array)
            {
                return Err(invalid_data("Invalid translation reply"));
            }
            if !reply.get("source").is_some_and(Value::is_string) {
                let source = reply
                    .get("detectedLanguage")
                    .and_then(Value::as_str)
                    .unwrap_or("自動判定");
                reply.insert("source".into(), json!(source));
            }
            for field in ["target", "style"] {
                if !reply.get(field).is_some_and(Value::is_string) {
                    reply.insert(field.into(), json!(""));
                }
            }
        }
        "answer" if !reply.get("markdown").is_some_and(Value::is_string) => {
            let markdown = reply
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid_data("Invalid Markdown reply"))?;
            reply.insert("markdown".into(), json!(markdown));
        }
        "correction" if !reply.get("cards").is_some_and(Value::is_array) => {
            migrate_correction(reply)?
        }
        _ => {}
    }
    reply.insert("type".into(), json!(kind));
    Ok(())
}

fn migrate_correction(reply: &mut Map<String, Value>) -> io::Result<()> {
    let field = |key| {
        reply
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| invalid_data("Invalid legacy correction reply"))
    };
    let (before, removed, added, after, note) = (
        field("before")?,
        field("removed")?,
        field("added")?,
        field("after")?,
        field("note")?,
    );
    let has_edit = !removed.is_empty() || !added.is_empty();
    let mark = if has_edit { "warn" } else { "good" };
    let segments: Vec<_> = [
        ("equal", before),
        ("del", removed),
        ("ins", added),
        ("equal", after),
    ]
    .into_iter()
    .filter(|(_, text)| !text.is_empty())
    .map(|(kind, text)| json!({"type": kind, "text": text}))
    .collect();
    let feedback = if note.is_empty() {
        Vec::new()
    } else {
        vec![json!({"mark": mark, "lead": "ポイント:", "text": note})]
    };
    let fields = json!({
        "sourceText": format!("{before}{removed}{after}"),
        "levelLabel": "添削履歴",
        "verdict": if note.is_empty() { "過去の添削データです。" } else { note },
        "axes": [
            {"key": "grammar", "name": "文法・語法", "mark": mark, "score": if has_edit { 3 } else { 4 }},
            {"key": "naturalness", "name": "自然な表現", "mark": "good", "score": 4},
            {"key": "tone", "name": "トーン", "mark": "good", "score": 4},
            {"key": "clarity", "name": "伝わりやすさ", "mark": "good", "score": 4}
        ],
        "feedback": feedback,
        "cards": [{"tab": "修正案", "cleanText": format!("{before}{added}{after}"), "segments": segments, "notes": []}]
    });
    if let Value::Object(fields) = fields {
        reply.extend(fields);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
