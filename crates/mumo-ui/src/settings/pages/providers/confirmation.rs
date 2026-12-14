use super::*;
use crate::components::dialog::confirm_delete_dialog;
impl SettingsView {
    pub(in crate::settings) fn provider_confirmation(
        &self,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if self.providers.chatgpt_welcome {
            return Some(render_chatgpt_welcome(
                &self.palette,
                self.scheme,
                cx.listener(|this, _, _, cx| {
                    this.providers.chatgpt_welcome = false;
                    cx.notify();
                }),
            ));
        }
        let editor = self.providers.editor.as_ref()?;
        let p = self.palette;
        let scheme = self.scheme;
        let busy = editor.busy;
        if editor.confirm_delete_provider {
            Some(confirm_delete_dialog(
                "provider-del-confirm",
                true,
                ui_text!("settings.providers.provider_confirmation.provider_delete"),
                ui_text!("settings.providers.provider_confirmation.api_connection_settings_save"),
                ui_text!("common.delete"),
                busy,
                &p,
                scheme,
                cx.listener(|this, _, _, cx| {
                    if let Some(editor) = &mut this.providers.editor {
                        editor.confirm_delete_provider = false;
                        cx.notify();
                    }
                }),
                cx.listener(|this, _, _, cx| this.delete_provider(cx)),
            ))
        } else if editor.confirm_delete_key {
            Some(confirm_delete_dialog(
                "provider-key-del-confirm",
                true,
                ui_text!("settings.providers.provider_confirmation.api_key_delete"),
                ui_text!("settings.providers.provider_confirmation.api_key_delete_2"),
                ui_text!("common.delete"),
                busy,
                &p,
                scheme,
                cx.listener(|this, _, _, cx| {
                    if let Some(editor) = &mut this.providers.editor {
                        editor.confirm_delete_key = false;
                        cx.notify();
                    }
                }),
                cx.listener(|this, _, _, cx| this.delete_provider_key(cx)),
            ))
        } else {
            let mid = editor.deleting_model.clone()?;
            let mid_confirm = mid.clone();
            let pid_confirm = editor.editing_id.clone()?;
            Some(confirm_delete_dialog(
                "provider-model-del-confirm",
                true,
                ui_text!("settings.providers.provider_confirmation.model_delete"),
                ui_fmt!(
                    "settings.providers.provider_confirmation.add_delete",
                    mid = mid
                ),
                ui_text!("common.delete"),
                busy,
                &p,
                scheme,
                cx.listener(|this, _, _, cx| {
                    if let Some(editor) = &mut this.providers.editor {
                        editor.deleting_model = None;
                        cx.notify();
                    }
                }),
                cx.listener(move |this, _, _, cx| {
                    this.remove_manual_model(&pid_confirm, &mid_confirm, cx);
                }),
            ))
        }
    }
}
