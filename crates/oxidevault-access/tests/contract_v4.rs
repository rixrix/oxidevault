//! What version 4 added to the contract: the build identifier on `authenticate`, the
//! `describe`, `doctor_probe`, `client_overview`, `scan_exact`, `worktree_offer` and
//! `git_credential` requests, the field set of `prepare_fill`, and the codes that state
//! how long to wait. Only the login and Git credential answers can carry a value, so
//! most of this file asserts an absence.
// @see docs/specs/300-local-access/spec.md [FR-3] [FR-4]
// @see docs/specs/300-local-access/design.md [DES-WIRE]

use std::collections::BTreeSet;
use std::io::{self, ErrorKind};

use oxidevault_access::protocol::{
    ActivityOutcome, ActivityRow, ApprovalRow, BindingState, ClientPause, Code, DescribedKey, FillFields, Incoming,
    KeyKind, ListedAlias, ListedEnvironment, MAX_BUILD, MAX_FRAME, MAX_GRANT_USES, MAX_OVERVIEW_ACTIVITY,
    MAX_OVERVIEW_APPROVALS, MAX_OVERVIEW_BYTES, MAX_OVERVIEW_PROJECTS, MAX_PURPOSE, MAX_RETRY_AFTER, MAX_SCAN_BYTES,
    MAX_SCAN_PATH_BYTES, MAX_SCAN_PATHS, MAX_WAITING, Masking, Operation, Outcome, PairingUse, ProjectState, Release,
    Reply, Request, RequestKind, ResultBody, Role, Secret, SkipReason, SkippedFile, VERSION, VaultState,
    WaitingRequest, read_incoming, read_reply, read_request, valid_build, valid_relative_path, valid_scan_paths,
    valid_scan_receipt, write_reply, write_request, write_unsupported_version,
};
use serde_json::{Value, json};

const MESSAGES: &str = include_str!("fixtures/protocol-v4.json");
const OLDER: &str = include_str!("fixtures/protocol-v3.json");

const PROJECT: &str = "/synthetic/project";
const MARKER: &str = "SYNTHETIC_TEST_FIELD";

