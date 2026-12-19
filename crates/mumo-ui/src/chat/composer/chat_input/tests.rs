use super::*;

#[test]
fn only_submit_keys_send_a_draft() {
    for enter_to_send in [false, true] {
        assert_eq!(submit_key(enter_to_send, false, false), enter_to_send);
        assert!(submit_key(enter_to_send, true, false));
        assert!(!submit_key(enter_to_send, false, true));
        assert!(!submit_key(enter_to_send, true, true));
    }
}
