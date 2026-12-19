use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, Pixels, ScrollHandle,
    Subscription, Window, WindowAppearance, base::input::InputState,
};
use mumo_core::{
    byok::{
        models::{byok_fetch_models, load_models_dev_cache, refresh_models_dev_catalog},
        types::{AuthMode, ProviderKind},
    },
    harness::types::QuoteInput,
    paths::AppPaths,
    storage::{
        Mode, ProviderStore, Session, SessionFile, SessionIndex, SessionStore, SettingsFile,
        SettingsStore,
    },
    theme::{ColorScheme, ThemePalette, mode_palette},
};
use serde_json::Value;

use crate::{
    background_layer::BackgroundLayer,
    components::{ToastMessage, ToastTone},
    composer::Composer,
    document::DocumentView,
    motion::{EASE_IN_OUT, EASE_SETTLE, PresenceState, PresenceTiming, Transition},
    speech_controller::{SavedTtsConnection, SpeechController, SpeechEvent},
    theme_sync::sync_base_theme,
    turn_config::{self, Model},
};

mod attachment;
mod conversation;
mod dialog;
mod history;
mod navigation;
mod render;
mod reply;
mod text_view;
mod turn;

use conversation::{ComposerModels, make_display};

const HISTORY_PAGE_SIZE: usize = 30;
const CHAT_PAGE_SIZE: usize = 30;
const SIDEBAR_DURATION: Duration = Duration::from_millis(300);
const SIDEBAR_OPEN_WIDTH: f32 = 256.0;
const SIDEBAR_RAIL_WIDTH: f32 = 56.0;
const SIDEBAR_BREAKPOINT: f32 = 768.0;
const SIDEBAR_SHEET_MOTION: PresenceTiming = PresenceTiming::new(200, EASE_IN_OUT);
const PALETTE_DURATION: Duration = Duration::from_millis(500);

type ReadyCallback = Box<dyn FnOnce(&mut Window, &mut App)>;

pub struct WorkspaceServices {
    paths: AppPaths,
    runtime: tokio::runtime::Handle,
    settings: Option<Arc<SettingsStore>>,
    sessions: SessionStore,
    snapshot: Option<mumo_core::snapshot::Snapshot>,
    preload_models: Option<tokio::task::JoinHandle<Vec<Model>>>,
    preload_history: Option<tokio::task::JoinHandle<std::io::Result<SessionIndex>>>,
    on_ready: Option<ReadyCallback>,
}

impl WorkspaceServices {
    pub fn new(paths: AppPaths, runtime: tokio::runtime::Handle) -> Self {
        let settings = SettingsStore::open(&paths).map(Arc::new);
        if let Err(error) = &settings {
            eprintln!("Could not open Mumo settings: {error}");
        }
        let sessions = SessionStore::new(&paths);
        let initial_settings = settings
            .as_ref()
            .ok()
            .map(|store| store.snapshot())
            .unwrap_or_default();
        // Read the bounded local snapshot before both model preload and onboarding routing.
        load_models_dev_cache(&paths);
        let preload_paths = paths.clone();
        let preload_models =
            Some(runtime.spawn_blocking(move || {
                turn_config::load_models(&preload_paths, &initial_settings)
            }));
        let preload_sessions = sessions.clone();
        let preload_history = Some(runtime.spawn_blocking(move || preload_sessions.load_index()));
        Self {
            paths,
            runtime,
            settings: settings.ok(),
            sessions,
            snapshot: None,
            preload_models,
            preload_history,
            on_ready: None,
        }
    }

    /// Connects the capture HUD controller so workspace changes reach the snapshot state.
    pub fn with_snapshot(mut self, snapshot: mumo_core::snapshot::Snapshot) -> Self {
        self.snapshot = Some(snapshot);
        self
    }

    /// Registers a one-shot callback invoked once initial models/history load and a frame renders.
    pub fn with_on_ready(mut self, callback: impl FnOnce(&mut Window, &mut App) + 'static) -> Self {
        self.on_ready = Some(Box::new(callback));
        self
    }