fn framed(message: &Value) -> Vec<u8> {
    let payload = message.to_string().into_bytes();
    let mut bytes = (payload.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(&payload);
    bytes
}

fn body(frame: &[u8]) -> Value {
    serde_json::from_slice(&frame[4..]).expect("encoded JSON")
}

fn section(fixture: &str, name: &str) -> Vec<Value> {
    let all: Value = serde_json::from_str(fixture).expect("message fixture");
    let items = all[name].as_array().expect("fixture section").clone();
    assert!(!items.is_empty(), "{name} is empty");
    items
}

fn refused(message: &Value) -> bool {
    read_request(&mut &framed(message)[..]).is_err_and(|error| error.kind() == ErrorKind::InvalidData)
}

fn reply_refused(message: &Value) -> bool {
    read_reply(&mut &framed(message)[..]).is_err_and(|error| error.to_string() == "invalid local protocol message")
}

fn encoded(reply: &Reply) -> io::Result<Value> {
    let mut wire = Vec::new();
    write_reply(&mut wire, reply)?;
    Ok(body(&wire))
}

/// Encode, decode and encode again: the second encoding must equal the first.
fn round_trip(body: ResultBody) -> io::Result<(Value, Reply)> {
    let mut wire = Vec::new();
    write_reply(&mut wire, &Reply::success("r1", body)?)?;
    let decoded = read_reply(&mut &wire[..])?;
    let mut again = Vec::new();
    write_reply(&mut again, &decoded)?;
    assert_eq!(again, wire);
    Ok((self::body(&wire), decoded))
}

fn keys(value: &Value) -> Vec<String> {
    value
        .as_object()
        .expect("object")
        .keys()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
#[test]
fn version_3_and_version_4_refuse_each_other() -> io::Result<()> {
    assert_eq!(VERSION, 4);
    // A version 3 client meets a version 4 desktop. The desktop reads only the envelope,
    // so it holds both versions: the client's from the frame and its own.
    for message in section(OLDER, "requests") {
        assert_eq!(message["v"], 3);
        let id = message["id"].as_str().expect("id");
        let frame = framed(&message);
        assert!(matches!(
            read_incoming(&mut &frame[..])?,
            Incoming::UnsupportedVersion { id: seen, version: 3 } if seen == id
        ));
        assert!(refused(&message));
        // The refusal is written in the client's version, in the shape the frozen version
        // 3 contract reads as `unsupported_version`.
        let mut wire = Vec::new();
        write_unsupported_version(&mut wire, id, 3)?;
        assert_eq!(
            body(&wire),
            json!({"v": 3, "id": id, "ok": false, "code": "unsupported_version"})
        );
    }
    let frozen_refusal = section(OLDER, "replies")
        .into_iter()
        .find(|reply| reply["code"] == "unsupported_version")
        .expect("the version 3 contract freezes its refusal");
    let mut wire = Vec::new();
    write_unsupported_version(&mut wire, "r1", 3)?;
    assert_eq!(body(&wire), frozen_refusal);
    // No version 3 reply is read as a version 4 one.
    for message in section(OLDER, "replies") {
        assert!(reply_refused(&message), "{message}");
    }

    // A version 4 client meets a version 3 desktop. The frozen version 3 contract lists
    // version 4 frames among the ones it answers as another version.
    let later: Vec<Value> = section(OLDER, "other_versions")
        .into_iter()
        .filter(|message| message["v"] == 4)
        .collect();
    assert!(!later.is_empty());
    // The version 3 desktop answers in the client's version with no `supported`, and
    // this client reads it: the desktop is older, and the client names its own version.
    let older_desktop = json!({"v": 4, "id": "r1", "ok": false, "code": "unsupported_version"});
    let refusal = read_reply(&mut &framed(&older_desktop)[..])?;
    assert_eq!(refusal.id(), "r1");
    assert!(matches!(refusal.outcome(), Outcome::Failure(Code::UnsupportedVersion)));
    assert_eq!((refusal.supported(), refusal.retry_after_s()), (None, None));
    let mut wire = Vec::new();
    write_reply(&mut wire, &refusal)?;
    assert_eq!(body(&wire), older_desktop);

    // From version 4 on, both sides name both versions. A version 4 desktop tells a later
    // client its own version, and keeps the old shape for version 3 and older.
    for version in [5, 9, u32::MAX] {
        let mut wire = Vec::new();
        write_unsupported_version(&mut wire, "r1", version)?;
        assert_eq!(
            body(&wire),
            json!({"v": version, "id": "r1", "ok": false, "code": "unsupported_version", "supported": 4})
        );
    }
    for version in [0, 1, 2, 3] {
        let mut wire = Vec::new();
        write_unsupported_version(&mut wire, "r1", version)?;
        assert!(body(&wire).get("supported").is_none(), "{version}");
    }
    // A version 4 client reads a later desktop's version from its refusal, and the
    // refusal round-trips with it.
    let later_desktop = json!({"v": 4, "id": "r1", "ok": false, "code": "unsupported_version", "supported": 5});
    let refusal = read_reply(&mut &framed(&later_desktop)[..])?;
    assert_eq!(refusal.supported(), Some(5));
    assert!(matches!(refusal.outcome(), Outcome::Failure(Code::UnsupportedVersion)));
    let mut wire = Vec::new();
    write_reply(&mut wire, &refusal)?;
    assert_eq!(body(&wire), later_desktop);
    // `supported` names another version of at least 4, and only on this refusal.
    for (code, supported) in [
        ("unsupported_version", json!(4)),
        ("unsupported_version", json!(3)),
        ("unsupported_version", json!(null)),
        ("unsupported_version", json!("5")),
        ("busy", json!(5)),
        ("denied", json!(5)),
    ] {
        assert!(reply_refused(
            &json!({"v": 4, "id": "r1", "ok": false, "code": code, "supported": supported})
        ));
    }
    assert!(Reply::failure("r1", Code::UnsupportedVersion)?.supported().is_none());
    // Every version 4 request names version 4, and only a version 4 reader accepts it.
    for message in section(MESSAGES, "requests") {
        assert_eq!(message["v"], 4);
        let mut older = message.clone();
        older["v"] = json!(3);
        assert!(matches!(
            read_incoming(&mut &framed(&older)[..])?,
            Incoming::UnsupportedVersion { version: 3, .. }
        ));
    }
    Ok(())
}

#[test]
fn a_git_credential_answer_and_a_login_answer_never_read_as_each_other() -> io::Result<()> {
    // The Git credential answer sits under its own member.
    for (username, expected) in [
        (
            Some(MARKER),
            json!({"credential": {"username": MARKER, "password": MARKER}}),
        ),
        (None, json!({"credential": {"password": MARKER}})),
    ] {
        let (wire, decoded) = round_trip(credential(username, MARKER))?;
        assert_eq!(wire["result"], expected);
        let Outcome::Success(body) = decoded.into_outcome() else {
            panic!("expected an answer");
        };
        assert!(matches!(&body, ResultBody::Credential { username: seen, .. } if seen.is_some() == username.is_some()));
        // A fill step never accepts it.
        for fields in [FillFields::Both, FillFields::Username, FillFields::Password] {
            assert!(!fields.admits(&body));
        }
    }
    // A login-shaped answer is a login, never a credential, whatever it carries.
    for result in [
        json!({"username": MARKER, "password": MARKER}),
        json!({"password": MARKER}),
    ] {
        let message = json!({"v": 4, "id": "r1", "ok": true, "result": result});
        let reply = read_reply(&mut &framed(&message)[..])?;
        assert!(matches!(reply.outcome(), Outcome::Success(ResultBody::Login { .. })));
    }
    // The two shapes never mix, and a credential needs a password.
    for result in [
        json!({"credential": {"username": MARKER}}),
        json!({"credential": {}}),
        json!({"credential": {"password": MARKER}, "username": MARKER}),
        json!({"credential": {"password": MARKER}, "password": MARKER}),
        json!({"credential": {"password": MARKER, "host": "git.example.test"}}),
        json!({"credential": {"username": null, "password": MARKER}}),
        json!({"credential": MARKER}),
    ] {
        let message = json!({"v": 4, "id": "r1", "ok": true, "result": result});
        assert!(reply_refused(&message), "{message}");
        let error = read_reply(&mut &framed(&message)[..]).expect_err("refused");
        assert!(!format!("{error} {error:?}").contains(MARKER));
    }
    Ok(())
}

/// One request of each kind version 4 added or changed.
fn new_requests() -> Vec<Operation> {
    vec![
        Operation::Authenticate {
            role: Role::Terminal,
            bearer: oxidevault_access::protocol::Bearer::new("5b".repeat(32)).expect("synthetic bearer"),
            build: "0.2.6+synthetic.1".into(),
        },
        Operation::PrepareFill {
            tab_id: 1,
            document_id: "d1".into(),
            origin: "https://example.test".into(),
            action: "https://example.test/login".into(),
            nonce: "a1".into(),
            fields: FillFields::Username,
        },
        Operation::Describe {
            project: PROJECT.into(),
            environment: None,
        },
        Operation::Describe {
            project: PROJECT.into(),
            environment: Some("staging".into()),
        },
        Operation::DoctorProbe {
            project: None,
            environment: None,
        },
        Operation::DoctorProbe {
            project: Some(PROJECT.into()),
            environment: Some("staging".into()),
        },
        Operation::ClientOverview {},
        Operation::ScanExact {
            project: PROJECT.into(),
            environment: None,
            paths: vec![".env".into(), "config/app.toml".into()],
        },
        Operation::WorktreeOffer {
            folder: "/synthetic/project-feature".into(),
        },
        Operation::GitCredential {
            host: "git.example.test".into(),
            path: None,
        },
        Operation::GitCredential {
            host: "Git.Example.Test:8443".into(),
            path: Some("team/repo.git".into()),
        },
    ]
}

#[test]
fn every_new_request_round_trips() -> io::Result<()> {
    for operation in new_requests() {
        let request = Request::new("r1", operation)?;
        let mut wire = Vec::new();
        write_request(&mut wire, &request)?;
        let decoded = read_request(&mut &wire[..])?;
        assert!(!format!("{decoded:?}").contains("5b5b"));
        let mut again = Vec::new();
        write_request(&mut again, &decoded)?;
        assert_eq!(again, wire);
    }
    let encode = |operation: Operation| -> io::Result<Value> {
        let mut wire = Vec::new();
        write_request(&mut wire, &Request::new("r1", operation)?)?;
        Ok(body(&wire))
    };
    // An absent environment or path is left out, never written as null.
    assert_eq!(
        encode(Operation::Describe {
            project: PROJECT.into(),
            environment: None
        })?,
        json!({"v": 4, "id": "r1", "op": "describe", "project": PROJECT})
    );
    assert_eq!(
        encode(Operation::DoctorProbe {
            project: None,
            environment: None
        })?,
        json!({"v": 4, "id": "r1", "op": "doctor_probe"})
    );
    assert_eq!(
        encode(Operation::ClientOverview {})?,
        json!({"v": 4, "id": "r1", "op": "client_overview"})
    );
    assert_eq!(
        encode(Operation::GitCredential {
            host: "git.example.test".into(),
            path: None
        })?,
        json!({"v": 4, "id": "r1", "op": "git_credential", "host": "git.example.test"})
    );
    // Which role may ask: no value is needed to report pairing, so `doctor_probe` is
    // answerable before a session. Every other new request needs a terminal pair.
    for operation in new_requests() {
        let expected = match &operation {
            Operation::Authenticate { .. } | Operation::DoctorProbe { .. } => None,
            Operation::PrepareFill { .. } => Some(Role::Browser),
            _ => Some(Role::Terminal),
        };
        assert_eq!(operation.required_role(), expected, "{operation:?}");
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn frozen_version_4_messages_round_trip_and_rejections_stay_rejected() -> io::Result<()> {
    for message in section(MESSAGES, "requests") {
        let request = read_request(&mut &framed(&message)[..])?;
        let mut wire = Vec::new();
        write_request(&mut wire, &request)?;
        assert_eq!(body(&wire), message);
    }
    for message in section(MESSAGES, "replies") {
        let reply = read_reply(&mut &framed(&message)[..])?;
        assert_eq!(encoded(&reply)?, message);
        assert!(!format!("{reply:?}").contains(MARKER));
    }
    for message in section(MESSAGES, "rejected_requests") {
        let error = read_request(&mut &framed(&message)[..]).expect_err("rejected request");
        assert_eq!(error.to_string(), "invalid local protocol message", "{message}");
    }
    for message in section(MESSAGES, "rejected_replies") {
        assert!(reply_refused(&message), "{message}");
    }
    Ok(())
}

#[test]
fn authenticate_carries_a_build_both_ways() -> io::Result<()> {
    let synthetic = "5b".repeat(32);
    let base = json!({"v": 4, "id": "r1", "op": "authenticate", "role": "terminal", "bearer": synthetic});
    // The client's build is required. An older shape without it is refused, not defaulted.
    assert!(refused(&base));
    for (build, accepted) in [
        ("0.2.6", true),
        ("0.2.6+synthetic.1", true),
        ("a1b2c3d4_e5f6-dirty", true),
        (&"f".repeat(64), true),
        (&"a".repeat(MAX_BUILD), true),
        (&"a".repeat(MAX_BUILD + 1), false),
        ("", false),
        ("0.2.6 beta", false),
        ("0.2.6/../x", false),
        ("0.2.6\n", false),
        ("0.2.6\u{202e}", false),
        ("v\u{e9}", false),
    ] {
        assert_eq!(valid_build(build), accepted, "{build:?}");
        let mut message = base.clone();
        message["build"] = json!(build);
        assert_eq!(!refused(&message), accepted, "{build:?}");
    }
    // The desktop answers with its own.
    let (wire, decoded) = round_trip(ResultBody::Session {
        build: "0.2.6+synthetic.1".into(),
    })?;
    assert_eq!(wire["result"], json!({"build": "0.2.6+synthetic.1"}));
    assert!(matches!(
        decoded.into_outcome(),
        Outcome::Success(ResultBody::Session { build }) if build == "0.2.6+synthetic.1"
    ));
    assert!(Reply::success("r1", ResultBody::Session { build: String::new() }).is_err());
    // The empty acknowledgement keeps its shape for `launch_ack` and `fill_ack`.
    let (wire, _) = round_trip(ResultBody::Authenticated)?;
    assert_eq!(wire["result"], json!({}));
    Ok(())
}

fn login(username: Option<&str>, password: Option<&str>) -> ResultBody {
    ResultBody::Login {
        username: username.map(|text| Secret::new(text.into())),
        password: password.map(|text| Secret::new(text.into())),
    }
}

#[test]
fn a_fill_step_names_its_fields_and_the_answer_carries_only_those() -> io::Result<()> {
    let base = json!({"v": 4, "id": "r1", "op": "prepare_fill", "tab_id": 1, "document_id": "d1", "origin": "https://example.test", "action": "https://example.test/login", "nonce": "a1"});
    // An absent field set is refused: reading it as `both` would release a password to
    // a step that never showed a password field.
    assert!(refused(&base));
    for (name, fields) in [
        ("both", FillFields::Both),
        ("username", FillFields::Username),
        ("password", FillFields::Password),
    ] {
        let mut message = base.clone();
        message["fields"] = json!(name);
        let request = read_request(&mut &framed(&message)[..])?;
        assert!(matches!(request.operation(), Operation::PrepareFill { fields: seen, .. } if *seen == fields));
    }
    for name in ["all", "none", "Both", "user_name", ""] {
        let mut message = base.clone();
        message["fields"] = json!(name);
        assert!(refused(&message), "{name}");
    }

    let cases = [
        (
            FillFields::Both,
            Some(MARKER),
            Some(MARKER),
            json!({"username": MARKER, "password": MARKER}),
        ),
        (FillFields::Username, Some(MARKER), None, json!({"username": MARKER})),
        (FillFields::Password, None, Some(MARKER), json!({"password": MARKER})),
    ];
    for (fields, username, password, expected) in cases {
        let (wire, decoded) = round_trip(login(username, password))?;
        assert_eq!(wire["result"], expected);
        let Outcome::Success(body) = decoded.into_outcome() else {
            panic!("expected a login");
        };
        assert!(fields.admits(&body), "{fields:?}");
        assert!(!format!("{body:?}").contains(MARKER));
        // A requester refuses an answer that carries more or fewer fields than it asked for.
        for other in [FillFields::Both, FillFields::Username, FillFields::Password] {
            assert_eq!(other.admits(&body), other == fields);
        }
    }
    assert!(Reply::success("r1", login(None, None)).is_err());
    assert!(!FillFields::Both.admits(&ResultBody::Shown));
    Ok(())
}

fn credential(username: Option<&str>, password: &str) -> ResultBody {
    ResultBody::Credential {
        username: username.map(|text| Secret::new(text.into())),
        password: Secret::new(password.into()),
    }
}

#[test]
fn debug_output_of_a_value_answer_holds_no_value() -> io::Result<()> {
    const GIT: &str = "SYNTHETIC_GIT_PASSWORD";
    for body in [
        login(Some(MARKER), Some(GIT)),
        login(None, Some(GIT)),
        login(Some(MARKER), None),
        credential(Some(MARKER), GIT),
        credential(None, GIT),
    ] {
        let reply = Reply::success("r1", body)?;
        let debug = format!("{reply:?} {:?}", reply.outcome());
        assert!(!debug.contains(MARKER) && !debug.contains(GIT), "{debug}");
        let decoded = read_reply(&mut &framed(&encoded(&reply)?)[..])?;
        let debug = format!("{decoded:?}");
        assert!(!debug.contains(MARKER) && !debug.contains(GIT), "{debug}");
    }
    // A refused answer does not echo what it carried.
    let message = json!({"v": 4, "id": "r1", "ok": true, "result": {"password": GIT, "host": "git.example.test"}});
    let error = read_reply(&mut &framed(&message)[..]).expect_err("refused");
    assert!(!error.to_string().contains(GIT) && !format!("{error:?}").contains(GIT));
    Ok(())
}

fn key(name: &str, kind: KeyKind, alias: Option<&str>) -> DescribedKey {
    DescribedKey {
        name: name.into(),
        kind,
        alias: alias.map(Into::into),
        purpose: None,
        state: BindingState::Ready,
    }
}

fn listed(project: String) -> ListedEnvironment {
    ListedEnvironment {
        project,
        environment: None,
        state: ProjectState::Active,
        aliases: vec![ListedAlias {
            name: "api".into(),
            key: "API_TOKEN".into(),
            state: BindingState::Ready,
        }],
    }
}

fn skip(path: &str, reason: SkipReason) -> SkippedFile {
    SkippedFile {
        path: path.into(),
        reason,
    }
}

fn approval(seconds_left: u32, uses_left: u32) -> ApprovalRow {
    ApprovalRow {
        project: PROJECT.into(),
        environment: None,
        seconds_left,
        uses_left,
    }
}

fn activity(time: u64) -> ActivityRow {
    ActivityRow {
        kind: RequestKind::Launch,
        outcome: ActivityOutcome::Approved,
        time,
        project: Some(PROJECT.into()),
        environment: Some("staging".into()),
    }
}

fn waiting(kind: RequestKind) -> WaitingRequest {
    let launch = kind == RequestKind::Launch;
    WaitingRequest {
        kind,
        project: (kind != RequestKind::GitCredential).then(|| PROJECT.into()),
        environment: None,
        program: launch.then(|| "/synthetic/bin/tool".into()),
        argv: launch.then(|| vec!["serve".into(), "--port".into(), "0".into()]),
        seconds_left: 42,
    }
}

fn overview(
    vault: VaultState,
    waiting: Option<WaitingRequest>,
    approvals: Vec<ApprovalRow>,
    projects: Vec<ListedEnvironment>,
    recent: Vec<ActivityRow>,
) -> io::Result<Reply> {
    Reply::success(
        "r1",
        ResultBody::Overview {
            vault,
            paused: None,
            waiting,
            approvals,
            projects,
            recent,
            truncated: false,
        },
    )
}

/// One sample of each answer version 4 added that releases no value.
fn valueless_answers() -> Vec<ResultBody> {
    vec![
        ResultBody::Session { build: "0.2.6".into() },
        ResultBody::Described {
            keys: vec![
                DescribedKey {
                    purpose: Some("Token for the synthetic service".into()),
                    ..key("API_TOKEN", KeyKind::Vault, Some("api"))
                },
                key("LOG_LEVEL", KeyKind::Literal, None),
            ],
        },
        ResultBody::Probe {
            pairing_use: None,
            protocol: VERSION,
            build: "0.2.6".into(),
            paired: true,
            vault: Some(VaultState::Unlocked),
            project: Some(ProjectState::Active),
        },
        ResultBody::Overview {
            vault: VaultState::Unlocked,
            paused: Some(ClientPause {
                seconds_left: Some(120),
            }),
            waiting: Some(waiting(RequestKind::Launch)),
            approvals: vec![approval(840, 92)],
            projects: vec![listed(PROJECT.into())],
            recent: vec![activity(1_800_000_060), activity(1_800_000_000)],
            truncated: false,
        },
        ResultBody::Scanned {
            examined: 2,
            skipped: vec![skip("src/main.rs", SkipReason::Unreadable)],
            not_compared: true,
        },
        ResultBody::WorktreeOffer {
            source_project: PROJECT.into(),
            aliases: vec!["api".into(), "db".into()],
        },
        ResultBody::NoOffer,
    ]
}

#[test]
fn every_new_answer_round_trips_and_has_no_place_for_a_value() -> io::Result<()> {
    let mut shapes = BTreeSet::new();
    for body in valueless_answers() {
        let (wire, decoded) = round_trip(body)?;
        let Outcome::Success(decoded) = decoded.into_outcome() else {
            panic!("expected an answer");
        };
        shapes.insert(format!("{decoded:?}"));
        let result = &wire["result"];
        // Each answer has its own member set, so a reply read without its request still
        // has one meaning.
        let members = keys(result);
        for forbidden in ["env", "username", "password", "value", "secret", "bearer"] {
            assert!(!members.iter().any(|member| member == forbidden), "{decoded:?}");
        }
        // Any further member, at the top or in a row, fails the whole answer.
        for member in [
            "value", "values", "secret", "title", "entry", "field", "username", "password", "env", "program", "argv",
            "grant", "matches",
        ] {
            let mut message = json!({"v": 4, "id": "r1", "ok": true, "result": result.clone()});
            message["result"][member] = json!("EXAMPLE_MARKER");
            assert!(reply_refused(&message), "{decoded:?} accepted {member}");
            for list in ["keys", "approvals", "recent", "projects", "skipped"] {
                if result
                    .get(list)
                    .and_then(Value::as_array)
                    .is_some_and(|rows| !rows.is_empty())
                {
                    let mut message = json!({"v": 4, "id": "r1", "ok": true, "result": result.clone()});
                    message["result"][list][0][member] = json!("EXAMPLE_MARKER");
                    assert!(reply_refused(&message), "{decoded:?} {list} accepted {member}");
                }
            }
        }
    }
    assert_eq!(
        shapes.into_iter().collect::<Vec<_>>(),
        [
            "Described",
            "NoOffer",
            "Overview",
            "Probe",
            "Scanned",
            "Session",
            "WorktreeOffer"
        ]
    );

    // The exact member sets.
    let all: Vec<Value> = valueless_answers()
        .into_iter()
        .map(|body| round_trip(body).map(|(wire, _)| wire["result"].clone()))
        .collect::<io::Result<_>>()?;
    assert_eq!(keys(&all[1]), ["keys"]);
    assert_eq!(keys(&all[1]["keys"][0]), ["alias", "kind", "name", "purpose", "state"]);
    assert_eq!(keys(&all[1]["keys"][1]), ["kind", "name", "state"]);
    assert_eq!(keys(&all[2]), ["build", "paired", "project", "protocol", "vault"]);
    assert_eq!(
        keys(&all[3]),
        [
            "approvals",
            "paused",
            "projects",
            "recent",
            "truncated",
            "vault",
            "waiting"
        ]
    );
    assert_eq!(all[3]["paused"], json!({"seconds_left": 120}));
    // The waiting request keeps the program and arguments this client sent.
    assert_eq!(
        keys(&all[3]["waiting"]),
        ["argv", "kind", "program", "project", "seconds_left"]
    );
    // A timed approval and an activity row name no program, argument or approval.
    assert_eq!(keys(&all[3]["approvals"][0]), ["project", "seconds_left", "uses_left"]);
    assert_eq!(
        keys(&all[3]["recent"][0]),
        ["environment", "kind", "outcome", "project", "time"]
    );
    // The exact scan answer is the same whether or not a value matched.
    assert_eq!(keys(&all[4]), ["examined", "not_compared", "skipped"]);
    assert_eq!(
        all[4]["skipped"][0],
        json!({"path": "src/main.rs", "reason": "unreadable"})
    );
    assert_eq!(keys(&all[5]), ["aliases", "source_project"]);
    assert_eq!(all[6], json!({"no_offer": true}));
    Ok(())
}

#[test]
fn describe_keys_are_ordered_and_say_where_a_value_comes_from() -> io::Result<()> {
    let described = |keys: Vec<DescribedKey>| Reply::success("r1", ResultBody::Described { keys });
    described(vec![])?;
    described(
        (0..oxidevault_access::template::MAX_KEYS)
            .map(|n| key(&format!("KEY_{n:03}"), KeyKind::Literal, None))
            .collect(),
    )?;
    assert!(
        described(
            (0..=oxidevault_access::template::MAX_KEYS)
                .map(|n| key(&format!("KEY_{n:03}"), KeyKind::Literal, None))
                .collect()
        )
        .is_err()
    );
    // A literal names no alias and is always ready. A vault key names one.
    assert!(described(vec![key("A", KeyKind::Literal, Some("api"))]).is_err());
    assert!(described(vec![key("A", KeyKind::Vault, None)]).is_err());
    assert!(
        described(vec![DescribedKey {
            state: BindingState::Missing,
            ..key("A", KeyKind::Literal, None)
        }])
        .is_err()
    );
    described(vec![DescribedKey {
        state: BindingState::Missing,
        ..key("A", KeyKind::Vault, Some("api"))
    }])?;
    assert!(described(vec![key("B", KeyKind::Literal, None), key("A", KeyKind::Literal, None)]).is_err());
    assert!(described(vec![key("A", KeyKind::Literal, None), key("A", KeyKind::Literal, None)]).is_err());
    assert!(described(vec![key("A-B", KeyKind::Literal, None)]).is_err());
    assert!(described(vec![key("A", KeyKind::Vault, Some("bad alias"))]).is_err());
    // A purpose is one displayable line of bounded length.
    for (purpose, accepted) in [
        ("Token for the synthetic service".to_owned(), true),
        ("x".repeat(MAX_PURPOSE), true),
        ("x".repeat(MAX_PURPOSE + 1), false),
        (String::new(), false),
        ("first\nsecond".to_owned(), false),
        ("\u{202e}reversed".to_owned(), false),
    ] {
        let one = DescribedKey {
            purpose: Some(purpose.clone()),
            ..key("A", KeyKind::Vault, Some("api"))
        };
        assert_eq!(described(vec![one]).is_ok(), accepted, "{purpose:?}");
    }
    assert_eq!(
        serde_json::to_value([KeyKind::Literal, KeyKind::Vault]).expect("names"),
        json!(["literal", "vault"])
    );
    Ok(())
}

#[test]
fn the_doctor_probe_tells_an_unpaired_peer_nothing_about_the_vault() -> io::Result<()> {
    let probe = |protocol: u8, paired: bool, vault: Option<VaultState>, project: Option<ProjectState>| {
        Reply::success(
            "r1",
            ResultBody::Probe {
                pairing_use: None,
                protocol,
                build: "0.2.6".into(),
                paired,
                vault,
                project,
            },
        )
    };
    // To an unpaired peer: the protocol, the build and `paired: false`, nothing else.
    let (wire, _) = round_trip(ResultBody::Probe {
        pairing_use: None,
        protocol: VERSION,
        build: "0.2.6".into(),
        paired: false,
        vault: None,
        project: None,
    })?;
    assert_eq!(
        wire["result"],
        json!({"protocol": 4, "build": "0.2.6", "paired": false})
    );
    for vault in [VaultState::Unlocked, VaultState::Locked, VaultState::Closed] {
        assert!(probe(VERSION, false, Some(vault), None).is_err(), "{vault:?}");
        assert!(probe(VERSION, false, Some(vault), Some(ProjectState::Active)).is_err());
        // A pair always learns the vault state, and the project state when it named one.
        probe(VERSION, true, Some(vault), None)?;
        probe(VERSION, true, Some(vault), Some(ProjectState::Paused))?;
    }
    for project in [ProjectState::Active, ProjectState::Paused, ProjectState::Unreadable] {
        assert!(probe(VERSION, false, None, Some(project)).is_err());
        assert!(probe(VERSION, true, None, Some(project)).is_err());
    }
    assert!(probe(VERSION, true, None, None).is_err());
    assert!(probe(3, false, None, None).is_err());
    assert!(
        Reply::success(
            "r1",
            ResultBody::Probe {
                pairing_use: None,
                protocol: VERSION,
                build: String::new(),
                paired: false,
                vault: None,
                project: None
            }
        )
        .is_err()
    );
    assert_eq!(
        serde_json::to_value([VaultState::Unlocked, VaultState::Locked, VaultState::Closed]).expect("names"),
        json!(["unlocked", "locked", "closed"])
    );
    // The request may name a project and an environment, and nothing else.
    let ask = |project: Option<&str>, environment: Option<&str>| {
        Request::new(
            "r1",
            Operation::DoctorProbe {
                project: project.map(Into::into),
                environment: environment.map(Into::into),
            },
        )
    };
    ask(None, None)?;
    ask(Some(PROJECT), None)?;
    ask(Some(PROJECT), Some("staging"))?;
    assert!(ask(None, Some("staging")).is_err());
    assert!(ask(Some("relative"), None).is_err());
    assert!(ask(Some(PROJECT), Some("Staging")).is_err());
    for member in ["vault", "pair", "build", "bearer"] {
        assert!(refused(
            &json!({"v": 4, "id": "r1", "op": "doctor_probe", member: "EXAMPLE_MARKER"})
        ));
    }
    Ok(())
}

#[test]
fn the_overview_is_bounded_and_empty_while_no_vault_is_unlocked() -> io::Result<()> {
    assert_eq!(
        (MAX_OVERVIEW_PROJECTS, MAX_OVERVIEW_APPROVALS, MAX_OVERVIEW_ACTIVITY),
        (64, 8, 50)
    );
    let project = |n: usize| format!("/synthetic/p{n:03}");
    let unlocked = VaultState::Unlocked;
    // Counts.
    overview(
        unlocked,
        None,
        vec![approval(1, 1); MAX_OVERVIEW_APPROVALS],
        vec![],
        vec![],
    )?;
    assert!(
        overview(
            unlocked,
            None,
            vec![approval(1, 1); MAX_OVERVIEW_APPROVALS + 1],
            vec![],
            vec![]
        )
        .is_err()
    );
    overview(
        unlocked,
        None,
        vec![],
        (0..MAX_OVERVIEW_PROJECTS).map(|n| listed(project(n))).collect(),
        vec![],
    )?;
    assert!(
        overview(
            unlocked,
            None,
            vec![],
            (0..=MAX_OVERVIEW_PROJECTS).map(|n| listed(project(n))).collect(),
            vec![]
        )
        .is_err()
    );
    overview(unlocked, None, vec![], vec![], vec![activity(1); MAX_OVERVIEW_ACTIVITY])?;
    assert!(
        overview(
            unlocked,
            None,
            vec![],
            vec![],
            vec![activity(1); MAX_OVERVIEW_ACTIVITY + 1]
        )
        .is_err()
    );
    // Order: projects ascending as `list_projects` orders them, activity newest first.
    assert!(
        overview(
            unlocked,
            None,
            vec![],
            vec![listed(project(1)), listed(project(0))],
            vec![]
        )
        .is_err()
    );
    assert!(
        overview(
            unlocked,
            None,
            vec![],
            vec![listed(project(0)), listed(project(0))],
            vec![]
        )
        .is_err()
    );
    assert!(overview(unlocked, None, vec![], vec![], vec![activity(1), activity(2)]).is_err());
    overview(
        unlocked,
        None,
        vec![],
        vec![],
        vec![activity(2), activity(2), activity(1)],
    )?;
    // A timed approval's time and uses stay inside a grant's own limits.
    overview(unlocked, None, vec![approval(43_200, MAX_GRANT_USES)], vec![], vec![])?;
    overview(unlocked, None, vec![approval(0, 1)], vec![], vec![])?;
    assert!(overview(unlocked, None, vec![approval(43_201, 1)], vec![], vec![]).is_err());
    assert!(overview(unlocked, None, vec![approval(60, 0)], vec![], vec![]).is_err());
    assert!(overview(unlocked, None, vec![approval(60, MAX_GRANT_USES + 1)], vec![], vec![]).is_err());
    // The waiting request: a launch carries its program and arguments, nothing else does,
    // and a Git credential request names no folder.
    for kind in [
        RequestKind::Launch,
        RequestKind::WorkflowStatus,
        RequestKind::ScanExact,
        RequestKind::WorktreeOffer,
        RequestKind::GitCredential,
    ] {
        overview(unlocked, Some(waiting(kind)), vec![], vec![], vec![])?;
    }
    let mut launch = waiting(RequestKind::Launch);
    launch.argv = None;
    assert!(overview(unlocked, Some(launch), vec![], vec![], vec![]).is_err());
    let mut scan = waiting(RequestKind::ScanExact);
    scan.program = Some("/synthetic/bin/tool".into());
    assert!(overview(unlocked, Some(scan), vec![], vec![], vec![]).is_err());
    let mut git = waiting(RequestKind::GitCredential);
    git.project = Some(PROJECT.into());
    assert!(overview(unlocked, Some(git), vec![], vec![], vec![]).is_err());
    let mut late = waiting(RequestKind::ScanExact);
    late.seconds_left = MAX_WAITING + 1;
    assert!(overview(unlocked, Some(late), vec![], vec![], vec![]).is_err());
    let mut marked = waiting(RequestKind::Launch);
    marked.argv = Some(vec!["--name=\u{202e}value".into()]);
    assert!(overview(unlocked, Some(marked), vec![], vec![], vec![]).is_err());
    // While the vault is locked or closed the answer carries no request and no row.
    for vault in [VaultState::Locked, VaultState::Closed] {
        overview(vault, None, vec![], vec![], vec![])?;
        assert!(overview(vault, Some(waiting(RequestKind::GitCredential)), vec![], vec![], vec![]).is_err());
        assert!(overview(vault, None, vec![approval(60, 1)], vec![], vec![]).is_err());
        assert!(overview(vault, None, vec![], vec![listed(PROJECT.into())], vec![]).is_err());
        assert!(overview(vault, None, vec![], vec![], vec![activity(1)]).is_err());
    }
    // A list inside the count bounds but past the frame limit is not sent.
    let wide = |n: usize| listed(format!("/synthetic/{}/p{n:03}", "d".repeat(4000)));
    let oversized = overview(
        unlocked,
        None,
        vec![],
        (0..MAX_OVERVIEW_PROJECTS).map(wide).collect(),
        vec![],
    )?;
    let mut wire = Vec::new();
    assert!(write_reply(&mut wire, &oversized).is_err());
    assert!(wire.is_empty());
    // It takes nothing, so it cannot name another pair.
    for member in ["pair", "client", "project", "all"] {
        assert!(refused(
            &json!({"v": 4, "id": "r1", "op": "client_overview", member: "EXAMPLE_MARKER"})
        ));
    }
    Ok(())
}

#[test]
fn the_overview_constructor_always_fits_one_message() -> io::Result<()> {
    const { assert!(MAX_OVERVIEW_BYTES + 256 == MAX_FRAME) };
    // The longest request ID the protocol allows.
    let id = "i".repeat(128);
    let pad = |width: usize, n: usize| format!("/synthetic/{}/p{n:03}", "d".repeat(width));
    let row = |width: usize, n: usize| listed(pad(width, n));
    let late = |width: usize, n: usize| ActivityRow {
        project: Some(pad(width, n)),
        time: 1_800_000_000 + n as u64,
        ..activity(1)
    };
    let held = |width: usize, n: usize| ApprovalRow {
        project: pad(width, n),
        ..approval(60, 1)
    };
    let long_wait = |args: usize| WaitingRequest {
        argv: Some(vec!["a".repeat(8_000); args]),
        ..waiting(RequestKind::Launch)
    };
    for width in [0, 100, 1_000, 4_000] {
        for args in [0, 4, 9, 128] {
            for count in [1, 10, 70] {
                let body = ResultBody::overview(
                    VaultState::Unlocked,
                    Some(ClientPause { seconds_left: None }),
                    Some(long_wait(args)),
                    (0..count.min(12)).map(|n| held(width, n)).collect(),
                    (0..count).rev().map(|n| row(width, n)).collect(),
                    (0..count).map(|n| late(width, n)).collect(),
                );
                let reply = Reply::success(&id, body)?;
                let mut wire = Vec::new();
                write_reply(&mut wire, &reply)?;
                assert!(wire.len() - 4 <= MAX_FRAME, "{width} {args} {count}");
                let Outcome::Success(ResultBody::Overview {
                    waiting,
                    approvals,
                    projects,
                    recent,
                    truncated,
                    ..
                }) = read_reply(&mut &wire[..])?.into_outcome()
                else {
                    panic!("expected an overview");
                };
                // What was kept is the leading part of the sorted input.
                assert!(
                    projects
                        .iter()
                        .enumerate()
                        .all(|(n, kept)| kept.project == pad(width, n))
                );
                assert!(recent.windows(2).all(|pair| pair[0].time > pair[1].time));
                assert!(
                    recent
                        .first()
                        .is_none_or(|first| first.time == 1_800_000_000 + count as u64 - 1)
                );
                let whole = waiting.is_some()
                    && approvals.len() == count.min(12)
                    && projects.len() == count
                    && recent.len() == count;
                assert_eq!(truncated, !whole, "{width} {args} {count}");
            }
        }
    }
    // A small answer keeps everything, in order, and says it is whole.
    let ResultBody::Overview {
        projects,
        recent,
        truncated,
        ..
    } = ResultBody::overview(
        VaultState::Unlocked,
        None,
        None,
        vec![],
        vec![row(0, 1), row(0, 0)],
        vec![late(0, 0), late(0, 1)],
    )
    else {
        panic!("expected an overview");
    };
    assert!(!truncated);
    assert_eq!(projects[0].project, pad(0, 0));
    assert_eq!(recent[0].time, 1_800_000_001);
    // The count bounds cut too.
    let ResultBody::Overview {
        approvals,
        projects,
        recent,
        truncated,
        ..
    } = ResultBody::overview(
        VaultState::Unlocked,
        None,
        None,
        (0..MAX_OVERVIEW_APPROVALS + 1).map(|n| held(0, n)).collect(),
        (0..MAX_OVERVIEW_PROJECTS + 1).map(|n| row(0, n)).collect(),
        (0..MAX_OVERVIEW_ACTIVITY + 1).map(|n| late(0, n)).collect(),
    )
    else {
        panic!("expected an overview");
    };
    assert!(truncated);
    assert_eq!(
        (approvals.len(), projects.len(), recent.len()),
        (MAX_OVERVIEW_APPROVALS, MAX_OVERVIEW_PROJECTS, MAX_OVERVIEW_ACTIVITY)
    );
    // While no vault is unlocked it carries no row, whatever it was given.
    for vault in [VaultState::Locked, VaultState::Closed] {
        let body = ResultBody::overview(
            vault,
            Some(ClientPause { seconds_left: Some(30) }),
            Some(waiting(RequestKind::ScanExact)),
            vec![approval(60, 1)],
            vec![row(0, 0)],
            vec![late(0, 0)],
        );
        let (wire, _) = round_trip(body)?;
        assert_eq!(
            wire["result"],
            json!({"vault": vault, "paused": {"seconds_left": 30}, "approvals": [], "projects": [], "recent": [], "truncated": false})
        );
    }
    Ok(())
}

#[test]
fn a_pause_states_its_time_and_an_activity_row_its_outcome() -> io::Result<()> {
    let paused = |pause: Option<ClientPause>| {
        Reply::success(
            "r1",
            ResultBody::Overview {
                vault: VaultState::Unlocked,
                paused: pause,
                waiting: None,
                approvals: vec![],
                projects: vec![],
                recent: vec![],
                truncated: false,
            },
        )
    };
    paused(None)?;
    paused(Some(ClientPause { seconds_left: None }))?;
    paused(Some(ClientPause { seconds_left: Some(1) }))?;
    paused(Some(ClientPause {
        seconds_left: Some(MAX_RETRY_AFTER),
    }))?;
    assert!(paused(Some(ClientPause { seconds_left: Some(0) })).is_err());
    assert!(
        paused(Some(ClientPause {
            seconds_left: Some(MAX_RETRY_AFTER + 1)
        }))
        .is_err()
    );
    let (wire, _) = round_trip(ResultBody::overview(
        VaultState::Unlocked,
        None,
        None,
        vec![],
        vec![],
        vec![],
    ))?;
    assert!(wire["result"].get("paused").is_none());
    let outcomes = [
        ActivityOutcome::Approved,
        ActivityOutcome::Covered,
        ActivityOutcome::Denied,
        ActivityOutcome::Expired,
        ActivityOutcome::Cancelled,
        ActivityOutcome::Declined,
        ActivityOutcome::Limited,
    ];
    assert_eq!(
        serde_json::to_value(outcomes).expect("names"),
        json!([
            "approved",
            "covered",
            "denied",
            "expired",
            "cancelled",
            "declined",
            "limited"
        ])
    );
    for outcome in outcomes {
        let row = ActivityRow { outcome, ..activity(1) };
        let (wire, _) = round_trip(ResultBody::overview(
            VaultState::Unlocked,
            None,
            None,
            vec![],
            vec![],
            vec![row],
        ))?;
        assert_eq!(wire["result"]["recent"][0]["outcome"], json!(outcome));
    }
    // A row without an outcome, or with a program or an argument, is refused.
    let (wire, _) = round_trip(ResultBody::overview(
        VaultState::Unlocked,
        None,
        None,
        vec![approval(60, 1)],
        vec![],
        vec![activity(1)],
    ))?;
    for (list, member, value) in [
        ("recent", "outcome", None),
        ("recent", "program", Some(json!("/synthetic/bin/tool"))),
        ("recent", "argv", Some(json!(["serve"]))),
        ("approvals", "program", Some(json!("/synthetic/bin/tool"))),
        ("approvals", "argv", Some(json!(["serve"]))),
        ("approvals", "outcome", Some(json!("approved"))),
    ] {
        let mut message = json!({"v": 4, "id": "r1", "ok": true, "result": wire["result"].clone()});
        let target = message["result"][list][0].as_object_mut().expect("row");
        match value {
            Some(value) => target.insert(member.into(), value),
            None => target.remove(member),
        };
        assert!(reply_refused(&message), "{list} {member}");
    }
    Ok(())
}

#[test]
fn an_exact_scan_names_files_inside_the_project_and_never_a_match() -> io::Result<()> {
    assert_eq!(MAX_SCAN_PATHS, 512);
    assert_eq!(MAX_SCAN_BYTES, 16 * 1024 * 1024);
    let scan = |paths: Vec<String>| {
        Request::new(
            "r1",
            Operation::ScanExact {
                project: PROJECT.into(),
                environment: None,
                paths,
            },
        )
    };
    let numbered = |count: usize| (0..count).map(|n| format!("f{n:03}")).collect::<Vec<_>>();
    scan(numbered(1))?;
    scan(numbered(MAX_SCAN_PATHS))?;
    assert!(scan(numbered(MAX_SCAN_PATHS + 1)).is_err());
    assert!(scan(vec![]).is_err());
    for (path, accepted) in [
        (".env", true),
        ("config/app.toml", true),
        ("a b/c\u{e9}.txt", true),
        ("dir/.hidden", true),
        ("..env", true),
        ("/synthetic/project/.env", false),
        ("../.env", false),
        ("config/../../.env", false),
        ("config/..", false),
        ("./.env", false),
        ("config/./app.toml", false),
        ("config//app.toml", false),
        ("config/", false),
        ("", false),
        ("a\u{0}b", false),
        ("a\nb", false),
        ("\u{202e}txt.exe", false),
    ] {
        assert_eq!(valid_relative_path(path), accepted, "{path:?}");
        assert_eq!(scan(vec![path.into()]).is_ok(), accepted, "{path:?}");
    }
    assert!(scan(vec!["b".into(), "a".into()]).is_err());
    assert!(scan(vec!["a".into(), "a".into()]).is_err());

    // The answer: counts and skipped paths with a reason only.
    let skipped_as = |reason: SkipReason, paths: Vec<String>| -> Vec<SkippedFile> {
        paths.iter().map(|path| skip(path, reason)).collect()
    };
    let scanned = |examined: u32, paths: Vec<String>| {
        Reply::success(
            "r1",
            ResultBody::Scanned {
                examined,
                skipped: skipped_as(SkipReason::Binary, paths),
                not_compared: false,
            },
        )
    };
    scanned(512, vec![])?;
    scanned(0, numbered(MAX_SCAN_PATHS))?;
    scanned(511, vec!["a".into()])?;
    assert!(scanned(512, vec!["a".into()]).is_err());
    assert!(scanned(513, vec![]).is_err());
    assert!(scanned(u32::MAX, vec![]).is_err());
    assert!(scanned(0, vec!["../a".into()]).is_err());
    assert!(scanned(0, vec!["b".into(), "a".into()]).is_err());
    assert!(scanned(0, vec!["a".into(), "a".into()]).is_err());
    let reasons = [
        SkipReason::TooLarge,
        SkipReason::NotAFile,
        SkipReason::Unreadable,
        SkipReason::Binary,
    ];
    assert_eq!(
        serde_json::to_value(reasons).expect("names"),
        json!(["too_large", "not_a_file", "unreadable", "binary"])
    );
    // One path appears once, whatever its reasons.
    assert!(
        Reply::success(
            "r1",
            ResultBody::Scanned {
                examined: 0,
                skipped: vec![skip("a", SkipReason::Binary), skip("a", SkipReason::TooLarge)],
                not_compared: false,
            },
        )
        .is_err()
    );
    for reason in reasons {
        let (wire, _) = round_trip(ResultBody::Scanned {
            examined: 1,
            skipped: vec![skip("data/dump.sql", reason)],
            not_compared: false,
        })?;
        assert_eq!(keys(&wire["result"]["skipped"][0]), ["path", "reason"]);
    }
    Ok(())
}

#[test]
fn exact_scan_bounds_the_encoded_array_and_both_envelopes() -> io::Result<()> {
    assert_eq!(MAX_SCAN_PATH_BYTES, 32_768);
    let id = "r".repeat(128);
    let project = format!("/{}", "\"".repeat(4095));
    let environment = "e".repeat(32);
    for bytes in 32_767..=32_769 {
        let mut paths: Vec<_> = (0..512).map(|i| format!("{i:03}é\"{}", "x".repeat(54))).collect();
        paths[0].truncate(60 - (32_769 - bytes));
        assert_eq!(serde_json::to_vec(&paths)?.len(), bytes);
        let message = json!({"v": 4, "id": id, "op": "scan_exact",
            "project": project, "environment": environment, "paths": paths});
        assert_eq!(framed(&message).len(), 4 + bytes + 8423);
        let request = Request::new(
            &id,
            Operation::ScanExact {
                project: project.clone(),
                environment: Some(environment.clone()),
                paths: paths.clone(),
            },
        );
        let skipped: Vec<_> = paths.iter().map(|path| skip(path, SkipReason::Unreadable)).collect();
        if bytes > MAX_SCAN_PATH_BYTES {
            assert!(request.is_err());
            assert!(refused(&message));
            assert!(!valid_scan_receipt(&paths, 0, &skipped));
            let unchecked: Request = serde_json::from_value(message)?;
            let mut wire = Vec::new();
            assert!(write_request(&mut wire, &unchecked).is_err());
            assert!(wire.is_empty());
            continue;
        }
        let mut wire = Vec::new();
        write_request(&mut wire, &request?)?;
        assert_eq!(body(&wire), message);
        read_request(&mut &wire[..])?;
        assert!(valid_scan_receipt(&paths, 512, &[]));
        assert!(valid_scan_receipt(&paths, 0, &skipped));
        let reply = Reply::success(
            &id,
            ResultBody::Scanned {
                examined: 0,
                skipped,
                not_compared: false,
            },
        )?;
        wire.clear();
        write_reply(&mut wire, &reply)?;
        assert_eq!(wire.len(), 4 + bytes + 16_081);
        assert!(wire.len() <= MAX_FRAME + 4);
        read_reply(&mut &wire[..])?;
    }
    let too_many: Vec<_> = (0..513).map(|i| format!("{i:03}")).collect();
    assert!(!valid_scan_paths(&too_many));
    assert!(refused(
        &json!({"v": 4, "id": id, "op": "scan_exact", "project": PROJECT, "paths": too_many})
    ));
    Ok(())
}

#[test]
fn exact_scan_receipt_accounts_for_the_requested_set() {
    let paths = ["a", "b", "c"].map(String::from);
    let valid = |examined, names: &[&str]| {
        let skipped: Vec<_> = names.iter().map(|name| skip(name, SkipReason::Binary)).collect();
        valid_scan_receipt(&paths, examined, &skipped)
    };
    assert!(valid(1, &["a", "c"]));
    assert!(!valid(1, &["a", "d"]));
    assert!(!valid(1, &["a", "a"]));
    assert!(!valid(1, &["c", "a"]));
    assert!(!valid(0, &["a", "c"]));
    assert!(!valid(2, &["a", "c"]));
    assert!(!valid(u32::MAX, &["a"]));
    assert!(!valid_scan_receipt(&[], 0, &[]));
}

#[test]
fn a_worktree_offer_names_a_source_and_its_aliases() -> io::Result<()> {
    let offer = |source: &str, aliases: Vec<String>| {
        Reply::success(
            "r1",
            ResultBody::WorktreeOffer {
                source_project: source.into(),
                aliases,
            },
        )
    };
    let names = |count: usize| (0..count).map(|n| format!("alias_{n:03}")).collect::<Vec<_>>();
    offer(PROJECT, names(1))?;
    offer(PROJECT, names(128))?;
    assert!(offer(PROJECT, names(129)).is_err());
    assert!(offer(PROJECT, vec![]).is_err());
    assert!(offer("relative", names(1)).is_err());
    assert!(offer(PROJECT, vec!["b".into(), "a".into()]).is_err());
    assert!(offer(PROJECT, vec!["a".into(), "a".into()]).is_err());
    assert!(offer(PROJECT, vec!["bad alias".into()]).is_err());
    let (wire, decoded) = round_trip(ResultBody::NoOffer)?;
    assert_eq!(wire["result"], json!({"no_offer": true}));
    assert!(matches!(decoded.into_outcome(), Outcome::Success(ResultBody::NoOffer)));
    for folder in ["relative", "/synthetic/\u{202e}folder", ""] {
        assert!(Request::new("r1", Operation::WorktreeOffer { folder: folder.into() }).is_err());
    }
    Ok(())
}

#[test]
fn a_git_credential_request_names_a_host_and_no_operation() -> io::Result<()> {
    let ask = |host: &str, path: Option<&str>| {
        Request::new(
            "r1",
            Operation::GitCredential {
                host: host.into(),
                path: path.map(Into::into),
            },
        )
    };
    for (host, accepted) in [
        ("git.example.test", true),
        ("Git.Example.Test", true),
        ("localhost", true),
        ("git.example.test:443", true),
        ("git.example.test:65535", true),
        ("127.0.0.1:8443", true),
        ("[fd00::1]", true),
        ("[fd00::1]:8443", true),
        ("xn--bcher-kva.example", true),
        ("", false),
        ("git example.test", false),
        ("-git.example.test", false),
        ("git-.example.test", false),
        ("git..example.test", false),
        (".example.test", false),
        ("git.example.test.", false),
        ("git.example.test/team", false),
        ("user@git.example.test", false),
        ("user:pass@git.example.test", false),
        ("git.example.test:0", false),
        ("git.example.test:65536", false),
        ("git.example.test:", false),
        ("git.example.test:+443", false),
        ("git.example.test:443:443", false),
        ("[fd00::1", false),
        ("[fd00::1]x", false),
        ("[]", false),
        ("[fd00::g]", false),
        ("[1::2::3]", false),
        ("git.example.test:0443", false),
        ("b\u{fc}cher.example", false),
        ("https://git.example.test", false),
    ] {
        assert_eq!(ask(host, None).is_ok(), accepted, "{host:?}");
    }
    let long_label = format!("{}.example", "a".repeat(64));
    assert!(ask(&long_label, None).is_err());
    let long_name = vec!["a".repeat(63); 5].join(".");
    assert!(long_name.len() > 253);
    assert!(ask(&long_name, None).is_err());
    for (path, accepted) in [
        ("team/repo.git", true),
        ("repo", true),
        ("", false),
        ("team/\u{7}repo.git", false),
        ("team/\u{202e}repo.git", false),
    ] {
        assert_eq!(ask("git.example.test", Some(path)).is_ok(), accepted, "{path:?}");
    }
    assert!(ask("git.example.test", Some(&"a".repeat(4097))).is_err());
    // The requester never sends an operation, a protocol or a credential.
    for member in ["operation", "action", "protocol", "username", "password", "url"] {
        assert!(refused(
            &json!({"v": 4, "id": "r1", "op": "git_credential", "host": "git.example.test", member: "EXAMPLE_MARKER"})
        ));
    }
    Ok(())
}

#[test]
fn waiting_codes_carry_the_seconds_to_wait() -> io::Result<()> {
    assert_eq!(MAX_RETRY_AFTER, 86_400);
    for (code, name) in [
        (Code::Declined, "declined"),
        (Code::ClientLimited, "client_limited"),
        (Code::CoolingDown, "cooling_down"),
    ] {
        assert!(code.needs_retry_after());
        let reply = Reply::retry("r1", code, 30)?;
        let wire = encoded(&reply)?;
        assert_eq!(
            wire,
            json!({"v": 4, "id": "r1", "ok": false, "code": name, "retry_after_s": 30})
        );
        let decoded = read_reply(&mut &framed(&wire)[..])?;
        assert_eq!(decoded.retry_after_s(), Some(30));
        assert!(matches!(decoded.outcome(), Outcome::Failure(seen) if *seen == code));
        // Never without the wait, and never with one out of range.
        assert!(Reply::failure("r1", code).is_err());
        Reply::retry("r1", code, 1)?;
        Reply::retry("r1", code, MAX_RETRY_AFTER)?;
        assert!(Reply::retry("r1", code, 0).is_err());
        assert!(Reply::retry("r1", code, MAX_RETRY_AFTER + 1).is_err());
        assert!(reply_refused(&json!({"v": 4, "id": "r1", "ok": false, "code": name})));
    }
    // The provider's limit keeps its own name and meaning, and states no wait.
    for code in [
        Code::RateLimited,
        Code::Busy,
        Code::Denied,
        Code::Expired,
        Code::UnsupportedVersion,
    ] {
        assert!(!code.needs_retry_after());
        assert!(Reply::retry("r1", code, 30).is_err());
        let reply = Reply::failure("r1", code)?;
        assert_eq!(reply.retry_after_s(), None);
        assert!(encoded(&reply)?.get("retry_after_s").is_none());
    }
    let name = serde_json::to_value(Code::RateLimited).expect("name");
    assert_eq!(name, "rate_limited");
    assert!(reply_refused(
        &json!({"v": 4, "id": "r1", "ok": false, "code": "rate_limited", "retry_after_s": 30})
    ));
    assert!(reply_refused(
        &json!({"v": 4, "id": "r1", "ok": true, "result": {}, "retry_after_s": 30})
    ));
    Ok(())
}

#[test]
fn a_grant_can_end_because_an_entry_it_covers_changed() {
    use oxidevault_access::history::{GrantEndReason, GrantRecord};
    let record = GrantRecord::GrantEnded {
        grant: "grant-1".into(),
        reason: GrantEndReason::EntryChanged,
    };
    let stored = serde_json::to_value(&record).expect("stored record");
    assert_eq!(
        stored,
        json!({"kind": "grant_ended", "grant": "grant-1", "reason": "entry_changed"})
    );
    assert_eq!(
        serde_json::from_value::<GrantRecord>(stored).expect("read back"),
        record
    );
    assert_eq!(GrantEndReason::EntryChanged.as_str(), "entry_changed");
    assert_eq!(GrantEndReason::EntryChanged.to_string(), "entry_changed");
    assert_eq!(GrantEndReason::ALL.last(), Some(&GrantEndReason::EntryChanged));
    // An edit ends a grant that keeps working after a lock, like every reason but a lock
    // and an idle suspension.
    assert!(!GrantEndReason::EntryChanged.spares_held_grant());
    // A reason this build does not know is still refused, never read as another one.
    for reason in ["entry_moved", "Entry_changed", "entry-changed"] {
        assert!(
            serde_json::from_value::<GrantRecord>(json!({"kind": "grant_ended", "grant": "grant-1", "reason": reason}))
                .is_err()
        );
    }
}

fn launch(masking: Masking) -> Operation {
    Operation::Launch {
        project: PROJECT.into(),
        environment: None,
        executable: "/synthetic/bin/tool".into(),
        argv: vec![],
        masking,
    }
}

fn request_wire(operation: Operation) -> io::Result<Value> {
    let mut wire = Vec::new();
    write_request(&mut wire, &Request::new("r1", operation)?)?;
    Ok(body(&wire))
}

#[test]
fn a_launch_states_its_masking_and_an_absent_level_means_off() -> io::Result<()> {
    for (level, name) in [
        (Masking::Terminal, "terminal"),
        (Masking::Stdout, "stdout"),
        (Masking::Stderr, "stderr"),
        (Masking::Captured, "captured"),
        (Masking::Full, "full"),
    ] {
        let wire = request_wire(launch(level))?;
        assert_eq!(wire["masking"], name);
        let read = read_request(&mut &framed(&wire)[..])?;
        assert!(matches!(read.operation(), Operation::Launch { masking, .. } if *masking == level));
    }
    // The frame of a client that masks nothing is the one older clients of this version send.
    let mut wire = request_wire(launch(Masking::Off))?;
    assert!(wire.get("masking").is_none());
    for stated in [None, Some("off")] {
        if let Some(stated) = stated {
            wire["masking"] = json!(stated);
        }
        let read = read_request(&mut &framed(&wire)[..])?;
        assert!(matches!(
            read.operation(),
            Operation::Launch {
                masking: Masking::Off,
                ..
            }
        ));
    }
    for wrong in [json!(null), json!("none"), json!("Full"), json!(true), json!(["full"])] {
        wire["masking"] = wrong;
        assert!(refused(&wire), "{wire}");
    }
    Ok(())
}

#[test]
fn a_level_covers_only_requests_that_protect_at_least_as_well() {
    use Masking::{Captured, Full, Off, Stderr, Stdout, Terminal};
    let covered: [(Masking, &[Masking]); 6] = [
        (Off, &[Off, Terminal, Stdout, Stderr, Captured, Full]),
        (Terminal, &[Terminal, Stdout, Stderr, Captured, Full]),
        (Stdout, &[Stdout, Captured, Full]),
        (Stderr, &[Stderr, Captured, Full]),
        (Captured, &[Captured, Full]),
        (Full, &[Full]),
    ];
    for (approved, allowed) in covered {
        for asked in Masking::ALL {
            assert_eq!(
                approved.covers(asked),
                allowed.contains(&asked),
                "{approved:?} {asked:?}"
            );
        }
    }
}

#[test]
fn a_pairing_request_may_state_a_use() -> io::Result<()> {
    let begin = |pairing_use| Operation::PairBegin {
        role: Role::Terminal,
        label: None,
        pairing_use,
    };
    assert!(request_wire(begin(None))?.get("pairing_use").is_none());
    for (pairing_use, name) in [(PairingUse::Person, "person"), (PairingUse::Agent, "agent")] {
        let mut wire = request_wire(begin(Some(pairing_use)))?;
        assert_eq!(wire["pairing_use"], name);
        let read = read_request(&mut &framed(&wire)[..])?;
        assert!(
            matches!(read.operation(), Operation::PairBegin { pairing_use: Some(seen), .. } if *seen == pairing_use)
        );
        for wrong in [json!(null), json!("robot"), json!("Agent"), json!(1)] {
            wire["pairing_use"] = wrong;
            assert!(refused(&wire), "{wire}");
        }
    }
    Ok(())
}

#[test]
fn a_launch_answer_names_an_agents_pairing_and_nothing_for_a_person() -> io::Result<()> {
    let granted = Release::Granted {
        expires_at: 1_800_000_000,
        used: 8,
        use_limit: 100,
    };
    for release in [Release::Approved, granted] {
        for pairing_use in [PairingUse::Person, PairingUse::Agent] {
            let (mut wire, decoded) = round_trip(ResultBody::Released {
                env: [("SAMPLE".to_owned(), Secret::new(MARKER.into()))].into(),
                release,
                pairing_use,
            })?;
            assert!(!format!("{decoded:?}").contains(MARKER));
            let agent = pairing_use == PairingUse::Agent;
            assert_eq!(wire["result"].get("pairing_use"), agent.then_some(&json!("agent")));
            assert!(matches!(
                decoded.into_outcome(),
                Outcome::Success(ResultBody::Released { release: seen, pairing_use: used, .. })
                    if seen == release && used == pairing_use
            ));
            // One form for a person, so the absent member has one meaning.
            for wrong in [json!("person"), json!(null), json!("robot")] {
                wire["result"]["pairing_use"] = wrong;
                assert!(reply_refused(&wire));
            }
        }
    }
    Ok(())
}

#[test]
fn the_doctor_probe_states_the_use_only_to_a_pair() -> io::Result<()> {
    let probe = |paired: bool, pairing_use| ResultBody::Probe {
        protocol: VERSION,
        build: "0.2.6".into(),
        paired,
        pairing_use,
        vault: paired.then_some(VaultState::Locked),
        project: None,
    };
    for (pairing_use, name) in [(PairingUse::Person, "person"), (PairingUse::Agent, "agent")] {
        let (wire, _) = round_trip(probe(true, Some(pairing_use)))?;
        assert_eq!(wire["result"]["pairing_use"], name);
        assert!(Reply::success("r1", probe(false, Some(pairing_use))).is_err());
        assert!(reply_refused(&json!({"v": 4, "id": "r1", "ok": true,
            "result": {"protocol": 4, "build": "0.2.6", "paired": false, "pairing_use": name}})));
    }
    let (wire, _) = round_trip(probe(true, None))?;
    assert!(wire["result"].get("pairing_use").is_none());
    Ok(())
}
