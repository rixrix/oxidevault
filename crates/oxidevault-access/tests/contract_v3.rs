//! What version 3 added to the contract: the release basis of a `launch` answer,
//! `list_projects` and its bounds, client labels, and history records for grants.
//! A grant is held by the desktop alone, so most of this file asserts an absence.
//! Version 4 kept all of it. The request vocabulary below is the current one, and
//! `contract_v4.rs` covers what version 4 added.
// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]

use std::collections::BTreeSet;
use std::io::{self, ErrorKind};

use oxidevault_access::history::{
    GRANT_LIFETIMES, GrantCreated, GrantEndReason, GrantKind, GrantRecord, MAX_ACTIVE_GRANTS, MAX_GRANT_LIFETIME,
    MIN_GRANT_LIFETIME, grant_use_limit, valid_grant_lifetime,
};
use oxidevault_access::protocol::{
    Bearer, BindingState, FillFields, FillOutcome, Incoming, ListedAlias, ListedEnvironment, MAX_FRAME, MAX_GRANT_USES,
    MAX_LIST_BYTES, MAX_LISTED_ALIASES, MAX_LISTED_ENVIRONMENTS, MAX_LISTED_NAME, Operation, Outcome, ProjectState,
    Receipt, Release, Reply, Request, ResultBody, Role, Secret, VERSION, read_incoming, read_reply, read_request,
    write_reply, write_request, write_unsupported_version,
};
use oxidevault_access::template::{MAX_CLIENT_LABEL, MAX_ENVIRONMENT, valid_client_label, valid_environment};
use serde_json::{Value, json};

const MESSAGES: &str = include_str!("fixtures/protocol-v4.json");
const OLDER: &str = include_str!("fixtures/protocol-v2.json");
const LABELS: &str = include_str!("fixtures/client-labels.json");
const NAMES: &str = include_str!("fixtures/environment-names.json");

const PROJECT: &str = "/synthetic/project";
const TOOL: &str = "/synthetic/bin/tool";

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

fn encoded(reply: &Reply) -> io::Result<Value> {
    let mut wire = Vec::new();
    write_reply(&mut wire, reply)?;
    Ok(body(&wire))
}

#[test]
fn the_version_rose_and_an_older_client_is_told_so() -> io::Result<()> {
    const { assert!(VERSION > 2) };
    // Every request version 2 froze is answered as another version.
    for message in section(OLDER, "requests") {
        assert_eq!(message["v"], 2);
        let id = message["id"].as_str().expect("id");
        let frame = framed(&message);
        assert!(matches!(
            read_incoming(&mut &frame[..])?,
            Incoming::UnsupportedVersion { id: seen, version: 2 } if seen == id
        ));
        assert!(refused(&message));
        let mut wire = Vec::new();
        write_unsupported_version(&mut wire, id, 2)?;
        assert_eq!(
            body(&wire),
            json!({"v": 2, "id": id, "ok": false, "code": "unsupported_version"})
        );
    }
    // A version 2 reply is not read as a current one.
    for message in section(OLDER, "replies") {
        assert!(read_reply(&mut &framed(&message)[..]).is_err());
    }
    Ok(())
}

fn released(release: Release) -> io::Result<Reply> {
    Reply::success(
        "r8",
        ResultBody::Released {
            pairing_use: oxidevault_access::protocol::PairingUse::Person,
            env: [("SAMPLE".to_owned(), Secret::new("SYNTHETIC_TEST_FIELD".into()))].into(),
            release,
        },
    )
}

