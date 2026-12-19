use super::*;

#[test]
fn chat_omits_picker_row_without_changing_translation_or_learning() {
    assert!(!show_input_pickers(Mode::Talk, false));
    assert!(!show_input_pickers(Mode::Talk, true));
    assert!(show_input_pickers(Mode::Translate, false));
    assert!(show_input_pickers(Mode::Learn, false));
    assert!(!show_input_pickers(Mode::Translate, true));
    assert!(!show_input_pickers(Mode::Learn, true));
}