    fn settings(&self) -> SettingsFile {
        self.settings
            .as_ref()
            .map(|settings| settings.snapshot())
            .unwrap_or_default()
    }
}

pub struct Workspace {
    services: WorkspaceServices,
    settings: SettingsFile,
    settings_view: Option<Entity<crate::settings::SettingsView>>,
    onboarding_view: Option<Entity<crate::onboarding::OnboardingView>>,
    speech: Entity<SpeechController>,
    composer: Entity<Composer>,
    scheme: ColorScheme,
    palette: ThemePalette,
    palette_from: ThemePalette,
    palette_target: ThemePalette,
    palette_motion: Transition<1>,
    background: BackgroundLayer,
    mode: Mode,
    sidebar_open: bool,
    sidebar_motion: Transition<1>,
    sidebar_labels: PresenceState,
    sidebar_history: PresenceState,
    sidebar_sheet_open: bool,
    sidebar_sheet: PresenceState,
    sidebar_sheet_scrim: PresenceState,
    sidebar_sheet_focus: FocusHandle,
    sidebar_sheet_primary: FocusHandle,
    sidebar_sheet_restore: Option<FocusHandle>,
    sessions: Vec<Session>,
    history_loaded: bool,
    models_loaded: bool,
    on_ready: Option<ReadyCallback>,
    history_request: u64,
    history_limit: usize,
    sidebar_scroll: ScrollHandle,
    history_rename: Option<history::HistoryRename>,
    chat_scroll: ScrollHandle,
    chat_limit: usize,
    chat_errors: HashMap<Option<String>, Vec<ChatError>>,
    chat_extent: Rc<Cell<Pixels>>,
    chat_anchor: Option<(Pixels, Pixels)>,
    pub(super) pending_scroll_message: Option<String>,
    reply_arrival: Option<(String, Instant)>,
    session: Option<SessionFile>,
    session_needs_creation: bool,
    loading: Option<String>,
    session_request: u64,
    models: Vec<Model>,
    has_any_provider: bool,
    reauth_provider_id: Option<String>,
    models_request: u64,
    model_override: Option<ModelOverride>,
    jobs: HashMap<String, turn::RunningTurn>,
    quote: Option<QuoteInput>,
    quote_origin_target: Option<String>,
    attachment: Option<attachment::Attachment>,
    attachment_request: u64,
    reading_attachment: bool,
    toast: Option<ToastMessage>,
    toast_seq: u64,
    update_notice: Option<String>,
    dialog: Option<dialog::Dialog>,
    closing_dialog: Option<(dialog::Dialog, Instant)>,
    open_text: Option<text_view::TextView>,
    open_document: Option<(ReplyLocation, Entity<DocumentView>, Subscription)>,
    document_saves: HashMap<ReplyLocation, reply::DocumentSave>,
    needs_composer_refresh: bool,
    /// Live quiz card state per assistant message id (picked choice, fill-in input, focus).
    quiz_ui: HashMap<String, QuizUi>,
    quiz_chat: Option<reply::quiz_chat::QuizChat>,
    /// Explicit diff toggles per (message id, rewrite card index); absent falls back to the default.
    diff_shown: HashMap<(String, usize), bool>,
    /// Open back-translation sections and the ones being verified, by message id.
    back_open: HashSet<String>,
    grading: HashMap<ReplyLocation, String>,
    back_busy: HashSet<String>,
    _subscriptions: Vec<Subscription>,
}

struct QuizUi {
    focus: FocusHandle,
    picked: Option<usize>,
    input: Option<QuizInput>,
}

struct QuizInput {
    field: Entity<InputState>,
    _events: Subscription,
}

