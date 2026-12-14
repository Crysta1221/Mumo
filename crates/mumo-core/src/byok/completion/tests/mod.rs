use super::*;

#[test]
fn capture_parallelism_scales_remote_targets_only() {
    let local = PreparedTarget::test_local("http://127.0.0.1:11434/v1".into(), None, false);
    assert_eq!(local.capture_parallelism(), 1);

    let remote = PreparedTarget {
        provider_id: "openai".into(),
        kind: ProviderKind::Openai,
        base_url: "https://api.openai.com/v1".into(),
        ..local
    };
    assert_eq!(remote.capture_parallelism(), 3);
}
