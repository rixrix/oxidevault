//! Frozen messages of the current protocol version, environment names and administrative
//! history shapes. The fixture files are the contract: a change to one is a protocol or
//! store change. `contract_v3.rs` and `contract_v4.rs` cover what versions 3 and 4 added.
// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
// @see docs/specs/310-project-bindings/spec.md [FR-1]
// @see docs/specs/310-project-bindings/design.md [DES-OVR]

use std::collections::BTreeSet;
use std::io::{self, ErrorKind};

use oxidevault_access::history::{AdminKind, AdminRecord, BindingTarget, PairTarget};
use oxidevault_access::protocol::{
    Code, Incoming, Operation, Outcome, Reply, Request, ResultBody, Role, VERSION, read_incoming, read_reply,
    read_request, write_reply, write_request, write_unsupported_version,
};
use oxidevault_access::template::{FILE_NAME, file_name, valid_environment};
use serde_json::{Value, json};

const MESSAGES: &str = include_str!("fixtures/protocol-v4.json");
const NAMES: &str = include_str!("fixtures/environment-names.json");

fn framed(message: &Value) -> Vec<u8> {
    let payload = message.to_string().into_bytes();
    let mut bytes = (payload.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(&payload);
    bytes
}

fn section(name: &str) -> Vec<Value> {
    let all: Value = serde_json::from_str(MESSAGES).expect("message fixture");
    let items = all[name].as_array().expect("fixture section").clone();
    assert!(!items.is_empty(), "{name} is empty");
    items
}

fn body(frame: &[u8]) -> Value {
    serde_json::from_slice(&frame[4..]).expect("encoded JSON")
}

#[test]
fn environment_names_follow_one_rule() {
    let names: Value = serde_json::from_str(NAMES).expect("name fixture");
    for name in names["valid"].as_array().expect("valid names") {
        let name = name.as_str().expect("name");
        assert!(valid_environment(name), "{name:?} should be accepted");
        assert_eq!(file_name(Some(name)), Some(format!(".env.oxidevault.{name}")));
    }
    let mut kinds = BTreeSet::new();
    for case in names["invalid"].as_array().expect("invalid names") {
        let name = case["name"].as_str().expect("name");
        let kind = case["kind"].as_str().expect("kind");
        assert!(!valid_environment(name), "{name:?} ({kind}) should be refused");
        assert_eq!(file_name(Some(name)), None, "{name:?} ({kind}) must not name a file");
        kinds.insert(kind);
    }
    for kind in [
        "empty",
        "too long",
        "uppercase",
        "leading hyphen",
        "leading underscore",
        "illegal character",
        "dot",
        "whitespace",
        "non-ASCII",
        "escapes the folder",
    ] {
        assert!(kinds.contains(kind), "no fixture for {kind}");
    }
    assert_eq!(FILE_NAME, ".env.oxidevault");
    assert_eq!(file_name(None).as_deref(), Some(FILE_NAME));
}

#[test]
fn requests_refuse_every_invalid_environment_name() -> io::Result<()> {
    let project = std::env::current_dir()?.to_string_lossy().into_owned();
    let program = std::env::current_exe()?.to_string_lossy().into_owned();
    let names: Value = serde_json::from_str(NAMES).expect("name fixture");
    let build = |name: &str| {
        let environment = Some(name.to_owned());
        [
            Operation::CheckBindings {
                project: project.clone(),
                environment: environment.clone(),
            },
            Operation::ShowProject {
                project: project.clone(),
                environment: environment.clone(),
            },
            Operation::Launch {
                masking: oxidevault_access::protocol::Masking::Off,
                project: project.clone(),
                environment,
                executable: program.clone(),
                argv: vec![],
            },
        ]
    };
    for name in names["valid"].as_array().expect("valid names") {
        for operation in build(name.as_str().expect("name")) {
            Request::new("r1", operation)?;
        }
    }
    for case in names["invalid"].as_array().expect("invalid names") {
        let name = case["name"].as_str().expect("name");
        for operation in build(name) {
            assert!(Request::new("r1", operation).is_err(), "{name:?} was sent");
        }
        // The same name arriving from a peer is refused before a handler sees it.
        let wire = json!({"v": VERSION, "id": "r1", "op": "check_bindings", "project": project, "environment": name});
        assert_eq!(
            read_request(&mut &framed(&wire)[..]).expect_err("refused").kind(),
            ErrorKind::InvalidData
        );
    }
    Ok(())
}

// The fixture paths are absolute only on Unix.
#[cfg(unix)]
#[test]
fn frozen_messages_round_trip_unchanged() -> io::Result<()> {
    for message in section("requests") {
        assert_eq!(message["v"], VERSION);
        let request = read_request(&mut &framed(&message)[..])?;
        let mut wire = Vec::new();
        write_request(&mut wire, &request)?;
        assert_eq!(body(&wire), message);
        assert!(!format!("{request:?}").contains("5b5b"));
    }
    for message in section("replies") {
        let reply = read_reply(&mut &framed(&message)[..])?;
        let mut wire = Vec::new();
        write_reply(&mut wire, &reply)?;
        assert_eq!(body(&wire), message);
        assert!(!format!("{reply:?}").contains("SYNTHETIC_TEST_FIELD"));
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn frozen_rejections_stay_rejected() {
    for message in section("rejected_requests") {
        let error = read_request(&mut &framed(&message)[..]).expect_err("rejected request");
        assert_eq!(error.to_string(), "invalid local protocol message", "{message}");
    }
    for message in section("rejected_replies") {
        let error = read_reply(&mut &framed(&message)[..]).expect_err("rejected reply");
        assert_eq!(error.to_string(), "invalid local protocol message", "{message}");
    }
}

#[test]
fn environment_is_omitted_when_absent_and_never_null() -> io::Result<()> {
    let project = std::env::current_dir()?.to_string_lossy().into_owned();
    let mut wire = Vec::new();
    let absent = Operation::ShowProject {
        project: project.clone(),
        environment: None,
    };
    write_request(&mut wire, &Request::new("r1", absent)?)?;
    assert_eq!(
        body(&wire),
        json!({"v": 4, "id": "r1", "op": "show_project", "project": project})
    );
    let decoded = read_request(&mut &wire[..])?;
    assert!(matches!(
        decoded.operation(),
        Operation::ShowProject { environment: None, .. }
    ));

    let mut wire = Vec::new();
    let named = Operation::ShowProject {
        project: project.clone(),
        environment: Some("staging".into()),
    };
    write_request(&mut wire, &Request::new("r2", named)?)?;
    assert_eq!(
        body(&wire),
        json!({"v": 4, "id": "r2", "op": "show_project", "project": project, "environment": "staging"})
    );
    let decoded = read_request(&mut &wire[..])?;
    assert!(matches!(decoded.operation(), Operation::ShowProject { environment: Some(name), .. } if name == "staging"));

    let mut wire = Vec::new();
    write_reply(&mut wire, &Reply::success("r1", ResultBody::Shown)?)?;
    assert_eq!(&wire[4..], br#"{"v":4,"id":"r1","ok":true,"result":{"shown":true}}"#);
    assert!(matches!(
        read_reply(&mut &wire[..])?.into_outcome(),
        Outcome::Success(ResultBody::Shown)
    ));
    Ok(())
}

#[test]
fn another_version_is_named_and_refused_without_decoding_the_body() -> io::Result<()> {
    for message in section("other_versions") {
        let id = message["id"].as_str().expect("id");
        let version = u32::try_from(message["v"].as_u64().expect("version")).expect("small version");
        let frame = framed(&message);
        assert!(
            matches!(read_incoming(&mut &frame[..])?, Incoming::UnsupportedVersion { id: seen, version: v } if seen == id && v == version)
        );
        // Callers that cannot answer still refuse it.
        assert_eq!(
            read_request(&mut &frame[..]).expect_err("refused").kind(),
            ErrorKind::InvalidData
        );
        let mut wire = Vec::new();
        write_unsupported_version(&mut wire, id, version)?;
        // From version 4 on, a refusal also names the answering side's own version.
        let mut expected = json!({"v": version, "id": id, "ok": false, "code": "unsupported_version"});
        if version >= 4 {
            expected["supported"] = json!(VERSION);
        }
        assert_eq!(body(&wire), expected);
    }
    // A current client reads the refusal a later broker sends it, which names that
    // broker's version, and the one an older broker sends, which does not.
    for (refusal, supported) in [
        (
            json!({"v": VERSION, "id": "r1", "ok": false, "code": "unsupported_version", "supported": 5}),
            Some(5),
        ),
        (
            json!({"v": VERSION, "id": "r1", "ok": false, "code": "unsupported_version"}),
            None,
        ),
    ] {
        let reply = read_reply(&mut &framed(&refusal)[..])?;
        assert_eq!(reply.supported(), supported);
        assert!(matches!(
            reply.into_outcome(),
            Outcome::Failure(Code::UnsupportedVersion)
        ));
    }
    // No usable ID means no reply can be correlated.
    for message in [
        json!({"v": 1, "id": "bad id", "op": "pair_begin", "role": "terminal"}),
        json!({"v": 1, "op": "pair_begin", "role": "terminal"}),
        json!({"v": "1", "id": "r", "op": "pair_begin", "role": "terminal"}),
        json!({"id": "r", "op": "pair_begin", "role": "terminal"}),
    ] {
        assert_eq!(
            read_incoming(&mut &framed(&message)[..]).expect_err("refused").kind(),
            ErrorKind::InvalidData
        );
    }
    assert!(write_unsupported_version(&mut Vec::new(), "bad id", 1).is_err());
    assert!(matches!(
        read_incoming(&mut &framed(&json!({"v": 4, "id": "r", "op": "pair_begin", "role": "terminal"}))[..])?,
        Incoming::Request(_)
    ));
    Ok(())
}

fn samples() -> [(AdminRecord, Value); 10] {
    let pair = PairTarget {
        pair: "pair-1".into(),
        role: Role::Terminal,
    };
    let default = BindingTarget {
        binding: "binding-1".into(),
        project: "/synthetic/project".into(),
        environment: None,
        alias: "api".into(),
    };
    let staging = BindingTarget {
        environment: Some("staging".into()),
        ..default.clone()
    };
    [
        (AdminRecord::Enable {}, json!({"kind": "enable"})),
        (AdminRecord::Disable {}, json!({"kind": "disable"})),
        (
            AdminRecord::Pair(pair.clone()),
            json!({"kind": "pair", "pair": "pair-1", "role": "terminal"}),
        ),
        (
            AdminRecord::Revoke(pair.clone()),
            json!({"kind": "revoke", "pair": "pair-1", "role": "terminal"}),
        ),
        (
            AdminRecord::ClientPaused(pair.clone()),
            json!({"kind": "client_paused", "pair": "pair-1", "role": "terminal"}),
        ),
        (
            AdminRecord::ClientResumed(pair),
            json!({"kind": "client_resumed", "pair": "pair-1", "role": "terminal"}),
        ),
        (
            AdminRecord::Bind(default.clone()),
            json!({"kind": "bind", "binding": "binding-1", "project": "/synthetic/project", "alias": "api"}),
        ),
        (
            AdminRecord::Bind(staging.clone()),
            json!({"kind": "bind", "binding": "binding-1", "project": "/synthetic/project", "environment": "staging", "alias": "api"}),
        ),
        (
            AdminRecord::Unbind(default),
            json!({"kind": "unbind", "binding": "binding-1", "project": "/synthetic/project", "alias": "api"}),
        ),
        (
            AdminRecord::Unbind(staging),
            json!({"kind": "unbind", "binding": "binding-1", "project": "/synthetic/project", "environment": "staging", "alias": "api"}),
        ),
    ]
}

#[test]
fn administrative_records_hold_only_their_allowed_fields() {
    let mut kinds = BTreeSet::new();
    for (record, expected) in samples() {
        let kind = record.kind();
        kinds.insert(kind);
        let stored = serde_json::to_value(&record).expect("stored record");
        assert_eq!(stored, expected);
        assert_eq!(stored["kind"], kind.as_str());
        assert_eq!(serde_json::to_value(kind).expect("kind name"), kind.as_str());
        assert_eq!(kind.to_string(), kind.as_str());
        for key in stored.as_object().expect("flat object").keys() {
            assert!(kind.allowed_fields().contains(&key.as_str()), "{kind}: {key}");
        }
        assert_eq!(
            serde_json::from_value::<AdminRecord>(stored).expect("read back"),
            record
        );
    }
    assert_eq!(kinds.into_iter().collect::<Vec<_>>(), AdminKind::ALL);
    assert_eq!(
        AdminKind::ALL.map(AdminKind::as_str),
        [
            "enable",
            "disable",
            "pair",
            "revoke",
            "bind",
            "unbind",
            "client_paused",
            "client_resumed"
        ]
    );
}

#[test]
fn no_administrative_kind_accepts_a_value_title_or_argument() {
    const FORBIDDEN: [&str; 12] = [
        "value",
        "secret",
        "title",
        "entry",
        "field",
        "label",
        "argv",
        "arguments",
        "executable",
        "bearer",
        "code",
        "digest",
    ];
    for kind in AdminKind::ALL {
        for key in FORBIDDEN {
            assert!(!kind.allowed_fields().contains(&key), "{kind} allows {key}");
        }
    }
    for (_, expected) in samples() {
        for key in FORBIDDEN {
            let mut stored = expected.clone();
            stored[key] = json!("EXAMPLE_MARKER");
            let error = serde_json::from_value::<AdminRecord>(stored).expect_err("unknown field");
            assert!(!error.to_string().contains("EXAMPLE_MARKER"));
        }
    }
    for stored in [
        json!({"kind": "enable", "pair": "pair-1", "role": "terminal"}),
        json!({"kind": "pair", "pair": "pair-1"}),
        json!({"kind": "bind", "binding": "binding-1", "project": "/synthetic/project"}),
        json!({"kind": "rebind", "binding": "binding-1"}),
        json!({"pair": "pair-1", "role": "terminal"}),
    ] {
        assert!(serde_json::from_value::<AdminRecord>(stored).is_err());
    }
}
