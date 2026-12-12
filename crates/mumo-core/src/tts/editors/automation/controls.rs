use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::{
            Accessibility::{
                CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement,
                IUIAutomationTextPattern, IUIAutomationValuePattern, TextPatternRangeEndpoint_End,
                TextPatternRangeEndpoint_Start, TreeScope_Children, TreeScope_Descendants,
                UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_TextPatternId,
                UIA_ValuePatternId,
            },
            Controls::EM_SETSEL,
            WindowsAndMessaging::{
                ES_PASSWORD, ES_READONLY, GWL_STYLE, GetWindowLongPtrW, IsChild, SMTO_ABORTIFHUNG,
                SMTO_BLOCK, SMTO_ERRORONEXIT, SendMessageTimeoutW, WM_GETTEXT, WM_GETTEXTLENGTH,
                WM_SETTEXT,
            },
        },
    },
    core::{BSTR, Interface},
};

use crate::tts::Connection;
use crate::tts::engine::Engine;

use super::uia::{Button, elements, is_enabled, known_wpf_buttons, named_button};
use super::window::{editor_window, window_process};
use super::{
    AUTOMATION_ERROR, CONTROLS_ERROR, HEAD, PLAY, RESTORE_ERROR, SAVE, STOP, STOP_TIMEOUT,
    same_text, wait_until,
};

pub(super) struct Controls {
    pub(super) edit: Draft,
    pub(super) head: Option<Button>,
    pub(super) play: Button,
    pub(super) stop: Button,
    pub(super) save: Option<IUIAutomationElement>,
}

impl Controls {
    pub(super) fn read_text(&self) -> Result<String, String> {
        self.edit.read()
    }

    pub(super) fn set_text(&self, text: &str) -> Result<(), String> {
        self.edit.set(text)
    }

    pub(super) fn move_to_start(&self) -> Result<(), String> {
        if let Some(head) = &self.head {
            return head.invoke();
        }
        self.edit.move_to_start()
    }

    pub(super) fn busy(&self) -> Result<bool, String> {
        match &self.save {
            Some(save) => is_enabled(save).map(|enabled| !enabled),
            None => self.stop.enabled(),
        }
    }

    pub(super) fn stop_playback(&self) -> Result<(), String> {
        if self.stop.enabled()? {
            self.stop.invoke()?;
        }
        wait_until(STOP_TIMEOUT, || self.busy().map(|busy| !busy))?
            .then_some(())
            .ok_or_else(|| "読み上げソフトの停止を確認できませんでした。".into())
    }

    pub(super) fn restore_text(&self, inserted: &str, original: &str) -> Result<(), String> {
        let current = self.read_text().map_err(|_| RESTORE_ERROR.to_string())?;
        if same_text(&current, inserted) && !same_text(&current, original) {
            self.set_text(original)
                .map_err(|_| RESTORE_ERROR.to_string())?;
        }
        Ok(())
    }
}

pub(super) enum Draft {
    Automation {
        value: IUIAutomationValuePattern,
        text: Option<IUIAutomationTextPattern>,
    },
    RichEdit {
        root: HWND,
        window: HWND,
        process: u32,
    },
}

impl Draft {
    fn read(&self) -> Result<String, String> {
        match self {
            Self::Automation { value, .. } => unsafe { value.CurrentValue() }
                .map(|value| value.to_string())
                .map_err(|_| AUTOMATION_ERROR.into()),
            Self::RichEdit { .. } => {
                let length = self.rich_message(WM_GETTEXTLENGTH, 0, 0)?;
                if length >= 64 * 1024 - 1 {
                    return Err("読み上げソフトの元の原稿が長すぎます。".into());
                }
                let mut buffer = vec![0u16; length + 2];
                let copied =
                    self.rich_message(WM_GETTEXT, buffer.len(), buffer.as_mut_ptr() as isize)?;
                if copied >= buffer.len() - 1 {
                    return Err(AUTOMATION_ERROR.into());
                }
                String::from_utf16(&buffer[..copied]).map_err(|_| AUTOMATION_ERROR.into())
            }
        }
    }

    fn set(&self, text: &str) -> Result<(), String> {
        match self {
            Self::Automation { value, .. } => {
                unsafe { value.SetValue(&BSTR::from(text)) }.map_err(|_| AUTOMATION_ERROR.into())
            }
            Self::RichEdit { .. } => {
                let value: Vec<_> = text.encode_utf16().chain([0]).collect();
                if value.len() >= 64 * 1024 - 1 {
                    return Err("読み上げ原稿が長すぎます。".into());
                }
                (self.rich_message(WM_SETTEXT, 0, value.as_ptr() as isize)? == 1)
                    .then_some(())
                    .ok_or_else(|| AUTOMATION_ERROR.into())
            }
        }
    }

    fn can_move_to_start(&self) -> bool {
        !matches!(self, Self::Automation { text: None, .. })
    }

    fn move_to_start(&self) -> Result<(), String> {
        match self {
            Self::Automation {
                text: Some(text), ..
            } => unsafe {
                let range = text
                    .DocumentRange()
                    .map_err(|_| AUTOMATION_ERROR.to_string())?;
                range
                    .MoveEndpointByRange(
                        TextPatternRangeEndpoint_End,
                        &range,
                        TextPatternRangeEndpoint_Start,
                    )
                    .and_then(|_| range.Select())
                    .map_err(|_| AUTOMATION_ERROR.into())
            },
            Self::Automation { text: None, .. } => Err(CONTROLS_ERROR.into()),
            Self::RichEdit { .. } => self.rich_message(EM_SETSEL, 0, 0).map(|_| ()),
        }
    }