#[test]
fn a_launch_answer_tells_approved_from_granted() -> io::Result<()> {
    let approved = encoded(&released(Release::Approved)?)?;
    assert_eq!(
        approved["result"],
        json!({"env": {"SAMPLE": "SYNTHETIC_TEST_FIELD"}, "release": "approved"})
    );
    let granted = Release::Granted {
        expires_at: 1_800_000_000,
        used: 8,
        use_limit: 100,
    };
    let reply = released(granted)?;
    assert!(!format!("{reply:?}").contains("SYNTHETIC"));
    let wire = encoded(&reply)?;
    assert_eq!(
        wire["result"],
        json!({"env": {"SAMPLE": "SYNTHETIC_TEST_FIELD"}, "release": "granted", "expires_at": 1_800_000_000u64, "use": 8, "use_limit": 100})
    );
    // The whole answer: an expiry time and a use number, and no member that names the grant.
    let members: BTreeSet<&str> = wire["result"]
        .as_object()
        .expect("result")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        members,
        BTreeSet::from(["env", "release", "expires_at", "use", "use_limit"])
    );
    let Outcome::Success(ResultBody::Released { release, .. }) = read_reply(&mut &framed(&wire)[..])?.into_outcome()
    else {
        panic!("expected a release");
    };
    assert_eq!(release, granted);

    // A basis is required, and its facts must agree with each other.
    for release in [
        Release::Granted {
            expires_at: 0,
            used: 1,
            use_limit: 100,
        },
        Release::Granted {
            expires_at: 1_800_000_000,
            used: 0,
            use_limit: 100,
        },
        Release::Granted {
            expires_at: 1_800_000_000,
            used: 101,
            use_limit: 100,
        },
        Release::Granted {
            expires_at: 1_800_000_000,
            used: 1,
            use_limit: MAX_GRANT_USES + 1,
        },
    ] {
        assert!(released(release).is_err(), "{release:?}");
    }
    released(Release::Granted {
        expires_at: 1_800_000_000,
        used: MAX_GRANT_USES,
        use_limit: MAX_GRANT_USES,
    })?;
    // No other answer carries a basis or a grant fact.
    for message in section(MESSAGES, "replies") {
        let result = &message["result"];
        let has_basis = result.get("release").is_some();
        assert_eq!(has_basis, result.get("env").is_some(), "{}", message["id"]);
        for fact in ["expires_at", "use", "use_limit"] {
            assert_eq!(result.get(fact).is_some(), result["release"] == "granted");
        }
    }
    Ok(())
}

/// One request of every kind. The match has no wildcard, so a new request cannot be
/// added without being listed here and checked below.
fn every_request() -> io::Result<Vec<Operation>> {
    let all = vec![
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Terminal,
            label: Some("editor-2".into()),
        },
        Operation::PairConfirm { code: "123456".into() },
        Operation::Authenticate {
            role: Role::Terminal,
            bearer: Bearer::new("5b".repeat(32))?,
            build: "0.2.6".into(),
        },
        Operation::CheckBindings {
            project: PROJECT.into(),
            environment: Some("staging".into()),
        },
        Operation::ShowProject {
            project: PROJECT.into(),
            environment: Some("staging".into()),
        },
        Operation::ListProjects {},
        Operation::Launch {
            masking: oxidevault_access::protocol::Masking::Off,
            project: PROJECT.into(),
            environment: Some("staging".into()),
            executable: TOOL.into(),
            argv: vec!["serve".into()],
        },
        Operation::LaunchAck { request: "r8".into() },
        Operation::LaunchFailed { request: "r8".into() },
        Operation::WorkflowStatus {
            project: PROJECT.into(),
            binding: "ci_status".into(),
            revision: "0".repeat(40),
        },
        Operation::PrepareFill {
            tab_id: 1,
            document_id: "d1".into(),
            origin: "https://example.test".into(),
            action: "https://example.test/login".into(),
            nonce: "a1".into(),
            fields: FillFields::Both,
        },
        Operation::RedeemFill { ticket: "t1".into() },
        Operation::FillAck {
            ticket: "t1".into(),
            receipt: Receipt::Received,
            outcome: FillOutcome::Filled,
        },
        Operation::Describe {
            project: PROJECT.into(),
            environment: Some("staging".into()),
        },
        Operation::DoctorProbe {
            project: Some(PROJECT.into()),
            environment: Some("staging".into()),
        },
        Operation::ClientOverview {},
        Operation::ScanExact {
            project: PROJECT.into(),
            environment: Some("staging".into()),
            paths: vec![".env".into()],
        },
        Operation::WorktreeOffer {
            folder: "/synthetic/project-feature".into(),
        },
        Operation::GitCredential {
            host: "git.example.test".into(),
            path: Some("team/repo.git".into()),
        },
    ];
    let kinds: BTreeSet<&str> = all
        .iter()
        .map(|operation| match operation {
            Operation::PairBegin { .. } => "pair_begin",
            Operation::PairConfirm { .. } => "pair_confirm",
            Operation::Authenticate { .. } => "authenticate",
            Operation::CheckBindings { .. } => "check_bindings",
            Operation::ShowProject { .. } => "show_project",
            Operation::ListProjects {} => "list_projects",
            Operation::Launch { .. } => "launch",
            Operation::LaunchAck { .. } => "launch_ack",
            Operation::LaunchFailed { .. } => "launch_failed",
            Operation::WorkflowStatus { .. } => "workflow_status",
            Operation::PrepareFill { .. } => "prepare_fill",
            Operation::RedeemFill { .. } => "redeem_fill",
            Operation::FillAck { .. } => "fill_ack",
            Operation::Describe { .. } => "describe",
            Operation::DoctorProbe { .. } => "doctor_probe",
            Operation::ClientOverview {} => "client_overview",
            Operation::ScanExact { .. } => "scan_exact",
            Operation::WorktreeOffer { .. } => "worktree_offer",
            Operation::GitCredential { .. } => "git_credential",
        })
        .collect();
    assert_eq!(kinds.len(), all.len(), "one sample for each request");
    Ok(all)
}