struct ModelOverride {
    session: Option<String>,
    mode: Mode,
    pin: Option<String>,
    reference: String,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ReplyLocation {
    session_id: String,
    message_id: String,
}

impl Workspace {
    pub fn new(
        mut services: WorkspaceServices,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let on_ready = services.on_ready.take();
        let settings = services.settings();
        crate::i18n::apply_settings(&settings);
        let scheme = color_scheme(&settings, window.appearance());
        let palette = resolve_palette(&settings, scheme);
        sync_base_theme(&palette, scheme, cx);

        let mode = Mode::Translate;
        let speech = cx.new(|cx| SpeechController::new(services.runtime.clone(), cx));
        let settings_view = services.settings.as_ref().map(|store| {
            let speech_ctrl = speech.clone();
            cx.new(|cx| {
                let mut view = crate::settings::SettingsView::new(
                    services.paths.clone(),
                    store.clone(),
                    services.runtime.clone(),
                    services.snapshot.clone(),
                    cx,
                );
                view.set_speech_controller(speech_ctrl, cx);
                view
            })
        });

        let onboarding_view = services.settings.as_ref().and_then(|store| {
            crate::onboarding::initial_step(&services.paths, store).map(|step| {
                cx.new(|cx| {
                    crate::onboarding::OnboardingView::new(
                        services.paths.clone(),
                        store.clone(),
                        services.runtime.clone(),
                        services.snapshot.clone(),
                        (step, palette, scheme),
                        window,
                        cx,
                    )
                })
            })
        });

        if on_ready.is_none()
            && let Some(ob) = &onboarding_view
        {
            ob.update(cx, |v, cx| {
                v.start_welcome_intro(cx);
                v.focus_handle(cx).focus(window, cx);
            });
        }

        let display = make_display(
            mode,
            scheme,
            &palette,
            &settings,
            ComposerModels {
                candidates: &[],
                active: None,
                setup_state: crate::composer::ComposerSetupState::Ready,
            },
            None,
        );
        let composer = cx.new(|cx| Composer::new(display, window, cx));
        if onboarding_view.is_none() {
            composer.update(cx, |composer, cx| composer.focus(window, cx));
        }

        let mut subscriptions = vec![
            cx.subscribe_in(&composer, window, Self::composer_event),
            cx.subscribe(&speech, |this, _, event: &SpeechEvent, cx| {
                if let SpeechEvent::Error(error) = event {
                    if let Some(settings) = &this.settings_view
                        && settings.read(cx).is_open()
                    {
                        settings.update(cx, |settings, cx| settings.error(error.clone(), cx));
                    } else if let Some((_, document, _)) = &this.open_document {
                        document.update(cx, |document, cx| {
                            document.show_toast(error.clone(), ToastTone::Error, cx);
                        });
                    } else if let Some(chat) = this.quiz_chat.as_mut().filter(|chat| chat.open) {
                        chat.error = Some(error.clone());
                    } else {
                        this.show_chat_error(error.clone(), cx);
                    }
                }
                cx.notify();
            }),
        ];

        if let Some(view) = &settings_view {
            view.update(cx, |view, cx| view.set_palette(palette, scheme, cx));
            subscriptions.push(cx.subscribe_in(
                view,
                window,
                |this, _, event: &crate::settings::SettingsEvent, window, cx| {
                    match event {
                        crate::settings::SettingsEvent::Changed(change) => {
                            this.apply_settings_change(change, window, cx);
                        }
                        crate::settings::SettingsEvent::ThemePreviewChanged => {
                            this.refresh_palette(window, cx);
                        }
                        crate::settings::SettingsEvent::UpdateNotice(version) => {
                            this.update_notice.clone_from(version);
                        }
                        crate::settings::SettingsEvent::Closed => {
                            // Reload models/auth readiness on return from Settings (completed OR cancelled),
                            // preserving the user's draft text and restoring composer focus without auto-sending.
                            this.settings = this.services.settings();
                            this.reload_models(window, cx);
                            this.focus_composer(window, cx);
                        }
                    }
                    cx.notify();
                },
            ));
        }

        if let Some(view) = &onboarding_view {
            subscriptions.push(cx.subscribe_in(
                view,
                window,
                |this, _, event: &crate::onboarding::OnboardingEvent, window, cx| {
                    match event {
                        crate::onboarding::OnboardingEvent::Changed(change) => {
                            this.apply_settings_change(change, window, cx);
                        }
                        crate::onboarding::OnboardingEvent::ThemePreview => {
                            this.refresh_palette(window, cx);
                        }
                        crate::onboarding::OnboardingEvent::Completed => {
                            this.onboarding_view = None;
                            this.settings = this.services.settings();
                            this.refresh_palette(window, cx);
                            this.sync_snapshot();
                            this.reload_models(window, cx);
                            this.refresh_composer(window, cx);
                            this.composer
                                .update(cx, |composer, cx| composer.focus(window, cx));
                        }
                    }
                    cx.notify();
                },
            ));
        }

        let weak = cx.weak_entity();
        subscriptions.push(window.observe_window_appearance(move |window, cx| {
            if let Some(workspace) = weak.upgrade() {
                workspace.update(cx, |this, cx| this.refresh_palette(window, cx));
            }
        }));

        let mut view = Self {
            services,
            settings,
            settings_view,
            onboarding_view,
            speech,
            composer,
            scheme,
            palette,
            palette_from: palette,
            palette_target: palette,
            palette_motion: Transition::new([1.0]),
            background: BackgroundLayer::default(),
            mode,
            sidebar_open: true,
            sidebar_motion: Transition::new([1.0]),
            sidebar_labels: PresenceState::new(true),
            sidebar_history: PresenceState::new(true),
            sidebar_sheet_open: false,
            sidebar_sheet: PresenceState::new(false),
            sidebar_sheet_scrim: PresenceState::new(false),
            sidebar_sheet_focus: cx.focus_handle(),
            sidebar_sheet_primary: cx.focus_handle(),
            sidebar_sheet_restore: None,
            sessions: Vec::new(),
            history_loaded: false,
            models_loaded: false,
            on_ready,
            history_request: 0,
            history_limit: HISTORY_PAGE_SIZE,
            sidebar_scroll: ScrollHandle::new(),
            history_rename: None,
            chat_scroll: ScrollHandle::new(),
            chat_limit: CHAT_PAGE_SIZE,
            chat_errors: HashMap::new(),
            chat_extent: Rc::default(),
            chat_anchor: None,
            pending_scroll_message: None,
            reply_arrival: None,
            session: None,
            session_needs_creation: false,
            loading: None,
            session_request: 0,
            models: Vec::new(),
            has_any_provider: false,
            reauth_provider_id: None,
            models_request: 0,
            model_override: None,
            jobs: HashMap::new(),
            quote: None,
            quote_origin_target: None,
            attachment: None,
            attachment_request: 0,
            reading_attachment: false,
            toast: None,
            toast_seq: 0,
            update_notice: None,
            dialog: None,
            closing_dialog: None,
            open_document: None,
            open_text: None,
            document_saves: HashMap::new(),
            needs_composer_refresh: false,
            quiz_ui: HashMap::new(),
            quiz_chat: None,
            diff_shown: HashMap::new(),
            back_open: HashSet::new(),
            grading: HashMap::new(),
            back_busy: HashSet::new(),
            _subscriptions: subscriptions,
        };
        if view.services.settings.is_none() {
            view.show_error(
                ui_text!("workspace.navigation.settings.settings_file_load"),
                cx,
            );
        }
        view.reload_models(window, cx);
        view.reload_history(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.quiet_refresh_models(window, cx);
            });
        })
        .detach();
        view
    }

    pub fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = &self.onboarding_view {
            view.read(cx).focus_handle(cx).focus(window, cx);
        } else if let Some(chat) = self.quiz_chat.as_ref().filter(|chat| chat.open) {
            chat.draft.focus_handle(cx).focus(window, cx);
        } else {
            self.composer
                .update(cx, |composer, cx| composer.focus(window, cx));
        }
    }

    pub(super) fn maybe_signal_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !(self.models_loaded && self.history_loaded) {
            return;
        }
        let Some(callback) = self.on_ready.take() else {
            return;
        };
        let slot: Rc<RefCell<Option<ReadyCallback>>> = Rc::new(RefCell::new(Some(callback)));
        let next_frame_slot = slot.clone();
        let ob_next = self.onboarding_view.clone();
        let ob_fallback = self.onboarding_view.clone();
        window.refresh();
        window.on_next_frame(move |window, cx| {
            if let Some(cb) = next_frame_slot.borrow_mut().take() {
                cb(window, cx);
                if let Some(ob) = &ob_next {
                    ob.update(cx, |v, cx| v.start_welcome_intro(cx));
                }
            }
        });
        // Fallback in case the OS suppresses paint ticks while the window is hidden.
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let _ = cx.update(move |window, cx| {
                if let Some(cb) = slot.borrow_mut().take() {
                    cb(window, cx);
                    if let Some(ob) = &ob_fallback {
                        ob.update(cx, |v, cx| v.start_welcome_intro(cx));
                    }
                }
            });
        })
        .detach();
    }

    pub fn snapshot_shortcut_error(&mut self, keys: String, cx: &mut Context<Self>) {
        let message = ui_fmt!(
            "settings.snapshot.controls.hotkey_conflict_hint",
            keys = keys
        );
        if let Some(settings) = &self.settings_view
            && settings.read(cx).is_open()
        {
            settings.update(cx, |settings, cx| settings.error(message, cx));
        } else {
            self.show_error(message, cx);
        }
    }

    pub fn minimize_to_tray(&self) -> bool {
        self.settings
            .extra
            .get("minimizeToTray")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub(super) fn close_open_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_text.take().is_some() {
            gpui_kit::base::TextSelection::activate_scope(Default::default(), window, cx);
        }
        if let Some((_, doc, _)) = self.open_document.take() {
            doc.update(cx, |doc, cx| doc.clear_images(window, cx));
        }
    }

    fn chat_id(&self) -> Option<String> {
        self.session.as_ref().map(|file| file.id.clone())
    }

    fn show_chat_error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.record_chat_error(self.chat_id(), message.into());
        cx.notify();
    }

    fn record_chat_error(&mut self, id: Option<String>, message: String) {
        let position = (id == self.chat_id()).then(|| {
            self.chat_scroll.scroll_to_bottom();
            self.session.as_ref().map_or(0, |file| file.messages.len())
        });
        let errors = self.chat_errors.entry(id).or_default();
        if !errors
            .last()
            .is_some_and(|last| last.position == position && last.message == message)
        {
            errors.push(ChatError { position, message });
        }
    }

    pub(super) fn show_error(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        let id = self.show_error_toast(message, cx);
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            let _ = weak.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|t| t.id == id) {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn show_error_toast(&mut self, message: impl Into<String>, cx: &mut Context<Self>) -> u64 {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let id = self.toast_seq;
        self.toast = Some(ToastMessage {
            id,
            tone: ToastTone::Error,
            text: message.into(),
            title: None,
        });
        cx.notify();
        id
    }

    fn apply_settings_change(
        &mut self,
        change: &crate::settings::SettingsChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::settings::SettingsChange;
        self.settings = self.services.settings();
        match change {
            SettingsChange::Theme => self.refresh_palette(window, cx),
            SettingsChange::BackgroundImage => self.background.reload(),
            SettingsChange::Providers | SettingsChange::Models => {
                self.sync_snapshot();
                self.reload_models(window, cx);
            }
            SettingsChange::Snapshot => {
                self.sync_snapshot();
                self.refresh_composer(window, cx);
            }
            SettingsChange::General => {
                crate::i18n::apply_settings(&self.settings);
                for input in self.quiz_ui.values().filter_map(|ui| ui.input.as_ref()) {
                    input.field.update(cx, |state, cx| {
                        state.set_placeholder(
                            ui_text!("workspace.reply.quiz_answer_placeholder"),
                            window,
                            cx,
                        )
                    });
                }
                if let Some(chat) = &self.quiz_chat {
                    chat.draft.update(cx, |state, cx| {
                        state.set_placeholder(ui_text!("messages.quiz.placeholder"), window, cx)
                    });
                }
                self.refresh_composer(window, cx);
            }
            SettingsChange::Speech | SettingsChange::Glossary | SettingsChange::Styles => {
                self.refresh_composer(window, cx);
            }
        }
    }

    fn reload_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.models_request = self.models_request.wrapping_add(1);
        let request = self.models_request;
        let preloaded = self.services.preload_models.take();
        let paths = self.services.paths.clone();
        let settings = self.settings.clone();
        let task = self.services.runtime.spawn_blocking(move || {
            let models = match preloaded {
                Some(handle) => tokio::runtime::Handle::current()
                    .block_on(handle)
                    .unwrap_or_else(|_| turn_config::load_models(&paths, &settings)),
                None => turn_config::load_models(&paths, &settings),
            };
            let (has_provider, reauth_provider, gemini) =
                inspect_provider_readiness(&paths, &settings);
            (models, has_provider, reauth_provider, gemini)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.models_request != request {
                    return;
                }
                if let Ok((models, has_provider, reauth_provider, gemini)) = result {
                    this.speech.update(cx, |speech, cx| {
                        speech.gemini_providers = gemini;
                        cx.notify();
                    });
                    this.models = models;
                    this.has_any_provider = has_provider;
                    this.reauth_provider_id = reauth_provider;
                    this.sync_snapshot();
                    this.refresh_composer(window, cx);
                }
                if !this.models_loaded {
                    this.models_loaded = true;
                    this.refresh_model_metadata(window, cx);
                }
                this.maybe_signal_ready(window, cx);
            });
        })
        .detach();
    }

    // Start once after consuming the preload. Readiness never waits for the network.
    fn refresh_model_metadata(&self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.services.paths.clone();
        let task = self
            .services
            .runtime
            .spawn(async move { refresh_models_dev_catalog(&paths).await });
        cx.spawn_in(window, async move |this, cx| {
            if !task.await.unwrap_or(false) {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.settings = this.services.settings();
                this.reload_models(window, cx);
                if let Some(settings) = &this.settings_view {
                    settings.update(cx, |view, cx| view.refresh_model_metadata(cx));
                }
                if let Some(onboarding) = &this.onboarding_view {
                    onboarding.update(cx, |view, cx| view.refresh_model_metadata(cx));
                }
            });
        })
        .detach();
    }

    /// Quietly refreshes model catalogs for enabled external providers once on launch;
    /// errors are ignored so offline setups stay quiet on screen.
    fn quiet_refresh_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.onboarding_view.is_some() {
            return;
        }
        let paths = self.services.paths.clone();
        let settings = self.settings.clone();
        let task = self.services.runtime.spawn(async move {
            let store = ProviderStore::new(&paths);
            let ids = turn_config::merged_provider_ids(&store, &settings);
            let mut any_changed = false;
            for id in ids {
                let Ok(provider) = store.load(&id) else {
                    continue;
                };
                if !provider.enabled || provider.kind() == Some(ProviderKind::ManagedLocal) {
                    continue;
                }
                let Some(input) = turn_config::fetch_models_input(&provider) else {
                    continue;
                };
                let Ok(merged) = turn_config::merge_discovered_models(
                    &provider.models,
                    byok_fetch_models(input).await,
                ) else {
                    continue;
                };
                if store
                    .replace_models_if_unchanged(&provider, merged)
                    .unwrap_or(false)
                {
                    any_changed = true;
                }
            }
            any_changed
        });

        cx.spawn_in(window, async move |this, cx| {
            if task.await.unwrap_or(false) {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.reload_models(window, cx);
                });
            }
        })
        .detach();
    }

    fn refresh_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (scheme, target) = self
            .settings_view
            .as_ref()
            .and_then(|view| view.read(cx).theme_preview_palette())
            .or_else(|| {
                self.onboarding_view
                    .as_ref()
                    .map(|view| view.read(cx).theme_preview_palette(window.appearance()))
            })
            .unwrap_or_else(|| {
                let scheme = color_scheme(&self.settings, window.appearance());
                (scheme, resolve_palette(&self.settings, scheme))
            });
        self.scheme = scheme;
        sync_base_theme(&target, self.scheme, cx);

        if !palette_eq(&target, &self.palette_target) {
            self.palette_from = self.palette;
            self.palette_target = target;
            self.palette_motion = Transition::new([0.0]);
            self.palette_motion
                .retarget([1.0], Instant::now(), PALETTE_DURATION, EASE_SETTLE);
        } else {
            self.palette = target;
            self.palette_from = target;
            self.palette_target = target;
        }

        if let Some(view) = &self.settings_view {
            view.update(cx, |view, cx| view.set_palette(target, self.scheme, cx));
        }
        if let Some(view) = &self.onboarding_view {
            view.update(cx, |view, cx| view.set_palette(target, self.scheme, cx));
        }
        if let Some((_, doc, _)) = &self.open_document {
            doc.update(cx, |doc, cx| {
                doc.set_palette(mode_palette(Mode::Translate, self.scheme), cx)
            });
        }
        self.refresh_composer(window, cx);
    }

    pub(crate) fn patch_settings(&mut self, edit: impl FnOnce(&mut SettingsFile)) {
        let message = match &self.services.settings {
            Some(store) => match store.patch(edit) {
                Ok(()) => {
                    self.settings = store.snapshot();
                    return;
                }
                Err(error) => ui_fmt!("workspace.session.settings_save_error", error = error),
            },
            None => ui_text!("workspace.navigation.settings.settings_file_load").into(),
        };
        self.record_chat_error(self.chat_id(), message);
    }
}

