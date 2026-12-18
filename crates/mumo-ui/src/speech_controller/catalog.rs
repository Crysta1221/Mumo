use super::*;
use uuid::Uuid;

/// A connection's models and speakers share credentials, not a language or model selection.
#[derive(Default)]
pub(super) struct SpeechCatalog {
    kind: String,
    url: Option<String>,
    model: Option<String>,
    pub(super) voices: Option<Vec<Voice>>,
    pub(super) models: Option<Vec<TtsModel>>,
    pub(super) pending: Option<Uuid>,
    pending_models: Option<Uuid>,
    pub(super) error: Option<String>,
    model_error: Option<String>,
    pub(super) missing_key: bool,
}

impl SpeechCatalog {
    fn matches(&self, conn: &SavedTtsConnection) -> bool {
        self.kind == conn.kind && self.url == conn.url && self.model == conn.model
    }

    fn prepare(&mut self, conn: &SavedTtsConnection) {
        if !self.matches(conn) {
            *self = Self {
                kind: conn.kind.clone(),
                url: conn.url.clone(),
                model: conn.model.clone(),
                ..Self::default()
            };
        }
    }

    pub(super) fn begin_models(&mut self, conn: &SavedTtsConnection) -> Option<Uuid> {
        if !conn.supports_model_discovery() {
            return None;
        }
        self.prepare(conn);
        if self.pending_models.is_some() || (self.models.is_some() && self.model_error.is_none()) {
            return None;
        }
        let request = Uuid::new_v4();
        self.pending_models = Some(request);
        Some(request)
    }

    pub(super) fn begin(&mut self, conn: &SavedTtsConnection) -> Option<Uuid> {
        self.prepare(conn);
        if self.pending.is_some() {
            return None;
        }
        let request = Uuid::new_v4();
        self.pending = Some(request);
        Some(request)
    }

    pub(super) fn finish(&mut self, request: Uuid, voices: Result<Vec<Voice>, String>) -> bool {
        // A key change can start another request for the same connection ID.
        if self.pending != Some(request) {
            return false;
        }
        self.pending = None;
        self.missing_key = matches!(&voices, Err(error) if error == tts::ANIWAFFLE_KEY_ERROR);
        self.error = match voices {
            Ok(list) => {
                self.voices = Some(list);
                None
            }
            Err(error) => Some(speech_error_message(error)),
        };
        true
    }

    pub(super) fn finish_models(
        &mut self,
        request: Uuid,
        models: Result<Vec<TtsModel>, String>,
    ) -> bool {
        if self.pending_models != Some(request) {
            return false;
        }
        self.pending_models = None;
        self.model_error = match models {
            Ok(list) => {
                self.models = Some(list);
                None
            }
            Err(error)
                if error == tts::ANIWAFFLE_KEY_ERROR || error == tts::ANIWAFFLE_ENDPOINT_ERROR =>
            {
                Some(speech_error_message(error))
            }
            Err(_) => {
                Some(ui_text!("settings.speech.language_voices.model_fetch_error").to_owned())
            }
        };
        true
    }
}

impl SpeechController {
    pub(super) fn catalog(&self, conn: &SavedTtsConnection) -> Option<&SpeechCatalog> {
        self.catalogs
            .get(&conn.id)
            .filter(|catalog| catalog.matches(conn))
    }

    pub fn voices_for_connection(&self, conn: &SavedTtsConnection) -> Option<&[Voice]> {
        conn.built_in_voices()
            .or_else(|| self.catalog(conn)?.voices.as_deref())
    }

    pub(crate) fn is_loading_models(&self, conn: &SavedTtsConnection) -> bool {
        self.catalog(conn)
            .is_some_and(|catalog| catalog.pending_models.is_some())
    }

    pub fn is_loading_voices(&self, conn: &SavedTtsConnection) -> bool {
        self.catalog(conn)
            .is_some_and(|catalog| catalog.pending.is_some() || catalog.pending_models.is_some())
    }

    pub fn voice_error(&self, conn: &SavedTtsConnection) -> Option<&str> {
        self.catalog(conn)?.error.as_deref()
    }

    pub fn catalog_error(&self, conn: &SavedTtsConnection) -> Option<&str> {
        let catalog = self.catalog(conn)?;
        catalog.error.as_deref().or(catalog.model_error.as_deref())
    }

    pub fn fetch_catalogs(
        &mut self,
        conn: &SavedTtsConnection,
        with_voices: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(parsed) = conn.into_connection() else {
            return;
        };
        let fetch_voices = with_voices
            && conn.built_in_voices().is_none()
            && self.engine_meta(&conn.kind).is_some();
        if !parsed.kind.supports_model_discovery() && !fetch_voices {
            return;
        }
        let catalog = self.catalogs.entry(conn.id.clone()).or_default();
        // A language can be assigned while the post-save model request is still pending.
        if let Some(request) = catalog.begin_models(conn) {
            let id = conn.id.clone();
            let task = self.runtime.spawn(tts::tts_list_models(parsed.clone()));
            cx.spawn(async move |weak: gpui_kit::WeakEntity<Self>, cx| {
                let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
                let _ = weak.update(cx, |this, cx| {
                    if let Some(catalog) = this.catalogs.get_mut(&id)
                        && catalog.finish_models(request, result)
                    {
                        // Only a stand-alone prefetch can surface errors without an assigned row.
                        let prefetch = catalog.pending.is_none()
                            && catalog.voices.is_none()
                            && catalog.error.is_none();
                        cx.emit(SpeechEvent::CatalogUpdated { id, prefetch });
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        if fetch_voices && let Some(request) = catalog.begin(conn) {
            let id = conn.id.clone();
            let task = self.runtime.spawn(tts_list_voices(parsed));
            cx.spawn(async move |weak: gpui_kit::WeakEntity<Self>, cx| {
                let result = task.await.unwrap_or_else(|err| Err(err.to_string()));
                let _ = weak.update(cx, |this, cx| {
                    if let Some(catalog) = this.catalogs.get_mut(&id)
                        && catalog.finish(request, result)
                    {
                        cx.emit(SpeechEvent::CatalogUpdated {
                            id,
                            prefetch: false,
                        });
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    pub fn invalidate_catalogs(&mut self, connection_id: &str) {
        self.catalogs.remove(connection_id);
    }
}
