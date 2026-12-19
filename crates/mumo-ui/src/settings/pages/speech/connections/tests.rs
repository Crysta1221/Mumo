use super::*;

#[test]
fn speech_key_prefill_never_reuses_a_saved_key_at_a_changed_address() {
    assert_eq!(key_change(true, None, "", false), KeyChange::Keep);
    assert_eq!(
        key_change(true, Some("saved"), "saved", false),
        KeyChange::Keep
    );
    assert_eq!(key_change(true, None, "", true), KeyChange::Reauthorize);
    assert_eq!(
        key_change(true, Some("saved"), " saved ", true),
        KeyChange::Reauthorize
    );
    assert_eq!(
        key_change(true, Some("saved"), "replacement", true),
        KeyChange::Replace
    );
    assert_eq!(key_change(false, None, "new", false), KeyChange::Replace);
    assert_eq!(key_change(false, None, "", true), KeyChange::Keep);
}
