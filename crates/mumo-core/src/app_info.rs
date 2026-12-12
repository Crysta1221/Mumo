//! App identity for the About page: version, build number, and repository URL.
//!
//! The build number is the short git revision emitted by this crate's build
//! script (`MUMO_BUILD_NUMBER`); it is absent when no git checkout or CI
//! revision was available at compile time.

use semver::Version;

pub const REPOSITORY: &str = "Crysta1221/mumo";

/// The app version, shared across the workspace.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Short git revision identifying the build, or `None` outside a revisioned build.
pub fn build_number() -> Option<&'static str> {
    option_env!("MUMO_BUILD_NUMBER")
}

pub fn repository_url() -> String {
    format!("https://github.com/{REPOSITORY}")
}

/// Parses a release tag such as `v1.2.3` or `1.2.3-beta.1` into a version.
pub fn parse_release_tag(tag: &str) -> Result<Version, String> {
    tag.strip_prefix('v')
        .unwrap_or(tag)
        .parse()
        .map_err(|_| "リリースのバージョンを読み取れませんでした。".to_string())
}

/// True when `latest` is strictly newer than `current` by semver precedence,
/// so a pre-release of the same version never counts as an update.
pub fn is_update_available(current: &Version, latest: &Version) -> bool {
    current.cmp_precedence(latest).is_lt()
}

#[cfg(test)]
mod tests {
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
}
