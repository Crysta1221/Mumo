use super::*;

#[test]
fn exposes_identity() {
    assert!(!version().is_empty());
    assert_eq!(repository_url(), "https://github.com/Crysta1221/mumo");
}

#[test]
fn build_number_is_a_short_revision_when_present() {
    if let Some(number) = build_number() {
        assert_eq!(number.len(), 7);
        assert!(number.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }
}

#[test]
fn parses_release_tags() {
    assert_eq!(parse_release_tag("v1.2.3").unwrap(), Version::new(1, 2, 3));
    assert_eq!(parse_release_tag("1.2.3").unwrap(), Version::new(1, 2, 3));
    assert_eq!(
        parse_release_tag("v1.2.3-rc.1").unwrap(),
        Version::parse("1.2.3-rc.1").unwrap()
    );
    assert!(parse_release_tag("nightly").is_err());
}

#[test]
fn compares_by_semver_precedence() {
    let current = Version::parse("1.2.3").unwrap();
    assert!(is_update_available(
        &current,
        &Version::parse("1.3.0").unwrap()
    ));
    assert!(!is_update_available(
        &current,
        &Version::parse("1.2.3").unwrap()
    ));
    assert!(!is_update_available(
        &current,
        &Version::parse("1.2.2").unwrap()
    ));
    // A pre-release of the same version is lower precedence, not an update.
    assert!(!is_update_available(
        &current,
        &Version::parse("1.2.3-beta.1").unwrap()
    ));
    // Once running a pre-release, its final release counts as newer.
    let prerelease = Version::parse("1.2.3-beta.1").unwrap();
    assert!(is_update_available(
        &prerelease,
        &Version::parse("1.2.3").unwrap()
    ));
}
