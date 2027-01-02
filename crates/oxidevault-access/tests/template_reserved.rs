//! The shared template parser refuses every reserved key, whatever its ASCII case, and
//! names only the line and the key.
// @see docs/specs/310-project-bindings/spec.md [FR-1]
// @see docs/specs/310-project-bindings/design.md [DES-OVR]

use oxidevault_access::template::{Template, TemplateError, forbidden_key};

const KEYS: &str = include_str!("fixtures/reserved-keys.json");
/// A literal no diagnostic may repeat.
const LITERAL: &str = "synthetic-literal-4471";

fn list(name: &str) -> Vec<String> {
    let fixture: serde_json::Value = serde_json::from_str(KEYS).expect("fixture parses");
    let keys: Vec<String> = fixture[name]
        .as_array()
        .unwrap_or_else(|| panic!("fixture list {name}"))
        .iter()
        .map(|key| key.as_str().expect("key text").to_owned())
        .collect();
    assert!(!keys.is_empty(), "{name}");
    keys
}

/// Both forms of a declaration: a literal and a reference to a vault alias.
fn declarations(key: &str) -> [String; 2] {
    [format!("{key}={LITERAL}"), format!("{key}={{{{synthetic_alias}}}}")]
}

fn assert_refused(key: &str) {
    assert!(forbidden_key(key), "{key}");
    for declaration in declarations(key) {
        // Two valid lines come first, so the reported line is the reserved one.
        let source = format!("# synthetic\nKEPT=1\n{declaration}\nLATER=2\n");
        let error = Template::parse(&source).expect_err(key);
        assert!(
            matches!(&error, TemplateError::Key { line: 3, key: named, .. } if named == key),
            "{key}: {error}"
        );
        let text = error.to_string();
        assert_eq!(text, format!("line 3, key {key}: reserved environment key"));
        assert!(!text.contains(LITERAL) && !text.contains("synthetic_alias"));
        // The byte reader used by the terminal client and the desktop applies the same rule.
        assert!(matches!(
            Template::read(source.as_bytes()),
            Err(TemplateError::Key { line: 3, .. })
        ));
    }
}

fn assert_allowed(key: &str) {
    assert!(!forbidden_key(key), "{key}");
    for declaration in declarations(key) {
        let template = Template::parse(&declaration).unwrap_or_else(|error| panic!("{key}: {error}"));
        assert!(template.entries().contains_key(key));
    }
}

// @see docs/specs/310-project-bindings/spec.md [FR-1]
// @see docs/specs/310-project-bindings/design.md [DES-OVR]
#[test]
fn every_reserved_key_and_prefixed_key_is_refused_with_its_line_and_name() {
    let reserved = list("reserved");
    // The documented names, so a fixture edit cannot drop one unnoticed.
    for name in [
        "PATH",
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "NODE_OPTIONS",
        "BASH_ENV",
        "ENV",
        "PYTHONPATH",
        "PYTHONSTARTUP",
        "GIT_SSH_COMMAND",
    ] {
        assert!(reserved.iter().any(|key| key == name), "{name} is in the fixture");
    }
    for key in reserved.iter().chain(&list("reserved_prefix")) {
        assert_refused(key);
    }
}

#[test]
fn a_case_variant_of_a_reserved_key_is_refused_on_every_platform() {
    for key in list("case_variants") {
        assert_refused(&key);
    }
}

#[test]
fn keys_the_platform_itself_reads_are_reserved_only_there() {
    for key in list("windows_only") {
        if cfg!(windows) {
            assert_refused(&key);
        } else {
            assert_allowed(&key);
        }
    }
}

#[test]
fn a_key_that_only_resembles_a_reserved_one_stays_allowed() {
    for key in list("allowed") {
        assert_allowed(&key);
    }
}

#[test]
fn a_reserved_key_is_refused_wherever_it_stands_in_the_template() {
    let last = format!("A=1\nB={{{{synthetic_alias}}}}\nDYLD_INSERT_LIBRARIES={LITERAL}");
    assert!(matches!(
        Template::parse(&last),
        Err(TemplateError::Key { line: 3, .. })
    ));
    let first = format!("node_options={LITERAL}\nA=1\n");
    assert!(matches!(
        Template::parse(&first),
        Err(TemplateError::Key { line: 1, .. })
    ));
}
