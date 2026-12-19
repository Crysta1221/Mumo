mod legacy;

use crate::paths::AppPaths;
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use legacy::read_session;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicUsize, Ordering},
    },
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
        reply: Option<super::Reply>,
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
        edit: impl FnOnce(&mut super::Reply) -> T,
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
    // Only meaningful in this process. Never change the on-disk index schema.
    #[serde(skip)]
    revision: usize,
}

impl SessionIndex {
    fn restore_title(&self, file: &mut SessionFile) {
        if let Some(entry) = self.entries.iter().find(|entry| entry.id == file.id) {
            file.title.clone_from(&entry.title);
        }
    }
}

#[derive(Debug, Default)]
struct StoreState {
    operation: Mutex<()>,
    revision: AtomicUsize,
    #[cfg(test)]
    index_reads: AtomicUsize,
    #[cfg(test)]
    directory_scans: AtomicUsize,
}

impl StoreState {
    // Independently constructed handles to the same history must serialize writes too.
    fn for_directory(directory: &Path) -> Arc<Self> {
        static STORES: Mutex<BTreeMap<PathBuf, Weak<StoreState>>> = Mutex::new(BTreeMap::new());
        let mut stores = STORES.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(shared) = stores.get(directory).and_then(Weak::upgrade) {
            return shared;
        }
        stores.retain(|_, shared| shared.strong_count() > 0);
        let state = Arc::new(Self::default());
        stores.insert(directory.to_owned(), Arc::downgrade(&state));
        state
    }
}

#[derive(Clone, Debug)]
pub struct SessionStore {
    directory: PathBuf,
    pdfs: SessionPdfs,
    state: Arc<StoreState>,
}

impl SessionStore {
    pub fn new(paths: &AppPaths) -> Self {
        let directory = paths.sessions_dir();
        Self {
            state: StoreState::for_directory(&directory),
            directory,
            pdfs: SessionPdfs::new(paths),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.state
            .operation
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// A save may finish on the UI thread after a newer turn, rename or deletion.
    pub fn is_current_index(&self, index: &SessionIndex) -> bool {
        self.state.revision.load(Ordering::Acquire) == index.revision
    }

    pub fn pdfs(&self) -> &SessionPdfs {
        &self.pdfs
    }

    pub fn load_index(&self) -> io::Result<SessionIndex> {
        let _guard = self.lock();
        let mut index = self.reconcile_index()?;
        if index.repaired {
            self.write_index(&mut index)?;
        } else {
            sort_entries(&mut index.entries);
            index.revision = self.state.revision.load(Ordering::Relaxed);
        }
        Ok(index)
    }

    pub fn load(&self, id: &str) -> io::Result<SessionFile> {
        let _guard = self.lock();
        let mut session = self.load_body_locked(id)?;
        self.read_index()?.restore_title(&mut session);
        Ok(session)
    }

    /// Search uses the titles already loaded by the workspace. Avoid reading
    /// and deserializing the entire index again for each conversation.
    pub fn load_for_search(&self, id: &str) -> io::Result<SessionFile> {
        let _guard = self.lock();
        self.load_body_locked(id)
    }

    /// Use the same reconciled index for the title and the write. Migration runs
    /// once at save time instead of issuing an intermediate body write.
    fn load_for_update(
        &self,
        id: &str,
        new_session: Option<SessionFile>,
    ) -> io::Result<(SessionFile, SessionIndex)> {
        let mut file = match read_session(&self.path(id)?, id) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                new_session.filter(|file| file.id == id).ok_or(error)?
            }
            result => result?,
        };
        let index = self.reconcile_index()?;
        index.restore_title(&mut file);
        Ok((file, index))
    }

    fn load_body_locked(&self, id: &str) -> io::Result<SessionFile> {
        let path = self.path(id)?;
        let mut session = read_session(&path, id)?;
        if self.migrate_pdfs(&mut session)? {
            atomic::write_json(&path, &session)?;
        }
        Ok(session)
    }

