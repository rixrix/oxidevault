//! The frozen shape of the `status --json` document. `fixtures/status.schema.json` is
//! the contract and `fixtures/status-documents.json` holds one document for each state
//! the command can end in.
// @see docs/specs/300-local-access/spec.md [FR-4]
// @see docs/specs/300-local-access/design.md [DES-STATUS]

use std::collections::BTreeSet;

use oxidevault_access::protocol::{BindingState, Code};
use oxidevault_access::status::{AliasState, StatusDocument, StatusError};
use serde_json::{Value, json};

const SCHEMA: &str = include_str!("fixtures/status.schema.json");
const DOCUMENTS: &str = include_str!("fixtures/status-documents.json");

/// The subset of JSON Schema the fixture uses. An unknown keyword fails the test, so the
/// fixture cannot state a rule that nothing checks.
fn conforms(value: &Value, schema: &Value, root: &Value) -> bool {
    let schema = schema.as_object().expect("schema object");
    schema.iter().all(|(keyword, rule)| match keyword.as_str() {
        "$schema" | "title" | "description" | "$defs" => true,
        // Checked together with `properties`.
        "additionalProperties" => rule == &json!(false),
        "$ref" => {
            let name = rule
                .as_str()
                .and_then(|path| path.strip_prefix("#/$defs/"))
                .expect("local reference");
            conforms(value, &root["$defs"][name], root)
        }
        "type" => {
            let named = |name: &Value| match name.as_str().expect("type name") {
                "object" => value.is_object(),
                "array" => value.is_array(),
                "string" => value.is_string(),
                "boolean" => value.is_boolean(),
                "null" => value.is_null(),
                other => panic!("unsupported type {other}"),
            };
            rule.as_array()
                .map_or_else(|| named(rule), |names| names.iter().any(named))
        }
        "enum" => rule.as_array().expect("enum list").contains(value),
        "required" => rule
            .as_array()
            .expect("required list")
            .iter()
            .all(|key| value.get(key.as_str().expect("key")).is_some()),
        "properties" => value.as_object().is_none_or(|object| {
            let known = rule.as_object().expect("properties");
            object.iter().all(|(key, member)| match known.get(key) {
                Some(shape) => conforms(member, shape, root),
                None => schema.get("additionalProperties") != Some(&json!(false)),
            })
        }),
        "items" => value
            .as_array()
            .is_none_or(|items| items.iter().all(|item| conforms(item, rule, root))),
        "maxItems" => value
            .as_array()
            .is_none_or(|items| items.len() as u64 <= rule.as_u64().expect("count")),
        "minLength" => value
            .as_str()
            .is_none_or(|text| text.chars().count() as u64 >= rule.as_u64().expect("length")),
        "maxLength" => value
            .as_str()
            .is_none_or(|text| text.chars().count() as u64 <= rule.as_u64().expect("length")),
        other => panic!("unsupported schema keyword {other}"),
    })
}

fn fixtures() -> (Value, Value) {
    (
        serde_json::from_str(SCHEMA).expect("schema fixture"),
        serde_json::from_str(DOCUMENTS).expect("document fixture"),
    )
}

// @see docs/specs/300-local-access/spec.md [FR-4]
// @see docs/specs/300-local-access/design.md [DES-STATUS]
#[test]
fn every_terminal_state_has_a_document_that_matches_the_schema() {
    let (schema, documents) = fixtures();
    let mut states = BTreeSet::new();
    let mut listed_all = false;
    for case in documents["documents"].as_array().expect("documents") {
        let state = case["state"].as_str().expect("state");
        let document = &case["document"];
        assert!(
            conforms(document, &schema, &schema),
            "{state} does not match the schema"
        );
        let typed: StatusDocument = serde_json::from_value(document.clone()).expect("typed document");
        assert!(typed.consistent(), "{state} contradicts itself");
        assert_eq!(typed.error.map_or("ready", StatusError::as_str), state);
        assert_eq!(typed.ready, state == "ready");
        assert_eq!(&serde_json::to_value(&typed).expect("written"), document, "{state}");
        listed_all |= typed.environments.is_some();
        states.insert(state.to_owned());
    }
    let mut expected: BTreeSet<String> = StatusError::ALL.iter().map(|error| error.as_str().to_owned()).collect();
    expected.insert("ready".to_owned());
    assert_eq!(states, expected);
    assert!(listed_all, "no document for status --all");
}

