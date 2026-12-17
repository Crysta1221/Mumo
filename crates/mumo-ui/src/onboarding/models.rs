use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use mumo_core::{
    byok::{
        MANAGED_LOCAL_PROVIDER_ID,
        managed_local::{InstalledModel, Repository, Variant, variant_quantization_label},
        types::{ProviderKind, ProviderTransport},
    },
    storage::{ProviderFile, SettingsFile, config::ModelSettings},
};

use crate::{
    components::{
        ListPopoverList,
        local_models::{LocalModelHost, RECOMMENDED_LOCAL_MODELS},
        model_picker::{ModelPicker, model_pickers},
    },
    providers::{ProviderPreset, format_byok_error},
    settings::{RoleUi, parts},
    turn_config::{
        Model, local_model, local_model_label, provider_display_name,
        roles::{Role, role_allows, role_pin, set_role_pin},
    },
    typography::{TextRole, TextRoleExt},
};

use super::{OnboardingView, Step, art::OnboardingArt, providers::PendingProvider};

/// Only translation is required. Optional modes must not silently request a download.
fn compute_role_assignments<'a>(
    models: &'a [Model],
    existing_roles: ModelSettings<'a>,
) -> impl Iterator<Item = (Role, Option<String>)> + 'a {
    Role::ALL.into_iter().map(move |role| {
        let pinned = existing_roles.pin(role);
        let mut candidates = models.iter().filter(|model| role_allows(model, role));
        let selected = match candidates
            .clone()
            .find(|model| Some(model.reference.as_str()) == pinned)
        {
            None if role == Role::Translate => candidates.next(),
            selection => selection,
        };
        (role, selected.map(|model| model.reference.clone()))
    })
}

fn local_reference(id: &str) -> String {
    format!("{MANAGED_LOCAL_PROVIDER_ID}:{id}")
}

fn local_id(reference: &str) -> Option<&str> {
    let (provider, id) = reference.split_once(':')?;
    (provider == MANAGED_LOCAL_PROVIDER_ID).then_some(id)
}

fn retarget_roles(settings: &mut SettingsFile, old: &str, new: &str) {
    for role in Role::ALL {
        if role_pin(settings, role).and_then(local_id) == Some(old) {
            set_role_pin(settings, role, Some(local_reference(new)));
        }
    }
}

struct Selection {
    repository: Repository,
    index: usize,
}

impl Selection {
    fn variant(&self) -> &Variant {
        &self.repository.variants[self.index]
    }
}

#[derive(Default)]
pub(super) struct LocalPlan {
    selections: Vec<Selection>,
    assigning: Option<Role>,
}

impl LocalPlan {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn pending(&self) -> impl Iterator<Item = (&Repository, &Variant)> {
        self.selections
            .iter()
            .map(|item| (&item.repository, item.variant()))
    }

    fn retain_pinned(&mut self, settings: &SettingsFile) {
        self.selections.retain(|item| {
            Role::ALL.into_iter().any(|role| {
                role_pin(settings, role).and_then(local_id) == Some(&item.variant().sha256)
            })
        });
    }

    fn choose(&mut self, settings: &mut SettingsFile, role: Role, selection: Selection) {
        let id = &selection.variant().sha256;
        if let Some((_, previous)) = self
            .pending()
            .find(|(repo, _)| repo.repo.eq_ignore_ascii_case(&selection.repository.repo))
        {
            retarget_roles(settings, &previous.sha256, id);
        }
        set_role_pin(settings, role, Some(local_reference(id)));
        self.selections.retain(|item| {
            !item
                .repository
                .repo
                .eq_ignore_ascii_case(&selection.repository.repo)
                && item.variant().sha256 != *id
        });
        self.selections.push(selection);
        self.retain_pinned(settings);
    }
}

fn pending_model(repo: &Repository, variant: &Variant) -> Model {
    let item = RECOMMENDED_LOCAL_MODELS
        .iter()
        .find(|item| item.repo.eq_ignore_ascii_case(&repo.repo));
    let name = item.map_or_else(
        || local_model_label(&variant.file),
        |item| item.title.into(),
    );
    local_model(
        &variant.sha256,
        name,
        None,
        item.is_some_and(|item| item.translation_only),
    )
}