#[test]
fn no_request_creates_extends_lists_or_marks_a_grant() -> io::Result<()> {
    let mut names = BTreeSet::new();
    let mut members = BTreeSet::new();
    for operation in every_request()? {
        let mut wire = Vec::new();
        write_request(&mut wire, &Request::new("r1", operation)?)?;
        let message = body(&wire);
        names.insert(message["op"].as_str().expect("op").to_owned());
        members.extend(message.as_object().expect("request").keys().cloned());
    }
    // The complete request vocabulary of this version. A grant has no word in it.
    assert_eq!(
        names.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "authenticate",
            "check_bindings",
            "client_overview",
            "describe",
            "doctor_probe",
            "fill_ack",
            "git_credential",
            "launch",
            "launch_ack",
            "launch_failed",
            "list_projects",
            "pair_begin",
            "pair_confirm",
            "prepare_fill",
            "redeem_fill",
            "scan_exact",
            "show_project",
            "workflow_status",
            "worktree_offer",
        ]
    );
    assert_eq!(
        members.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "action",
            "argv",
            "bearer",
            "binding",
            "build",
            "code",
            "document_id",
            "environment",
            "executable",
            "fields",
            "folder",
            "host",
            "id",
            "label",
            "nonce",
            "op",
            "origin",
            "outcome",
            "path",
            "paths",
            "project",
            "receipt",
            "ref",
            "request",
            "role",
            "tab_id",
            "ticket",
            "v",
        ]
    );
    for word in names.iter().chain(&members) {
        for part in [
            "grant", "lifetime", "expire", "until", "keep", "lock", "extend", "renew", "release", "use",
        ] {
            assert!(!word.contains(part), "{word} could address a grant");
        }
    }
    // The frozen fixture holds one request of every kind and no other kind.
    let frozen: BTreeSet<String> = section(MESSAGES, "requests")
        .iter()
        .map(|message| message["op"].as_str().expect("op").to_owned())
        .collect();
    assert_eq!(frozen, names);

    // An operation that would act on a grant does not decode.
    for name in [
        "grant",
        "grant_create",
        "create_grant",
        "extend_grant",
        "renew_grant",
        "list_grants",
        "mark_grant",
        "keep_grant",
        "stop_grant",
        "end_grant",
    ] {
        for extra in [json!({}), json!({"project": PROJECT}), json!({"grant": "g1"})] {
            let mut message = json!({"v": VERSION, "id": "r1", "op": name});
            message
                .as_object_mut()
                .expect("request")
                .extend(extra.as_object().expect("members").clone());
            assert!(refused(&message), "{name} was decoded");
        }
    }
    // No existing request accepts a member that would name, request or stretch one.
    let launch = json!({"v": VERSION, "id": "r1", "op": "launch", "project": PROJECT, "executable": TOOL, "argv": []});
    assert!(!refused(&launch));
    for (member, value) in [
        ("grant", json!("g1")),
        ("grant_id", json!("g1")),
        ("lifetime", json!(900)),
        ("lifetime_secs", json!(900)),
        ("expires_at", json!(1_800_000_000u64)),
        ("use", json!(1)),
        ("use_limit", json!(100)),
        ("release", json!("granted")),
        ("after_lock", json!(true)),
        ("keep", json!(true)),
        ("remember", json!(true)),
    ] {
        let mut message = launch.clone();
        message[member] = value;
        assert!(refused(&message), "launch accepted {member}");
    }
    Ok(())
}