    fn rich_message(&self, message: u32, parameter: usize, data: isize) -> Result<usize, String> {
        let Self::RichEdit {
            root,
            window,
            process,
        } = self
        else {
            return Err(AUTOMATION_ERROR.into());
        };
        if !unsafe { IsChild(*root, *window) }.as_bool() || window_process(*window) != *process {
            return Err(AUTOMATION_ERROR.into());
        }
        // These system-defined messages are marshalled by Windows to the verified RichEdit control.
        let mut result = 0;
        let delivered = unsafe {
            SendMessageTimeoutW(
                *window,
                message,
                WPARAM(parameter),
                LPARAM(data),
                SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                1_000,
                Some(&mut result),
            )
        };
        (delivered.0 != 0)
            .then_some(result)
            .ok_or_else(|| AUTOMATION_ERROR.into())
    }
}

pub(super) fn controls(connection: &Connection) -> Result<Controls, String> {
    let window = editor_window(connection)?;
    let uia: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }
            .map_err(|_| AUTOMATION_ERROR.to_string())?;
    let tuning = uia
        .cast::<IUIAutomation2>()
        .map_err(|_| AUTOMATION_ERROR.to_string())?;
    unsafe {
        tuning
            .SetAutoSetFocus(false)
            .and_then(|_| tuning.SetConnectionTimeout(1_000))
            .and_then(|_| tuning.SetTransactionTimeout(1_000))
            .map_err(|_| AUTOMATION_ERROR.to_string())?;
    }
    let root = unsafe { uia.ElementFromHandle(window) }.map_err(|_| CONTROLS_ERROR.to_string())?;
    let wpf = matches!(connection.kind, Engine::Voiceroid2 | Engine::Gynoid);
    let editor_panel = if wpf {
        unique(
            elements(&uia, &root, TreeScope_Children)?
                .into_iter()
                .filter(|element| {
                    unsafe { element.CurrentAutomationId() }.is_ok_and(|id| id == "c")
                }),
        )
    } else {
        None
    };
    let scope = editor_panel.as_ref().unwrap_or(&root);
    let elements = elements(&uia, scope, TreeScope_Descendants)?;
    let mut edits: Vec<_> = elements
        .iter()
        .filter(|element| {
            unsafe { element.CurrentControlType() }.is_ok_and(|kind| {
                kind == UIA_EditControlTypeId || kind == UIA_DocumentControlTypeId
            })
        })
        .filter(|element| unsafe { element.CurrentIsPassword() }.is_ok_and(|flag| !flag.as_bool()))
        .filter_map(|element| {
            let value: IUIAutomationValuePattern =
                unsafe { element.GetCurrentPatternAs(UIA_ValuePatternId) }.ok()?;
            unsafe { value.CurrentIsReadOnly() }
                .is_ok_and(|flag| !flag.as_bool())
                .then_some((element, value))
        })
        .collect();
    if edits.len() > 1 {
        // The documented WPF editor and the legacy RichEdit both identify the draft independently of its contents.
        edits.retain(|(element, _)| {
            let id = unsafe { element.CurrentAutomationId() }.map(|value| value.to_string());
            let class = unsafe { element.CurrentClassName() }.map(|value| value.to_string());
            if editor_panel.is_some() {
                id.is_ok_and(|id| id == "TextBox")
            } else {
                class.is_ok_and(|class| class.to_ascii_lowercase().contains("richedit"))
            }
        });
    }
    let direct_edit = (connection.kind == Engine::VoiceroidEx)
        .then(|| locate_rich_edit(window, &elements))
        .flatten();
    let edit = if let Some(edit) = direct_edit {
        edit
    } else {
        let (element, value) = unique(edits.into_iter()).ok_or(CONTROLS_ERROR)?;
        let text = unsafe { element.GetCurrentPatternAs(UIA_TextPatternId) }.ok();
        Draft::Automation { value, text }
    };
    let named = || {
        Some((
            Button::new(named_button(&elements, PLAY)?)?,
            Button::new(named_button(&elements, STOP)?)?,
            named_button(&elements, HEAD).and_then(Button::new),
            named_button(&elements, SAVE),
        ))
    };
    let (play, stop, head, save) = if let Some(found) = named() {
        found
    } else if let Some(panel) = editor_panel {
        known_wpf_buttons(&uia, &panel).ok_or(CONTROLS_ERROR)?
    } else {
        return Err(CONTROLS_ERROR.into());
    };
    if head.is_none() && !edit.can_move_to_start() {
        return Err(CONTROLS_ERROR.into());
    }
    Ok(Controls {
        edit,
        head,
        play,
        stop,
        save,
    })
}

fn locate_rich_edit(root: HWND, elements: &[IUIAutomationElement]) -> Option<Draft> {
    let process = window_process(root);
    let window = unique(elements.iter().filter_map(|element| {
        let class = unsafe { element.CurrentClassName() }.ok()?.to_string();
        if !class.to_ascii_lowercase().contains("richedit") {
            return None;
        }
        let window = unsafe { element.CurrentNativeWindowHandle() }.ok()?;
        let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as i32;
        (unsafe { IsChild(root, window) }.as_bool()
            && window_process(window) == process
            && style & (ES_READONLY | ES_PASSWORD) == 0)
            .then_some(window)
    }))?;
    Some(Draft::RichEdit {
        root,
        window,
        process,
    })
}

pub(super) fn unique<T>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.next().is_none().then_some(first)
}
