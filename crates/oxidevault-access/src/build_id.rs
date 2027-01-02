//! The build identifier that the desktop, the CLI and the full-screen view report, and how
//! two of them compare.
//!
//! It detects a stale or shadowed helper. It is not tamper protection, because a replaced
//! program can report any identifier.
// @see docs/specs/300-local-access/spec.md [FR-3] [FR-4] [NFR-1]
// @see docs/specs/300-local-access/design.md [DES-WIRE]

/// What a build without a valid identifier reports, such as a plain `cargo build`.
const DEVELOPMENT: &str = "dev";

/// Longest identifier after the plus sign, in bytes.
const MAX_IDENTIFIER: usize = 64;

/// How two builds relate. [`Self::Unknown`] is not a fault: nothing shows that either side
/// is stale.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Comparison {
    Same,
    Differs,
    /// The two cannot be compared.
    Unknown,
}

/// This build: the package version, a plus sign and the identifier of the bundle script,
/// for example `0.7.0+20261222.101500`. Without a valid identifier it ends in `+dev`.
#[must_use]
pub fn current() -> String {
    compose(env!("CARGO_PKG_VERSION"), option_env!("OV_BUILD_ID"))
}

fn compose(version: &str, identifier: Option<&str>) -> String {
    let identifier = identifier.filter(|text| valid_identifier(text)).unwrap_or(DEVELOPMENT);
    format!("{version}+{identifier}")
}

/// Whether the text can identify a build: 1 to 64 ASCII letters, digits, dots, hyphens or
/// underscores, and not `dev`. `scripts/mac-bundle.rs` applies the same rule before it builds.
fn valid_identifier(text: &str) -> bool {
    text != DEVELOPMENT
        && (1..=MAX_IDENTIFIER).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
}

/// Whether the text is a package version: three numbers and, after a hyphen, the parts of a
/// prerelease. A number has no leading zero, as Cargo requires.
fn valid_version(text: &str) -> bool {
    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    let bare = |part: &str| part.len() == 1 || !part.starts_with('0');
    let number = |part: &str| !part.is_empty() && digits(part) && bare(part);
    let label = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            && (!digits(part) || bare(part))
    };
    let (core, prerelease) = text
        .split_once('-')
        .map_or((text, None), |(core, rest)| (core, Some(rest)));
    core.split('.').count() == 3
        && core.split('.').all(number)
        && prerelease.is_none_or(|rest| rest.split('.').all(label))
}

/// The version and the identifier of one side. `None` when the text does not start with a
/// version, as with the text of the browser extension.
fn parts(text: &str) -> Option<(&str, Option<&str>)> {
    let (version, identifier) = text
        .split_once('+')
        .map_or((text, None), |(version, rest)| (version, Some(rest)));
    valid_version(version).then_some((version, identifier.filter(|text| valid_identifier(text))))
}

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
/// Compare two reported builds. The first rule that applies decides, so another version
/// differs even when one side is a development build.
#[must_use]
pub fn compare(one: &str, other: &str) -> Comparison {
    let (Some((version, build)), Some((other_version, other_build))) = (parts(one), parts(other)) else {
        return Comparison::Unknown;
    };
    if version != other_version {
        return Comparison::Differs;
    }
    match (build, other_build) {
        (Some(build), Some(other_build)) if build == other_build => Comparison::Same,
        (Some(_), Some(_)) => Comparison::Differs,
        _ => Comparison::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rules_apply_in_order() {
        for (one, other, expected) in [
            // Nothing sent, or not a version.
            ("", "0.7.0+a1", Comparison::Unknown),
            ("extension-0.7.0", "0.7.0+a1", Comparison::Unknown),
            ("0.7+a1", "0.7.0+a1", Comparison::Unknown),
            ("0.7.0-+a1", "0.7.0+a1", Comparison::Unknown),
            ("0.7.0-", "0.7.0+a1", Comparison::Unknown),
            ("0.7.0-rc..1+a1", "0.7.0+a1", Comparison::Unknown),
            ("0.7.0-rc_1+a1", "0.7.0+a1", Comparison::Unknown),
            ("0.7.0-01+a1", "0.7.0+a1", Comparison::Unknown),
            ("0.07.0+a1", "0.7.0+a1", Comparison::Unknown),
            // A prerelease is a version of its own.
            ("0.7.0-rc.1+a1", "0.7.0+a1", Comparison::Differs),
            ("0.7.0-rc.1+a1", "0.7.0-rc.1+a1", Comparison::Same),
            ("0.7.0-0a.x-y+a1", "0.7.0-0a.x-y+a2", Comparison::Differs),
            // Another version, also with a development build or a bare version.
            ("0.7.0+a1", "0.7.1+a1", Comparison::Differs),
            ("0.7.0+dev", "0.7.1+a1", Comparison::Differs),
            ("0.6.0", "0.7.0+dev", Comparison::Differs),
            // One side has no identifier.
            ("0.7.0+dev", "0.7.0+a1", Comparison::Unknown),
            ("0.7.0+dev", "0.7.0+dev", Comparison::Unknown),
            ("0.7.0", "0.7.0+a1", Comparison::Unknown),
            ("0.7.0", "0.7.0", Comparison::Unknown),
            // Both identifiers are known.
            ("0.7.0+a1", "0.7.0+a1", Comparison::Same),
            ("0.7.0+0.7.0", "0.7.0+0.7.0", Comparison::Same),
            ("0.7.0+a1", "0.7.0+a2", Comparison::Differs),
        ] {
            assert_eq!(compare(one, other), expected, "{one:?} {other:?}");
            assert_eq!(compare(other, one), expected, "{other:?} {one:?}");
        }
    }

    #[test]
    fn an_invalid_identifier_falls_back_to_dev() {
        let longest = "a".repeat(MAX_IDENTIFIER);
        for good in ["20261222.101500", "0.7.0", "50046494995", "a_b-c", &longest] {
            assert_eq!(compose("0.7.0", Some(good)), format!("0.7.0+{good}"));
        }
        let long = "a".repeat(MAX_IDENTIFIER + 1);
        for bad in ["", "dev", "a+b", "a b", "a/b", "é", &long] {
            assert_eq!(compose("0.7.0", Some(bad)), "0.7.0+dev", "{bad:?}");
        }
        assert_eq!(compose("0.7.0", None), "0.7.0+dev");
    }

    #[test]
    fn this_build_is_accepted_by_the_protocol() {
        assert!(crate::protocol::valid_build(&current()));
        assert!(parts(&current()).is_some());
    }
}
