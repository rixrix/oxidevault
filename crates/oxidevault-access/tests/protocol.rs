//! Round-trip and rejected-frame evidence for version 4 of the local protocol.
// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]

use std::collections::BTreeMap;
use std::io::{self, Cursor, ErrorKind, Read};

use oxidevault_access::protocol::{
    Bearer, BindingState, Code, MAX_FRAME, Operation, Outcome, Release, Reply, Request, ResultBody, Role, read_reply,
    read_request, write_reply, write_request,
};

fn framed(payload: &[u8]) -> Vec<u8> {
    let mut bytes = (payload.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(payload);
    bytes
}

#[test]
fn handshake_and_metadata_round_trip() -> io::Result<()> {
    let synthetic = "5b".repeat(32);
    let operations = [
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Browser,
            label: None,
        },
        Operation::PairBegin {
            pairing_use: None,
            role: Role::Terminal,
            label: Some("editor-2".into()),
        },
        Operation::ListProjects {},
        Operation::PairConfirm { code: "123456".into() },
        Operation::Authenticate {
            role: Role::Terminal,
            bearer: Bearer::new(synthetic.clone())?,
            build: "synthetic-build".into(),
        },
        Operation::CheckBindings {
            project: std::env::current_dir()?.to_string_lossy().into_owned(),
            environment: None,
        },
        Operation::CheckBindings {
            project: std::env::current_dir()?.to_string_lossy().into_owned(),
            environment: Some("staging".into()),
        },
        Operation::ShowProject {
            project: std::env::current_dir()?.to_string_lossy().into_owned(),
            environment: None,
        },
        Operation::ShowProject {
            project: std::env::current_dir()?.to_string_lossy().into_owned(),
            environment: Some("staging".into()),
        },
    ];
    for op in operations {
        let request = Request::new("test-1", op)?;
        let mut wire = Vec::new();
        write_request(&mut wire, &request)?;
        let decoded = read_request(&mut &wire[..])?;
        assert_eq!(decoded.id(), "test-1");
        assert!(!format!("{decoded:?}").contains(&synthetic));
        let mut encoded_again = Vec::new();
        write_request(&mut encoded_again, &decoded)?;
        assert_eq!(encoded_again, wire);
    }
    let bindings = BTreeMap::from([
        ("api".to_owned(), BindingState::Ready),
        ("API".to_owned(), BindingState::Missing),
    ]);
    for body in [
        ResultBody::PairCode { code: "123456".into() },
        ResultBody::Paired {
            bearer: Bearer::new(synthetic.clone())?,
        },
        ResultBody::Authenticated,
        ResultBody::Bindings { bindings },
    ] {
        let mut wire = Vec::new();
        write_reply(&mut wire, &Reply::success("r", body)?)?;
        let decoded = read_reply(&mut &wire[..])?;
        assert!(matches!(decoded.outcome(), Outcome::Success(_)));
        assert_eq!(decoded.id(), "r");
        assert!(!format!("{decoded:?}").contains(&synthetic));
        let mut encoded_again = Vec::new();
        write_reply(&mut encoded_again, &decoded)?;
        assert_eq!(encoded_again, wire);
    }
    let mut wire = Vec::new();
    write_reply(&mut wire, &Reply::failure("r", Code::Unpaired)?)?;
    assert_eq!(&wire[4..], br#"{"v":4,"id":"r","ok":false,"code":"unpaired"}"#);
    assert!(matches!(
        read_reply(&mut &wire[..])?.into_outcome(),
        Outcome::Failure(Code::Unpaired)
    ));
    Ok(())
}

// @see docs/specs/300-local-access/spec.md [FR-3]
// @see docs/specs/300-local-access/design.md [DES-WIRE]
#[test]
fn rejects_ambiguous_unknown_or_secret_bearing_inputs() {
    for payload in [
        r#"{"v":1,"id":"r","op":"pair_begin","role":"browser"}"#,
        r#"{"v":5,"id":"r","op":"pair_begin","role":"browser"}"#,
        r#"{"v":4,"id":"r","op":"pair_begin","role":"browser","scope":"EXAMPLE_MARKER"}"#,
        r#"{"v":4,"id":"r","op":"pair_begin","role":"browser","role":"terminal"}"#,
        r#"{"v":4,"v":4,"id":"r","op":"pair_begin","role":"terminal"}"#,
        r#"{"v":4,"id":"r","op":"pair_begin","op":"authenticate","role":"browser"}"#,
        r#"{"v":4,"id":"r","op":"launch","bearer":"EXAMPLE_MARKER"}"#,
        r#"{"v":4,"id":"r","op":"check_bindings","project":"relative"}"#,
        r#"{"v":4,"id":"r","op":"check_bindings","project":"/home/example","aliases":["extra"]}"#,
        r#"{"v":4,"id":"r","op":"authenticate","role":"terminal","bearer":"EXAMPLE_MARKER"}"#,
        r#"{"v":4,"id":"r","op":"pair_confirm","code":null}"#,
        r#"{"v":4,"id":"r","op":"pair_begin","role":"unknown"}"#,
    ] {
        let message = read_request(&mut &framed(payload.as_bytes())[..]).expect_err("invalid request");
        assert_eq!(message.kind(), ErrorKind::InvalidData);
        assert_eq!(message.to_string(), "invalid local protocol message");
    }
    for payload in [
        r#"{"v":4,"id":"r","ok":false,"code":"unpaired","result":{}}"#,
        r#"{"v":4,"id":"r","ok":true,"result":{"bearer":null}}"#,
        r#"{"v":4,"id":"r","ok":true,"result":{"EXAMPLE_MARKER":"EXAMPLE_MARKER"}}"#,
        r#"{"v":4,"id":"r","ok":false,"code":"EXAMPLE_MARKER"}"#,
        r#"{"v":4,"id":"r","ok":false}"#,
        r#"{"v":4,"id":"r","ok":true,"result":{"bindings":{"bad alias":"ready"}}}"#,
        r#"{"v":4,"id":"r","ok":true,"result":{"code":"123456","bindings":{}}}"#,
    ] {
        let message = read_reply(&mut &framed(payload.as_bytes())[..]).expect_err("invalid reply");
        assert_eq!(message.to_string(), "invalid local protocol message");
    }
}

#[test]
fn fragmented_back_to_back_frames_and_size_limits() -> io::Result<()> {
    struct Fragmented(Cursor<Vec<u8>>);
    impl Read for Fragmented {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            let len = out.len().min(1);
            self.0.read(&mut out[..len])
        }
    }
    let data = br#"{"id":"r1","v":4,"op":"pair_begin","role":"terminal"}"#;
    let mut bytes = framed(data);
    bytes.extend_from_slice(&framed(data));
    let mut fragmented = Fragmented(Cursor::new(bytes));
    assert_eq!(read_request(&mut fragmented)?.id(), "r1");
    assert_eq!(read_request(&mut fragmented)?.id(), "r1");
    for len in [0u32, 65537, u32::MAX] {
        let mut reader = Cursor::new(len.to_le_bytes());
        assert_eq!(
            read_request(&mut reader).expect_err("rejected size").kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(reader.position(), 4);
    }
    for bytes in [&[5u8, 0, 0][..], &[5, 0, 0, 0, b'{'][..]] {
        assert_eq!(
            read_request(&mut &bytes[..]).expect_err("truncated").kind(),
            ErrorKind::UnexpectedEof
        );
    }
    let body = ResultBody::Bindings {
        bindings: BTreeMap::from([("A".repeat(MAX_FRAME), BindingState::Ready)]),
    };
    let reply = Reply::success("r", body)?;
    let mut sink = Vec::new();
    assert_eq!(
        write_reply(&mut sink, &reply).expect_err("oversize").kind(),
        ErrorKind::InvalidData
    );
    assert!(sink.is_empty());
    Ok(())
}

#[test]
fn paths_and_arguments_with_invisible_format_marks_are_refused() {
    use oxidevault_access::protocol::{displayable, format_mark};
    let launch = |project: &str, executable: &str, argument: &str| {
        Request::new(
            "r1",
            Operation::Launch {
                masking: oxidevault_access::protocol::Masking::Off,
                project: project.into(),
                environment: None,
                executable: executable.into(),
                argv: vec![argument.into()],
            },
        )
    };
    // A line break is legal in an argument, and letters of any script are legal everywhere.
    assert!(
        launch(
            "/synthetic/\u{5e9}\u{5dc}\u{5d5}\u{5dd}",
            "/synthetic/bin/tool",
            "first\nsecond"
        )
        .is_ok()
    );
    for mark in [
        '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}',
        '\u{2068}', '\u{2069}', '\u{061c}', '\u{feff}',
    ] {
        assert!(format_mark(mark) && !displayable(&format!("a{mark}b")), "{mark:?}");
        let path = format!("/synthetic/{mark}project");
        assert!(launch(&path, "/synthetic/bin/tool", "plain").is_err(), "{mark:?}");
        assert!(launch("/synthetic/project", &path, "plain").is_err(), "{mark:?}");
        assert!(
            launch("/synthetic/project", "/synthetic/bin/tool", &format!("--name={mark}")).is_err(),
            "{mark:?}"
        );
        for operation in [
            Operation::ShowProject {
                project: path.clone(),
                environment: None,
            },
            Operation::CheckBindings {
                project: path.clone(),
                environment: None,
            },
        ] {
            assert!(Request::new("r1", operation).is_err(), "{mark:?}");
        }
    }
    assert!(displayable("/synthetic/project") && !displayable("/synthetic/\u{7}project"));
    assert!(
        !format_mark('\u{200d}'),
        "a joiner inside an emoji sequence stays legal"
    );
}

#[test]
fn launch_browser_and_provider_bodies_have_distinct_shapes() -> io::Result<()> {
    use oxidevault_access::protocol::{FillFields, FillOutcome, Receipt, Secret};
    let project = std::env::current_dir()?.to_string_lossy().into_owned();
    let program = std::env::current_exe()?.to_string_lossy().into_owned();
    let ops = [
        Operation::Launch {
            masking: oxidevault_access::protocol::Masking::Off,
            project: project.clone(),
            environment: None,
            executable: program.clone(),
            argv: vec!["smoke".into()],
        },
        Operation::Launch {
            masking: oxidevault_access::protocol::Masking::Off,
            project: project.clone(),
            environment: Some("staging".into()),
            executable: program,
            argv: vec!["smoke".into()],
        },
        Operation::LaunchAck { request: "r15".into() },
        Operation::LaunchFailed { request: "r15".into() },
        Operation::WorkflowStatus {
            project,
            binding: "ci_read".into(),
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
            outcome: FillOutcome::Cancelled,
        },
    ];
    for op in ops {
        let request = Request::new("r1", op)?;
        let mut wire = Vec::new();
        write_request(&mut wire, &request)?;
        let mut again = Vec::new();
        write_request(&mut again, &read_request(&mut &wire[..])?)?;
        assert_eq!(again, wire);
    }
    let secret = "SYNTHETIC_TEST_FIELD";
    for body in [
        ResultBody::Released {
            pairing_use: oxidevault_access::protocol::PairingUse::Person,
            env: BTreeMap::from([("KEY".into(), Secret::new(secret.into()))]),
            release: Release::Approved,
        },
        ResultBody::Released {
            pairing_use: oxidevault_access::protocol::PairingUse::Person,
            env: BTreeMap::from([("KEY".into(), Secret::new(secret.into()))]),
            release: Release::Granted {
                expires_at: 1_800_000_000,
                used: 8,
                use_limit: 100,
            },
        },
        ResultBody::Ticket { ticket: "t1".into() },
        ResultBody::Shown,
        ResultBody::Login {
            username: Some(Secret::new(secret.into())),
            password: Some(Secret::new(secret.into())),
        },
        ResultBody::Workflow {
            status: "in_progress".into(),
            conclusion: None,
            failed_job: None,
        },
        ResultBody::Workflow {
            status: "completed".into(),
            conclusion: Some("failure".into()),
            failed_job: Some("one job".into()),
        },
    ] {
        let mut wire = Vec::new();
        write_reply(&mut wire, &Reply::success("r1", body)?)?;
        let decoded = read_reply(&mut &wire[..])?;
        assert!(!format!("{decoded:?}").contains(secret));
        let mut again = Vec::new();
        write_reply(&mut again, &decoded)?;
        assert_eq!(again, wire);
    }
    let mut failure = Vec::new();
    write_reply(&mut failure, &Reply::failure("r", Code::AuthenticationFailed)?)?;
    assert!(matches!(
        read_reply(&mut &failure[..])?.outcome(),
        Outcome::Failure(Code::AuthenticationFailed)
    ));
    for invalid in [
        r#"{"v":4,"id":"r","ok":true,"result":{"env":{"KEY":"one","KEY":"two"},"release":"approved"}}"#,
        r#"{"v":4,"id":"r","ok":true,"result":{"username":"SYNTHETIC_TEST_FIELD","env":{}}}"#,
        r#"{"v":4,"id":"r","ok":true,"result":{"bindings":{"A":"ready","A":"missing"}}}"#,
        r#"{"v":4,"id":"r","ok":true,"result":{"status":"completed","unknown":true}}"#,
    ] {
        assert_eq!(
            read_reply(&mut &framed(invalid.as_bytes())[..])
                .expect_err("reject ambiguity")
                .to_string(),
            "invalid local protocol message"
        );
    }
    Ok(())
}

#[test]
fn stable_failure_codes_round_trip() -> io::Result<()> {
    for (code, name) in [
        (Code::InvalidRequest, "invalid_request"),
        (Code::UnsupportedVersion, "unsupported_version"),
        (Code::Unpaired, "unpaired"),
        (Code::WrongCapability, "wrong_capability"),
        (Code::Busy, "busy"),
        (Code::Locked, "locked"),
        (Code::Suspended, "suspended"),
        (Code::Disabled, "disabled"),
        (Code::MissingBinding, "missing_binding"),
        (Code::BindingChanged, "binding_changed"),
        (Code::PlanChanged, "plan_changed"),
        (Code::Denied, "denied"),
        (Code::Cancelled, "cancelled"),
        (Code::Expired, "expired"),
        (Code::Unavailable, "unavailable"),
        (Code::DeliveryUnknown, "delivery_unknown"),
        (Code::Replay, "replay"),
        (Code::InvalidTemplate, "invalid_template"),
        (Code::ResultTooLarge, "result_too_large"),
        (Code::NoRun, "no_run"),
        (Code::NotFoundOrInaccessible, "not_found_or_inaccessible"),
        (Code::PermissionDenied, "permission_denied"),
        (Code::AuthenticationFailed, "authentication_failed"),
        (Code::RateLimited, "rate_limited"),
        (Code::ProviderUnavailable, "provider_unavailable"),
        (Code::Incomplete, "incomplete"),
        (Code::DocumentChanged, "document_changed"),
    ] {
        let mut frame = Vec::new();
        write_reply(&mut frame, &Reply::failure("r", code)?)?;
        let wire: serde_json::Value = serde_json::from_slice(&frame[4..])?;
        assert_eq!(wire["code"], name);
        assert!(matches!(read_reply(&mut &frame[..])?.outcome(),Outcome::Failure(actual) if *actual==code));
    }
    Ok(())
}