fn alias(n: usize) -> ListedAlias {
    ListedAlias {
        name: format!("alias_{n:03}"),
        key: format!("KEY_{n:03}"),
        state: BindingState::Ready,
    }
}

fn row(project: String, aliases: usize) -> ListedEnvironment {
    ListedEnvironment {
        project,
        environment: None,
        state: ProjectState::Active,
        aliases: (0..aliases).map(alias).collect(),
    }
}

fn listed(rows: Vec<ListedEnvironment>) -> io::Result<Reply> {
    Reply::success(
        "r1",
        ResultBody::Projects {
            projects: rows,
            truncated: false,
        },
    )
}

#[test]
fn list_projects_takes_nothing_and_needs_a_terminal_pair() -> io::Result<()> {
    let mut wire = Vec::new();
    write_request(&mut wire, &Request::new("r1", Operation::ListProjects {})?)?;
    assert_eq!(body(&wire), json!({"v": 4, "id": "r1", "op": "list_projects"}));
    assert!(matches!(
        read_request(&mut &wire[..])?.operation(),
        Operation::ListProjects {}
    ));
    // It cannot select a vault, a folder, a page or a value.
    for member in ["vault", "project", "environment", "limit", "offset", "values", "entry"] {
        let mut message = json!({"v": 4, "id": "r1", "op": "list_projects"});
        message[member] = json!("EXAMPLE_MARKER");
        assert!(refused(&message), "list_projects accepted {member}");
    }
    for operation in every_request()? {
        let role = operation.required_role();
        let expected = match &operation {
            Operation::PairBegin { .. }
            | Operation::PairConfirm { .. }
            | Operation::Authenticate { .. }
            | Operation::DoctorProbe { .. } => None,
            Operation::PrepareFill { .. } | Operation::RedeemFill { .. } | Operation::FillAck { .. } => {
                Some(Role::Browser)
            }
            _ => Some(Role::Terminal),
        };
        assert_eq!(role, expected, "{operation:?}");
    }
    assert_eq!(Operation::ListProjects {}.required_role(), Some(Role::Terminal));
    Ok(())
}

