use windows::Win32::{
    System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
    UI::Accessibility::{
        IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern, TreeScope,
        TreeScope_Children, UIA_ButtonControlTypeId, UIA_InvokePatternId,
    },
};

use super::controls::unique;
use super::{AUTOMATION_ERROR, CONTROLS_ERROR, HEAD, LENGTH, PLAY, SAVE, STOP, TAIL};

pub(super) struct ComApartment;

impl ComApartment {
    pub(super) fn start() -> Result<Self, String> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }
            .map_err(|_| AUTOMATION_ERROR.to_string())?;
        Ok(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub(super) struct Button {
    element: IUIAutomationElement,
    invoke: IUIAutomationInvokePattern,
}

impl Button {
    pub(super) fn new(element: IUIAutomationElement) -> Option<Self> {
        let invoke = unsafe { element.GetCurrentPatternAs(UIA_InvokePatternId) }.ok()?;
        Some(Self { element, invoke })
    }

    pub(super) fn enabled(&self) -> Result<bool, String> {
        is_enabled(&self.element)
    }

    pub(super) fn invoke(&self) -> Result<(), String> {
        if !self.enabled()? {
            return Err(AUTOMATION_ERROR.into());
        }
        unsafe { self.invoke.Invoke() }.map_err(|_| AUTOMATION_ERROR.into())
    }
}

pub(super) fn is_enabled(element: &IUIAutomationElement) -> Result<bool, String> {
    unsafe { element.CurrentIsEnabled() }
        .map(|flag| flag.as_bool())
        .map_err(|_| AUTOMATION_ERROR.into())
}

pub(super) fn elements(
    uia: &IUIAutomation,
    root: &IUIAutomationElement,
    scope: TreeScope,
) -> Result<Vec<IUIAutomationElement>, String> {
    unsafe {
        let condition = uia
            .CreateTrueCondition()
            .map_err(|_| CONTROLS_ERROR.to_string())?;
        let descendants = root
            .FindAll(scope, &condition)
            .map_err(|_| CONTROLS_ERROR.to_string())?;
        let length = descendants
            .Length()
            .map_err(|_| CONTROLS_ERROR.to_string())?;
        (0..length)
            .map(|index| {
                descendants
                    .GetElement(index)
                    .map_err(|_| CONTROLS_ERROR.to_string())
            })
            .collect()
    }
}

fn is_button(element: &IUIAutomationElement) -> bool {
    unsafe { element.CurrentControlType() }.is_ok_and(|kind| kind == UIA_ButtonControlTypeId)
}

fn labels(element: &IUIAutomationElement) -> [String; 2] {
    unsafe { [element.CurrentName(), element.CurrentHelpText()] }
        .map(|text| text.map(|text| text.to_string()).unwrap_or_default())
}

pub(super) fn matched_label(label: &str, candidates: &[&str]) -> bool {
    let label = label.trim();
    // Menu hints and control tooltips can add the keyboard shortcut to the accessible caption.
    let without_hint = label
        .split(['(', '（', '\t'])
        .next()
        .unwrap_or(label)
        .trim_end();
    candidates
        .iter()
        .any(|candidate| without_hint.eq_ignore_ascii_case(candidate))
}

pub(super) fn named_button(
    elements: &[IUIAutomationElement],
    commands: &[&str],
) -> Option<IUIAutomationElement> {
    unique(
        elements
            .iter()
            .filter(|element| is_button(element))
            .filter(|element| {
                labels(element)
                    .iter()
                    .any(|label| matched_label(label, commands))
            }),
    )
    .cloned()
}

pub(super) fn known_wpf_buttons(
    uia: &IUIAutomation,
    panel: &IUIAutomationElement,
) -> Option<(Button, Button, Option<Button>, Option<IUIAutomationElement>)> {
    // VOICEROID2 and GynoidTalk share six direct toolbar buttons in the editor panel.
    // Some versions have unnamed icons. Require the full layout and reject conflicting labels.
    let buttons: Vec<_> = elements(uia, panel, TreeScope_Children)
        .ok()?
        .into_iter()
        .filter(is_button)
        .collect();
    let [play, stop, head, _tail, save, _length] = &buttons[..] else {
        return None;
    };
    let labels_match = buttons
        .iter()
        .zip([PLAY, STOP, HEAD, TAIL, SAVE, LENGTH])
        .all(|(button, expected)| {
            let labels = labels(button);
            labels.iter().all(|label| label.trim().is_empty())
                || labels.iter().any(|label| matched_label(label, expected))
        });
    labels_match.then_some(())?;
    Some((
        Button::new(play.clone())?,
        Button::new(stop.clone())?,
        Some(Button::new(head.clone())?),
        Some(save.clone()),
    ))
}
