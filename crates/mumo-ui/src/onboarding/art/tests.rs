use super::*;

#[test]
fn illustrations_are_cached() {
    use OnboardingArt::*;
    for art in [
        Welcome,
        Language,
        Appearance,
        Provider,
        Models,
        Snapshot,
        Confirm,
        Complete,
        Setup,
        RequiredFailure,
        OptionalFailure,
        AuthFailure,
        EmptyModels,
    ] {
        let image = art.image().0.unwrap();
        assert!(Arc::ptr_eq(&image, &art.image().0.unwrap()));
    }
}