#[test]
fn a_project_list_is_bounded_in_count_and_size() -> io::Result<()> {
    assert_eq!(MAX_LISTED_ENVIRONMENTS, 64);
    assert_eq!(MAX_LISTED_ALIASES, 128);
    assert_eq!(MAX_LISTED_NAME, 128);
    assert_eq!(MAX_LIST_BYTES, 48 * 1024);
    const { assert!(MAX_LIST_BYTES + 1024 < MAX_FRAME) };
    let project = |n: usize| format!("/synthetic/p{n:03}");

    // Rows.
    listed((0..MAX_LISTED_ENVIRONMENTS).map(|n| row(project(n), 1)).collect())?;
    assert!(listed((0..=MAX_LISTED_ENVIRONMENTS).map(|n| row(project(n), 1)).collect()).is_err());
    // Declarations in one row.
    listed(vec![row(project(0), MAX_LISTED_ALIASES)])?;
    assert!(listed(vec![row(project(0), MAX_LISTED_ALIASES + 1)]).is_err());
    // Name length.
    for (length, accepted) in [(MAX_LISTED_NAME, true), (MAX_LISTED_NAME + 1, false)] {
        for long_key in [true, false] {
            let mut one = row(project(0), 1);
            let long = "A".repeat(length);
            if long_key {
                one.aliases[0].key = long;
            } else {
                one.aliases[0].name = long;
            }
            assert_eq!(listed(vec![one]).is_ok(), accepted, "{length} {long_key}");
        }
    }
    // Order makes a row and a key unique.
    assert!(listed(vec![row(project(1), 1), row(project(0), 1)]).is_err());
    assert!(listed(vec![row(project(0), 1), row(project(0), 1)]).is_err());
    let mut twice = row(project(0), 2);
    twice.aliases[1].key = twice.aliases[0].key.clone();
    assert!(listed(vec![twice]).is_err());
    let mut named = row(project(0), 0);
    named.environment = Some("staging".into());
    listed(vec![row(project(0), 0), named.clone()])?;
    named.environment = Some("Staging".into());
    assert!(listed(vec![named]).is_err());
    assert!(listed(vec![row("relative".into(), 0)]).is_err());

    // A list inside the count bounds but past the frame limit is not sent, not even in part.
    let wide = |n: usize| row(format!("/synthetic/{}/p{n:03}", "d".repeat(4000)), 0);
    let oversized = listed((0..MAX_LISTED_ENVIRONMENTS).map(wide).collect())?;
    let mut wire = Vec::new();
    assert!(write_reply(&mut wire, &oversized).is_err());
    assert!(wire.is_empty());
    // A frame over the limit is refused on read before anything is decoded.
    let mut frame = ((MAX_FRAME + 1) as u32).to_le_bytes().to_vec();
    frame.extend(std::iter::repeat_n(b' ', MAX_FRAME + 1));
    assert!(read_reply(&mut &frame[..]).is_err());

    // The builder sorts, then keeps the leading rows that fit and says that it cut some.
    for (rows, kept) in [
        (
            (0..MAX_LISTED_ENVIRONMENTS + 5)
                .rev()
                .map(|n| row(project(n), 2))
                .collect::<Vec<_>>(),
            MAX_LISTED_ENVIRONMENTS,
        ),
        (
            (0..MAX_LISTED_ENVIRONMENTS).rev().map(wide).collect(),
            // Each row costs its encoding and one separator.
            MAX_LIST_BYTES / (serde_json::to_vec(&wide(0)).expect("row").len() + 1),
        ),
    ] {
        let total = rows.len();
        let ResultBody::Projects { projects, truncated } = ResultBody::projects(rows) else {
            panic!("expected projects");
        };
        assert_eq!(projects.len(), kept);
        assert!(truncated && kept < total);
        assert!(projects.windows(2).all(|pair| pair[0].project < pair[1].project));
        let mut wire = Vec::new();
        write_reply(
            &mut wire,
            &Reply::success("r1", ResultBody::Projects { projects, truncated })?,
        )?;
        assert!(wire.len() - 4 <= MAX_LIST_BYTES + 64);
    }
    let ResultBody::Projects { projects, truncated } =
        ResultBody::projects(vec![row(project(1), 0), row(project(0), 3)])
    else {
        panic!("expected projects");
    };
    assert!(!truncated);
    assert_eq!(projects[0].project, project(0));
    assert!(matches!(
        ResultBody::projects(Vec::new()),
        ResultBody::Projects { projects, truncated: false } if projects.is_empty()
    ));
    Ok(())
}