/// Repository IDs are picker-only. Never write one to a role pin: a file hash is required.
fn append_recommendations(models: &mut Vec<Model>, installed: &[InstalledModel], plan: &LocalPlan) {
    for item in &RECOMMENDED_LOCAL_MODELS {
        if installed
            .iter()
            .any(|m| m.repo.eq_ignore_ascii_case(item.repo))
            || plan
                .pending()
                .any(|(r, _)| r.repo.eq_ignore_ascii_case(item.repo))
        {
            continue;
        }
        models.push(local_model(
            item.repo,
            item.title.into(),
            None,
            item.translation_only,
        ));
    }
}

fn unique_saved_retry_source<'a>(
    providers: &'a [ProviderFile],
    translate_pin: Option<&str>,
) -> Option<&'a ProviderFile> {
    let mut candidates = providers.iter().filter(|file| {
        file.enabled
            && ProviderTransport::from_file(file)
                .is_some_and(|t| t.kind != ProviderKind::ManagedLocal)
    });
    if let Some((id, _)) = translate_pin.and_then(|pin| pin.split_once(':')) {
        return candidates.find(|file| file.id == id);
    }
    let candidate = candidates.next()?;
    candidates.next().is_none().then_some(candidate)
}

impl OnboardingView {
    pub(super) fn init_model_pickers(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [gpui_kit::Entity<ListPopoverList>; 4] {
        model_pickers(
            ui_text!("onboarding.models.search"),
            window,
            cx,
            Self::assign_role,
        )
    }

    fn installed_local_models(&self) -> &[InstalledModel] {
        self.local_setup
            .as_ref()
            .map(|state| state.installed.as_ref())
            .or_else(|| self.catalog.as_ref()?.local.as_deref())
            .unwrap_or_default()
    }

    pub(super) fn selected_local_repo(&self) -> Option<&str> {
        let id = role_pin(&self.draft, Role::Translate).and_then(local_id)?;
        self.local_plan
            .pending()
            .find(|(_, v)| v.sha256 == id)
            .map(|(r, _)| r.repo.as_str())
            .or_else(|| {
                self.installed_local_models()
                    .iter()
                    .find(|m| m.id == id)
                    .map(|m| m.repo.as_str())
            })
    }

    pub(super) fn selected_local_choice(&self) -> Option<(&str, String)> {
        let id = role_pin(&self.draft, Role::Translate).and_then(local_id)?;
        self.local_plan
            .pending()
            .find(|(_, v)| v.sha256 == id)
            .map(|(repo, v)| (repo.repo.as_str(), variant_quantization_label(v)))
    }

    fn provider_filter(&self) -> Option<&str> {
        if self.selected_provider_is_local() {
            return Some(MANAGED_LOCAL_PROVIDER_ID);
        }
        self.pending_provider
            .as_ref()
            .map(|pending| pending.file.id.as_str())
            .or_else(|| {
                self.selected_preset
                    .and_then(ProviderPreset::by_id)?
                    .existing(&self.catalog.as_ref()?.providers)
                    .map(|file| file.id.as_str())
            })
    }

    pub(super) fn role_models(&self) -> Vec<Model> {
        let provider = self.provider_filter();
        let mut models: Vec<_> = self
            .catalog
            .iter()
            .flat_map(|catalog| catalog.models.iter())
            .filter(|model| provider.is_none_or(|id| model.target.provider_id == id))
            .cloned()
            .collect();
        if self.selected_provider_is_local() {
            // The curated restriction also applies if an older install lacks profile metadata.
            for installed in self.installed_local_models() {
                if RECOMMENDED_LOCAL_MODELS.iter().any(|item| {
                    item.translation_only && item.repo.eq_ignore_ascii_case(&installed.repo)
                }) && let Some(model) =
                    models.iter_mut().find(|m| m.raw_model_id == installed.id)
                {
                    model.target.translation_only = true;
                }
            }
            for (repo, variant) in self.local_plan.pending() {
                if !models
                    .iter()
                    .any(|model| model.raw_model_id == variant.sha256)
                {
                    models.push(pending_model(repo, variant));
                }
            }
        }
        models
    }

    pub(super) fn translation_selected(&self) -> bool {
        let Some(pin) = role_pin(&self.draft, Role::Translate) else {
            return false;
        };
        if self.selected_provider_is_local() {
            return self.selected_local_repo().is_some();
        }
        let provider = self.provider_filter();
        self.catalog.as_ref().is_some_and(|catalog| {
            catalog.models.iter().any(|model| {
                model.reference == pin && provider.is_none_or(|id| model.target.provider_id == id)
            })
        })
    }

    pub(super) fn models_empty(&self) -> bool {
        let Some(catalog) = &self.catalog else {
            return false;
        };
        // A managed-local setup can choose an uninstalled recommendation.
        if self.selected_provider_is_local() && self.local_setup.is_some() {
            return false;
        }
        let provider = self.provider_filter();
        !catalog
            .models
            .iter()
            .any(|model| provider.is_none_or(|id| model.target.provider_id == id))
    }

    fn saved_model_retry_source(&self) -> Option<&ProviderFile> {
        // Presets chosen in this setup use their pending edit. Never switch to an
        // unrelated saved connection merely because its configuration exists.
        if self.selected_preset.is_some() {
            return None;
        }
        unique_saved_retry_source(
            &self.catalog.as_ref()?.providers,
            role_pin(&self.draft, Role::Translate),
        )
    }

    pub(super) fn can_retry_empty_models(&self) -> bool {
        self.models_empty()
            && !self.selected_provider_is_local()
            && match &self.pending_provider {
                Some(pending) => pending.can_retry_models(),
                None => self.saved_model_retry_source().is_some(),
            }
    }

    pub(super) fn retry_empty_models(&mut self, cx: &mut Context<Self>) {
        if self.step != Step::Models || self.is_any_busy() || !self.can_retry_empty_models() {
            return;
        }
        let Some(mut pending) = self.pending_provider.clone().or_else(|| {
            self.saved_model_retry_source()
                .map(PendingProvider::from_saved_for_model_retry)
        }) else {
            return;
        };
        self.refreshing_empty_models = true;
        cx.notify();
        let paths = self.paths.clone();
        let job = self.runtime.spawn(async move {
            pending.retry_models(&paths).await?;
            Ok(pending)
        });
        cx.spawn(async move |weak, cx| {
            let result = job.await.unwrap_or_else(|err| Err(err.to_string()));
            let _ = weak.update(cx, |this, cx| {
                this.refreshing_empty_models = false;
                match result {
                    Ok(pending) => {
                        this.pending_provider = Some(pending);
                        this.refresh_catalog(None, true, cx);
                    }
                    Err(err) => this.show_error(
                        ui_fmt!(
                            "onboarding.providers.fetch_failed",
                            err = format_byok_error(&err)
                        ),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn models_art(&self) -> OnboardingArt {
        let provider = self.pending_provider.as_ref().map(|p| &p.file).or_else(|| {
            let id = role_pin(&self.draft, Role::Translate)?.split_once(':')?.0;
            self.catalog
                .as_ref()?
                .providers
                .iter()
                .find(|file| file.id == id)
        });
        let label = if self.selected_provider_is_local() || self.selected_local_repo().is_some() {
            ui_text!("onboarding.models.this_pc")
        } else if let Some(file) = provider {
            provider_display_name(file)
        } else {
            self.selected_preset
                .and_then(ProviderPreset::by_id)
                .map_or("", |preset| (preset.name)())
        };
        OnboardingArt::Models {
            label: label.to_owned().into(),
            logo: self.selected_preset.or_else(|| {
                let file = provider?;
                let preset = ProviderPreset::by_id(file.preset_id().unwrap_or(&file.id))?;
                (file.kind()? == preset.kind).then_some(preset.preset_id)
            }),
        }
    }

    pub(super) fn choose_installed_local(&mut self, id: &str, cx: &mut Context<Self>) {
        if self
            .installed_local_models()
            .iter()
            .any(|model| model.id == id)
        {
            self.pin_model(Role::Translate, Some(local_reference(id)), cx);
        }
    }

    fn pin_model(&mut self, role: Role, reference: Option<String>, cx: &mut Context<Self>) {
        if reference.is_none() {
            self.cleared_roles.insert(role);
        } else {
            self.cleared_roles.remove(&role);
        }
        set_role_pin(&mut self.draft, role, reference);
        self.local_plan.retain_pinned(&self.draft);
        cx.notify();
    }

    fn assign_role(&mut self, role: Role, reference: Option<String>, cx: &mut Context<Self>) {
        if self.local_setup.is_some()
            && self.selected_provider_is_local()
            && let Some(id) = reference.as_deref().and_then(local_id)
        {
            let candidate = RECOMMENDED_LOCAL_MODELS
                .iter()
                .find(|item| item.repo.eq_ignore_ascii_case(id))
                .map(|item| item.repo.to_owned());
            // Re-selecting an active option lets the user change its shared quantization.
            let reopen = role_pin(&self.draft, role) == reference.as_deref();
            let repo = candidate.or_else(|| {
                self.local_plan
                    .pending()
                    .find(|(_, v)| reopen && v.sha256 == id)
                    .map(|(r, _)| r.repo.clone())
            });
            if let Some(repo) = repo {
                self.local_plan.assigning = Some(role);
                self.inspect_repo(repo, cx);
                return;
            }
        }
        if let Some(pin) = &reference
            && !self
                .role_models()
                .iter()
                .any(|m| m.reference == *pin && role_allows(m, role))
        {
            return;
        }
        self.pin_model(role, reference, cx);
    }

    pub(super) fn close_local_variant(&mut self, cx: &mut Context<Self>) -> bool {
        if self
            .local_setup
            .as_mut()
            .is_some_and(|state| state.dismiss(cx))
        {
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn queue_local_variant(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.local_setup.as_mut() else {
            return;
        };
        if state.is_busy() {
            return;
        }
        let Some(index) = state.repository.as_ref().and_then(|repo| {
            repo.variants
                .iter()
                .position(|v| Some(&v.file) == state.selected_variant.as_ref())
        }) else {
            return;
        };
        let role = match self.step {
            Step::Providers => Role::Translate,
            Step::Models => {
                let Some(role) = self.local_plan.assigning.take() else {
                    return;
                };
                role
            }
            _ => return,
        };
        let Some(repository) = state.repository.take() else {
            return;
        };
        state.selected_variant = None;
        state.variant_picker_open = false;
        state.set_inputs_disabled(false, cx);
        self.local_plan
            .choose(&mut self.draft, role, Selection { repository, index });
        self.cleared_roles.remove(&role);
        cx.notify();
    }

    pub(super) fn ensure_default_role_models(&mut self, cx: &mut Context<Self>) {
        let models = self.role_models();
        if models.is_empty() {
            return;
        }
        let changes: Vec<_> = compute_role_assignments(&models, self.draft.model_settings())
            .filter(|(role, desired)| {
                !self.cleared_roles.contains(role)
                    && role_pin(&self.draft, *role) != desired.as_deref()
            })
            .collect();
        for (role, reference) in changes {
            set_role_pin(&mut self.draft, role, reference);
        }
        self.local_plan.retain_pinned(&self.draft);
        cx.notify();
    }

    pub(super) fn render_models(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if self.catalog.is_none() {
            return self.catalog_loading();
        }
        let p = self.palette;
        let mut models = self.role_models();
        if self.selected_provider_is_local() && self.local_setup.is_some() {
            for (repo, variant) in self.local_plan.pending() {
                if let Some(model) = models.iter_mut().find(|m| m.raw_model_id == variant.sha256)
                    && RECOMMENDED_LOCAL_MODELS
                        .iter()
                        .any(|item| item.repo.eq_ignore_ascii_case(&repo.repo))
                {
                    model.name =
                        format!("{} · {}", model.name, variant_quantization_label(variant));
                }
            }
            append_recommendations(&mut models, self.installed_local_models(), &self.local_plan);
        }
        if models.is_empty() {
            return div().into_any_element();
        }
        // The compact onboarding group still fits its standard picker at 486px.
        let stack_controls = window.viewport_size().width <= px(485.);
        let mut card = parts::group_surface(&p);
        for (index, role) in Role::ALL.into_iter().enumerate() {
            let (control, _) = ModelPicker {
                role,
                picker: &self.model_pickers[index],
                unassigned: role.unassigned_label(true),
                accessible: format!(
                    "{}: {}",
                    ui_fmt!("onboarding.models.role_accessible", role.onboarding_label()),
                    role.description(),
                ),
                stack_controls,
            }
            .render(&self.draft, &models, p, cx);
            card = card.child(
                parts::group_row(&p, index > 0)
                    .when_else(
                        stack_controls,
                        |row| row.flex_col().items_stretch(),
                        |row| row.min_h(px(54.)).py(px(9.)),
                    )
                    .child(
                        div()
                            .text_role(TextRole::InteractiveItem)
                            .font_weight(FontWeight::MEDIUM)
                            .child(role.onboarding_label()),
                    )
                    .child(control),
            );
        }
        card.into_any_element()
    }
}

#[cfg(test)]
mod tests;