#[test]
fn the_schema_names_exactly_the_typed_states() {
    let (schema, _) = fixtures();
    let mut errors = vec![Value::Null];
    errors.extend(StatusError::ALL.iter().map(|error| json!(error.as_str())));
    assert_eq!(schema["properties"]["error"]["enum"], Value::Array(errors));
    for error in StatusError::ALL {
        assert_eq!(serde_json::to_value(error).expect("name"), error.as_str());
    }
    for name in ["project", "error", "next_step"] {
        assert!(
            schema["required"].as_array().expect("required").contains(&json!(name)),
            "{name} is optional"
        );
    }
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["$defs"]["alias"]["additionalProperties"], false);
    assert_eq!(
        schema["$defs"]["alias"]["properties"]["state"]["enum"],
        json!(["ready", "missing", "unchecked"])
    );
    assert_eq!(AliasState::from(BindingState::Ready), AliasState::Ready);
    assert_eq!(AliasState::from(BindingState::Missing), AliasState::Missing);
}

#[test]
fn a_document_outside_the_shape_is_refused_by_the_schema_and_the_type() {
    let (schema, documents) = fixtures();
    let rejected = documents["rejected"].as_array().expect("rejected");
    assert!(rejected.len() >= 10);
    for case in rejected {
        let why = case["why"].as_str().expect("reason");
        assert!(
            !conforms(&case["document"], &schema, &schema),
            "the schema accepts {why}"
        );
        let error = serde_json::from_value::<StatusDocument>(case["document"].clone()).expect_err(why);
        assert!(!error.to_string().contains("EXAMPLE_MARKER"), "{why}");
    }
}

#[test]
fn members_are_written_in_the_documented_order() {
    let (_, documents) = fixtures();
    let typed: StatusDocument =
        serde_json::from_value(documents["documents"][0]["document"].clone()).expect("typed document");
    let line = serde_json::to_string(&typed).expect("one line");
    let mut last = 0;
    for name in [
        "desktop",
        "access",
        "vault",
        "pair",
        "project",
        "environment",
        "aliases",
        "ready",
        "error",
        "next_step",
    ] {
        let at = line.find(&format!("\"{name}\":")).expect("member");
        assert!(at >= last, "{name} is out of order");
        last = at;
    }
    assert!(!line.contains('\n'));
    assert!(line.contains("\"environment\":null") && line.contains("\"error\":null"));
    assert!(!line.contains("environments"));
    // The indented form is the same document.
    let indented = serde_json::to_string_pretty(&typed).expect("indented");
    assert_eq!(
        serde_json::from_str::<StatusDocument>(&indented).expect("parsed"),
        typed
    );
}

#[test]
fn a_document_that_contradicts_itself_is_noticed() {
    let (_, documents) = fixtures();
    let ready: StatusDocument =
        serde_json::from_value(documents["documents"][0]["document"].clone()).expect("typed document");
    assert!(ready.consistent());
    let mut wrong = ready.clone();
    wrong.error = Some(StatusError::Locked);
    assert!(!wrong.consistent());
    let mut wrong = ready.clone();
    wrong.aliases[0].state = AliasState::Missing;
    assert!(!wrong.consistent());
    let mut wrong = ready.clone();
    wrong.vault = oxidevault_access::status::Vault::Locked;
    assert!(!wrong.consistent());
    let mut wrong = ready;
    wrong.ready = false;
    assert!(!wrong.consistent());
}

#[test]
fn a_desktop_answer_maps_to_one_state() {
    for (code, error) in [
        (Code::Unpaired, StatusError::Unpaired),
        (Code::Disabled, StatusError::Disabled),
        (Code::Suspended, StatusError::Suspended),
        (Code::Locked, StatusError::Locked),
        (Code::Busy, StatusError::Busy),
        (Code::MissingBinding, StatusError::MissingBinding),
        (Code::InvalidTemplate, StatusError::InvalidTemplate),
        (Code::UnsupportedVersion, StatusError::UnsupportedVersion),
        (Code::Unavailable, StatusError::DesktopUnavailable),
        (Code::Denied, StatusError::TransportError),
        (Code::WrongCapability, StatusError::TransportError),
        (Code::ResultTooLarge, StatusError::TransportError),
    ] {
        assert_eq!(StatusError::from(code), error);
    }
}