    fn migrate_pdfs(&self, session: &mut SessionFile) -> io::Result<bool> {
        let mut migrated = false;
        for message in &mut session.messages {
            if let ChatMessage::User {
                id: message_id,
                attachment: Some(attachment),
                ..
            } = message
            {
                migrated |= self.migrate_pdf(&session.id, message_id, attachment)?;
            }
        }
        Ok(migrated)
    }

    pub fn save(&self, file: &SessionFile) -> io::Result<()> {
        let _guard = self.lock();
        self.save_locked(file.clone(), self.reconcile_index()?)
            .map(drop)
    }

    /// Appends a completed turn without replacing edits made while it was running.
    pub fn append_turn(
        &self,
        session_id: &str,
        new_session: Option<SessionFile>,
        messages: [ChatMessage; 2],
        updated_at: i64,
    ) -> io::Result<SessionIndex> {
        let _guard = self.lock();
        let (mut file, index) = self.load_for_update(session_id, new_session)?;
        file.append_turn(messages, updated_at);
        self.save_locked(file, index)
    }

    /// Updates a retried answer in place, preserving edits and intervening turns.
    pub fn replace_assistant(
        &self,
        session_id: &str,
        replacement: ChatMessage,
        updated_at: i64,
    ) -> io::Result<SessionIndex> {
        let _guard = self.lock();
        let (mut file, index) = self.load_for_update(session_id, None)?;
        if !file.replace_assistant(replacement, updated_at) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "No matching assistant message",
            ));
        }
        self.save_locked(file, index)
    }

    /// Edits an existing reply, including one in a conversation that is no longer visible.
    pub fn edit_reply<T>(
        &self,
        session_id: &str,
        message_id: &str,
        updated_at: i64,
        edit: impl FnOnce(&mut super::Reply) -> T,
    ) -> io::Result<Option<T>> {
        let _guard = self.lock();
        let (mut file, index) = match self.load_for_update(session_id, None) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        let Some(result) = file.edit_reply(message_id, updated_at, edit) else {
            return Ok(None);
        };
        self.save_locked(file, index)?;
        Ok(Some(result))
    }

    fn save_locked(
        &self,
        mut stored: SessionFile,
        mut index: SessionIndex,
    ) -> io::Result<SessionIndex> {
        let path = self.path(&stored.id)?;
        self.migrate_pdfs(&mut stored)?;
        atomic::write_json(&path, &stored)?;
        if let Some(mut entry) = stored.entry() {
            if let Some(existing) = index.entries.iter_mut().find(|old| old.id == stored.id) {
                entry.extra = std::mem::take(&mut existing.extra);
                *existing = entry;
            } else {
                index.entries.push(entry);
            }
        }
        self.write_index(&mut index)?;
        Ok(index)
    }

    pub fn rename(&self, id: &str, title: &str) -> io::Result<bool> {
        let title = title.trim();
        if title.is_empty() {
            return Ok(false);
        }
        let _guard = self.lock();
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
        let _guard = self.lock();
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

    fn pending_index_path(&self) -> PathBuf {
        self.directory.join("index.pending")
    }

    fn read_index(&self) -> io::Result<SessionIndex> {
        #[cfg(test)]
        self.state.index_reads.fetch_add(1, Ordering::Relaxed);
        let pending = self.pending_index_path();
        let recovering = pending.try_exists()?;
        let path = if recovering {
            pending
        } else {
            self.index_path()
        };
        let value: Value = match atomic::read_json(&path) {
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
        let mut index = SessionIndex {
            repaired: recovering,
            ..SessionIndex::default()
        };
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
        #[cfg(test)]
        self.state.directory_scans.fetch_add(1, Ordering::Relaxed);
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
        Ok(index)
    }

    fn write_index(&self, index: &mut SessionIndex) -> io::Result<()> {
        // Invalidate older snapshots even if the body succeeded but the index write fails.
        index.revision = self
            .state
            .revision
            .fetch_add(1, Ordering::Release)
            .wrapping_add(1);
        sort_entries(&mut index.entries);
        // Keep the new metadata readable if replacing a locked index fails.
        let pending = self.pending_index_path();
        atomic::write_json(&pending, index)?;
        fs::rename(pending, self.index_path())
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

#[cfg(test)]
mod tests;