#[test]
fn a_project_list_has_no_place_for_a_field_value() -> io::Result<()> {
    let reply = listed(vec![row(PROJECT.into(), 1)])?;
    let wire = encoded(&reply)?;
    let entry = &wire["result"]["projects"][0];
    // Sorted, because the map keeps insertion order when another crate asks for it.
    let keys = |value: &Value| {
        value
            .as_object()
            .expect("object")
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(&wire["result"]), ["projects", "truncated"]);
    assert_eq!(keys(entry), ["aliases", "project", "state"]);
    assert_eq!(keys(&entry["aliases"][0]), ["key", "name", "state"]);
    for state in [ProjectState::Active, ProjectState::Paused, ProjectState::Unreadable] {
        let mut one = row(PROJECT.into(), 0);
        one.state = state;
        listed(vec![one])?;
    }
    assert_eq!(
        serde_json::to_value([ProjectState::Active, ProjectState::Paused, ProjectState::Unreadable]).expect("names"),
        json!(["active", "paused", "unreadable"])
    );
    // Any further member, at any depth, fails the whole answer without echoing it.
    for member in [
        "value", "secret", "title", "entry", "field", "username", "password", "env", "bearer", "url",
    ] {
        for depth in 0..3 {
            let mut message = json!({"v": 4, "id": "r1", "ok": true, "result": wire["result"].clone()});
            let target = match depth {
                0 => &mut message["result"],
                1 => &mut message["result"]["projects"][0],
                _ => &mut message["result"]["projects"][0]["aliases"][0],
            };
            target[member] = json!("EXAMPLE_MARKER");
            let error = read_reply(&mut &framed(&message)[..]).expect_err("refused");
            assert_eq!(
                error.to_string(),
                "invalid local protocol message",
                "{member} at depth {depth}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_client_label_follows_the_environment_name_rule() -> io::Result<()> {
    assert_eq!(MAX_CLIENT_LABEL, 32);
    assert_eq!(MAX_CLIENT_LABEL, MAX_ENVIRONMENT);
    let labels: Value = serde_json::from_str(LABELS).expect("label fixture");
    let begin = |label: &str| {
        Request::new(
            "r1",
            Operation::PairBegin {
                pairing_use: None,
                role: Role::Terminal,
                label: Some(label.to_owned()),
            },
        )
    };
    for label in labels["valid"].as_array().expect("valid labels") {
        let label = label.as_str().expect("label");
        assert!((1..=32).contains(&label.len()));
        assert!(valid_client_label(label), "{label:?} should be accepted");
        let mut wire = Vec::new();
        write_request(&mut wire, &begin(label)?)?;
        assert_eq!(
            body(&wire),
            json!({"v": 4, "id": "r1", "op": "pair_begin", "role": "terminal", "label": label})
        );
        assert!(matches!(
            read_request(&mut &wire[..])?.operation(),
            Operation::PairBegin { label: Some(seen), .. } if seen == label
        ));
    }
    let mut kinds = BTreeSet::new();
    for case in labels["invalid"].as_array().expect("invalid labels") {
        let label = case["label"].as_str().expect("label");
        let kind = case["kind"].as_str().expect("kind");
        assert!(!valid_client_label(label), "{label:?} ({kind}) should be refused");
        assert!(begin(label).is_err(), "{label:?} ({kind}) was sent");
        let wire = json!({"v": 4, "id": "r1", "op": "pair_begin", "role": "terminal", "label": label});
        assert!(refused(&wire), "{label:?} ({kind}) was read");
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
        "format mark",
        "control character",
        "escapes the folder",
    ] {
        assert!(kinds.contains(kind), "no fixture for {kind}");
    }
    // One grammar: every environment name fixture gets the same answer as a label.
    let names: Value = serde_json::from_str(NAMES).expect("name fixture");
    for name in names["valid"].as_array().expect("valid names") {
        assert!(valid_client_label(name.as_str().expect("name")));
    }
    for case in names["invalid"].as_array().expect("invalid names") {
        let name = case["name"].as_str().expect("name");
        assert_eq!(valid_client_label(name), valid_environment(name));
        assert!(!valid_client_label(name));
    }

    // A client without a label still pairs, and the member is then absent, never null.
    let mut wire = Vec::new();
    let unlabelled = Operation::PairBegin {
        pairing_use: None,
        role: Role::Terminal,
        label: None,
    };
    write_request(&mut wire, &Request::new("r1", unlabelled)?)?;
    assert_eq!(
        body(&wire),
        json!({"v": 4, "id": "r1", "op": "pair_begin", "role": "terminal"})
    );
    assert!(matches!(
        read_request(&mut &wire[..])?.operation(),
        Operation::PairBegin { label: None, .. }
    ));
    assert!(refused(
        &json!({"v": 4, "id": "r1", "op": "pair_begin", "role": "terminal", "label": null})
    ));
    // Only `pair_begin` carries one.
    assert!(refused(
        &json!({"v": 4, "id": "r1", "op": "pair_confirm", "code": "123456", "label": "editor"})
    ));
    assert!(refused(
        &json!({"v": 4, "id": "r1", "op": "list_projects", "label": "editor"})
    ));
    Ok(())
}

fn grant_samples() -> [(GrantRecord, Value); 5] {
    let created = GrantCreated {
        grant: "grant-1".into(),
        pair: "pair-1".into(),
        project: PROJECT.into(),
        environment: None,
        lifetime_secs: 900,
        use_limit: 100,
        after_lock: false,
    };
    let held = GrantCreated {
        environment: Some("staging".into()),
        lifetime_secs: MAX_GRANT_LIFETIME,
        use_limit: MAX_GRANT_USES,
        after_lock: true,
        ..created.clone()
    };
    [
        (
            GrantRecord::GrantCreated(created),
            json!({"kind": "grant_created", "grant": "grant-1", "pair": "pair-1", "project": PROJECT, "lifetime_secs": 900, "use_limit": 100, "after_lock": false}),
        ),
        (
            GrantRecord::GrantCreated(held),
            json!({"kind": "grant_created", "grant": "grant-1", "pair": "pair-1", "project": PROJECT, "environment": "staging", "lifetime_secs": 43_200, "use_limit": 4_800, "after_lock": true}),
        ),
        (
            GrantRecord::GrantUsed {
                grant: "grant-1".into(),
                used: 8,
            },
            json!({"kind": "grant_used", "grant": "grant-1", "use": 8}),
        ),
        (
            GrantRecord::GrantEnded {
                grant: "grant-1".into(),
                reason: GrantEndReason::Lifetime,
            },
            json!({"kind": "grant_ended", "grant": "grant-1", "reason": "lifetime"}),
        ),
        (
            GrantRecord::GrantEnded {
                grant: "grant-1".into(),
                reason: GrantEndReason::HistoryWriteFailed,
            },
            json!({"kind": "grant_ended", "grant": "grant-1", "reason": "history_write_failed"}),
        ),
    ]
}

#[test]
fn history_records_a_grant_created_used_and_ended() {
    let mut kinds = BTreeSet::new();
    for (record, expected) in grant_samples() {
        let kind = record.kind();
        kinds.insert(kind);
        let stored = serde_json::to_value(&record).expect("stored record");
        assert_eq!(stored, expected);
        assert_eq!(stored["kind"], kind.as_str());
        assert_eq!(stored["grant"], record.grant());
        assert_eq!(serde_json::to_value(kind).expect("kind name"), kind.as_str());
        assert_eq!(kind.to_string(), kind.as_str());
        for key in stored.as_object().expect("flat object").keys() {
            assert!(kind.allowed_fields().contains(&key.as_str()), "{kind}: {key}");
        }
        assert_eq!(
            serde_json::from_value::<GrantRecord>(stored).expect("read back"),
            record
        );
    }
    assert_eq!(kinds.into_iter().collect::<Vec<_>>(), GrantKind::ALL);
    assert_eq!(
        GrantKind::ALL.map(GrantKind::as_str),
        ["grant_created", "grant_used", "grant_ended"]
    );
    // The created record carries the lifetime and the marker for working after a lock.
    for member in ["lifetime_secs", "use_limit", "after_lock"] {
        assert!(GrantKind::GrantCreated.allowed_fields().contains(&member));
        let (_, mut stored) = grant_samples()[0].clone();
        stored.as_object_mut().expect("record").remove(member);
        assert!(
            serde_json::from_value::<GrantRecord>(stored).is_err(),
            "{member} is optional"
        );
    }
}

#[test]
fn a_grant_ends_for_one_of_the_listed_reasons() {
    // One reason for each ending event of the design, in its order.
    let names = [
        "lifetime",
        "use_count",
        "stopped",
        "locked",
        "idle_suspended",
        "paused",
        "turned_off",
        "vault_switched",
        "quit",
        "pair_revoked",
        "project_removed",
        "binding_changed",
        "template_changed",
        "program_changed",
        "history_write_failed",
        "logout",
        // Added in version 4.
        "entry_changed",
    ];
    assert_eq!(GrantEndReason::ALL.map(GrantEndReason::as_str), names);
    assert_eq!(
        GrantEndReason::ALL.iter().collect::<BTreeSet<_>>().len(),
        names.len(),
        "a reason is listed twice"
    );
    for reason in GrantEndReason::ALL {
        let record = GrantRecord::GrantEnded {
            grant: "grant-1".into(),
            reason,
        };
        let stored = serde_json::to_value(&record).expect("stored record");
        assert_eq!(stored["reason"], reason.as_str());
        assert_eq!(reason.to_string(), reason.as_str());
        assert_eq!(
            serde_json::from_value::<GrantRecord>(stored).expect("read back"),
            record
        );
        // A grant that keeps working outlasts a lock and an idle suspension only.
        assert_eq!(
            reason.spares_held_grant(),
            matches!(reason, GrantEndReason::Locked | GrantEndReason::IdleSuspended)
        );
    }
    for stored in [
        json!({"kind": "grant_ended", "grant": "grant-1"}),
        json!({"kind": "grant_ended", "grant": "grant-1", "reason": "unknown"}),
        json!({"kind": "grant_ended", "grant": "grant-1", "reason": null}),
        json!({"kind": "grant_extended", "grant": "grant-1"}),
        json!({"kind": "grant_used", "grant": "grant-1"}),
        json!({"kind": "grant_used", "use": 1}),
    ] {
        assert!(serde_json::from_value::<GrantRecord>(stored).is_err());
    }
}

#[test]
fn no_grant_record_accepts_a_value_title_or_argument() {
    const FORBIDDEN: [&str; 19] = [
        "value",
        "values",
        "secret",
        "env",
        "title",
        "entry",
        "field",
        "label",
        "argv",
        "arguments",
        "executable",
        "program",
        "digest",
        "template",
        "bindings",
        "bearer",
        "code",
        "expires_at",
        "token",
    ];
    for kind in GrantKind::ALL {
        for key in FORBIDDEN {
            assert!(!kind.allowed_fields().contains(&key), "{kind} allows {key}");
        }
    }
    for (_, expected) in grant_samples() {
        for key in FORBIDDEN {
            let mut stored = expected.clone();
            stored[key] = json!("EXAMPLE_MARKER");
            let error = serde_json::from_value::<GrantRecord>(stored).expect_err("unknown field");
            assert!(!error.to_string().contains("EXAMPLE_MARKER"));
        }
    }
}

#[test]
fn a_lifetime_is_five_minutes_to_twelve_hours_and_sets_the_use_limit() {
    assert_eq!(GRANT_LIFETIMES, [900, 1_800, 3_600, 14_400]);
    assert_eq!((MIN_GRANT_LIFETIME, MAX_GRANT_LIFETIME), (300, 43_200));
    assert_eq!(MAX_ACTIVE_GRANTS, 8);
    assert_eq!(MAX_GRANT_USES, 4_800);
    for (seconds, uses) in [
        (300, Some(100)),
        (899, Some(100)),
        (900, Some(100)),
        (901, Some(200)),
        (1_800, Some(200)),
        (3_600, Some(400)),
        (14_400, Some(1_600)),
        (43_200, Some(MAX_GRANT_USES)),
        (0, None),
        (299, None),
        (43_201, None),
        (u32::MAX, None),
    ] {
        assert_eq!(valid_grant_lifetime(seconds), uses.is_some(), "{seconds}");
        assert_eq!(grant_use_limit(seconds), uses, "{seconds}");
    }
    for seconds in GRANT_LIFETIMES {
        assert!(valid_grant_lifetime(seconds));
    }
}