// Keep local errors out of model context and stored message pairs.
struct ChatError {
    position: Option<usize>,
    message: String,
}

impl Drop for Workspace {
    fn drop(&mut self) {
        for job in self.jobs.values() {
            job.task.abort();
        }
    }
}

pub(crate) fn color_scheme(settings: &SettingsFile, appearance: WindowAppearance) -> ColorScheme {
    match settings.theme.as_str() {
        "light" => ColorScheme::Light,
        "dark" => ColorScheme::Dark,
        _ if matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ) =>
        {
            ColorScheme::Dark
        }
        _ => ColorScheme::Light,
    }
}

pub(crate) fn resolve_palette(settings: &SettingsFile, scheme: ColorScheme) -> ThemePalette {
    crate::settings::theme_palette(settings, scheme)
}

fn palette_eq(a: &ThemePalette, b: &ThemePalette) -> bool {
    a.background == b.background
        && a.foreground == b.foreground
        && a.card == b.card
        && a.primary == b.primary
        && a.secondary == b.secondary
        && a.accent == b.accent
        && a.border == b.border
        && a.sidebar == b.sidebar
        && a.content == b.content
}

fn inspect_provider_readiness(
    paths: &AppPaths,
    settings: &SettingsFile,
) -> (bool, Option<String>, Vec<SavedTtsConnection>) {
    let mut gemini = Vec::new();
    let store = ProviderStore::new(paths);
    let ids = turn_config::merged_provider_ids(&store, settings);
    let local_installed = !mumo_core::byok::managed_local::local_models_list(paths)
        .unwrap_or_default()
        .is_empty();
    let mut has_provider = local_installed;
    let mut reauth_provider = None;
    for id in ids {
        if id == "mumo-local" {
            continue;
        }
        let Ok(provider) = store.load(&id) else {
            continue;
        };
        if !provider.enabled {
            continue;
        }
        has_provider = true;
        let is_oauth = provider.auth_mode() == Some(AuthMode::OAuth);
        if provider.kind() == Some(ProviderKind::Gemini)
            && !is_oauth
            && tokio::runtime::Handle::current()
                .block_on(mumo_core::byok::keys::byok_has_api_key(id.clone()))
                .unwrap_or(false)
            && let Some(connection) = SavedTtsConnection::from_provider(&id, &provider)
        {
            gemini.push(connection);
        }
        if is_oauth
            && reauth_provider.is_none()
            && let Ok(Some(status)) = mumo_core::byok::oauth::oauth_status(&id)
            && status.needs_reauth
        {
            reauth_provider = Some(id);
        }
    }
    (has_provider, reauth_provider, gemini)
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
