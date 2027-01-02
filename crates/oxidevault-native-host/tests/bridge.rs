//! Subprocess coverage for caller filtering, bounded framing and the verified macOS broker.
// @see docs/specs/430-browser-fill/spec.md [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-HOST]

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};

const ORIGIN: &str = "chrome-extension://bnalilkmbijhjcklmbgpdcbaldnjdfna/";
const GECKO_ID: &str = "browser@oxidevault.dev";
const FIREFOX_MANIFEST: &str = "/synthetic/Mozilla/NativeMessagingHosts/dev.oxidevault.browser.json";

fn host_with(root: &Path, arguments: &[&str]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_oxidevault-native-host"))
        .args(arguments)
        .env("OXIDEVAULT_ACCESS_DIR", root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn native host")
}

fn host(root: &Path, origin: &str) -> Child {
    host_with(root, &[origin])
}

fn send(child: &mut Child, value: &Value) {
    let bytes = serde_json::to_vec(value).expect("fixture JSON");
    let input = child.stdin.as_mut().expect("native host input");
    input
        .write_all(&(bytes.len() as u32).to_ne_bytes())
        .expect("write native frame length");
    input.write_all(&bytes).expect("write native frame");
    input.flush().expect("flush native frame");
}

fn response(child: &mut Child) -> Value {
    let stdout = child.stdout.as_mut().expect("native host output");
    let mut header = [0; 4];
    stdout.read_exact(&mut header).expect("read native length");
    let size = u32::from_ne_bytes(header) as usize;
    assert!(size <= 65536);
    let mut body = vec![0; size];
    stdout.read_exact(&mut body).expect("read native reply");
    serde_json::from_slice(&body).expect("valid native reply")
}

// @see docs/specs/430-browser-fill/spec.md [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-HOST]
#[test]
fn wrong_extension_and_oversized_frames_never_produce_diagnostics_or_payloads() {
    let root = tempfile::tempdir().unwrap();
    let result = host(root.path(), "chrome-extension://different/")
        .wait_with_output()
        .unwrap();
    assert!(!result.status.success());
    assert!(result.stdout.is_empty() && result.stderr.is_empty());
    let mut child = host(root.path(), ORIGIN);
    child.stdin.take().unwrap().write_all(&65537_u32.to_ne_bytes()).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(!result.status.success());
    assert!(result.stdout.is_empty() && result.stderr.is_empty());
}

#[test]
fn unsupported_or_missing_desktop_and_terminal_roles_return_stable_failures() {
    let root = tempfile::tempdir().unwrap();
    for (role, code) in [("browser", "unavailable"), ("terminal", "wrong_capability")] {
        let mut child = host(root.path(), ORIGIN);
        send(&mut child, &json!({"v":4,"id":"r1","op":"pair_begin","role":role}));
        assert_eq!(response(&mut child), json!({"v":4,"id":"r1","ok":false,"code":code}));
        assert!(child.wait_with_output().unwrap().stderr.is_empty());
    }
}

#[test]
fn only_fixed_browser_labels_are_relayed() {
    let root = tempfile::tempdir().unwrap();
    for label in ["chromium", "firefox"] {
        let mut child = host(root.path(), ORIGIN);
        send(
            &mut child,
            &json!({"v":4,"id":"r1","op":"pair_begin","role":"browser","label":label}),
        );
        assert_eq!(
            response(&mut child),
            json!({"v":4,"id":"r1","ok":false,"code":"unavailable"})
        );
        assert!(child.wait_with_output().unwrap().stderr.is_empty());
    }
}

#[test]
fn an_arbitrary_browser_label_is_refused() {
    let root = tempfile::tempdir().unwrap();
    for label in [json!("synthetic"), json!("other-client")] {
        let mut child = host(root.path(), ORIGIN);
        send(
            &mut child,
            &json!({"v":4,"id":"r1","op":"pair_begin","role":"browser","label":label}),
        );
        let reply = response(&mut child);
        assert_eq!(reply["ok"], false, "{label}");
        assert_ne!(reply["code"], "unavailable", "{label}: it was relayed");
        assert!(child.wait_with_output().unwrap().stderr.is_empty());
    }
}

#[test]
fn both_browser_launch_forms_are_served_and_other_forms_exit_silently() {
    let root = tempfile::tempdir().unwrap();
    for arguments in [&[ORIGIN][..], &[FIREFOX_MANIFEST, GECKO_ID]] {
        let mut child = host_with(root.path(), arguments);
        send(&mut child, &json!({"v":4,"id":"r1","op":"pair_begin","role":"browser"}));
        assert_eq!(
            response(&mut child),
            json!({"v":4,"id":"r1","ok":false,"code":"unavailable"})
        );
        assert!(child.wait_with_output().unwrap().stderr.is_empty());
    }
    for arguments in [
        &[][..],
        &[GECKO_ID],
        &[FIREFOX_MANIFEST],
        &[FIREFOX_MANIFEST, "other@oxidevault.dev"],
        &[FIREFOX_MANIFEST, ORIGIN],
        &[GECKO_ID, FIREFOX_MANIFEST],
        &["/synthetic/other.json", GECKO_ID],
        &[FIREFOX_MANIFEST, GECKO_ID, "extra"],
        &[ORIGIN, "extra"],
        &[ORIGIN, GECKO_ID],
    ] {
        let mut child = host_with(root.path(), arguments);
        // A rejected caller gets no reply, even to a well-formed request. The host may
        // already have exited, so a failed write is expected.
        let frame = br#"{"v":4,"id":"r1","op":"pair_begin","role":"browser"}"#;
        let mut input = child.stdin.take().unwrap();
        let _ = input.write_all(&(frame.len() as u32).to_ne_bytes());
        let _ = input.write_all(frame);
        drop(input);
        let result = child.wait_with_output().unwrap();
        assert!(!result.status.success(), "{arguments:?} must be rejected");
        assert!(result.stdout.is_empty() && result.stderr.is_empty());
    }
}

#[test]
fn another_protocol_version_is_refused_in_native_framing() {
    let root = tempfile::tempdir().unwrap();
    for version in [3, 5] {
        let mut child = host(root.path(), ORIGIN);
        send(
            &mut child,
            &json!({"v":version,"id":"old-1","op":"pair_begin","role":"browser","later":true}),
        );
        // A later extension also learns the desktop's version; an older one gets the
        // shape it was built to read.
        let mut expected = json!({"v":version,"id":"old-1","ok":false,"code":"unsupported_version"});
        if version > 4 {
            expected["supported"] = json!(4);
        }
        assert_eq!(response(&mut child), expected);
        let result = child.wait_with_output().unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty() && result.stderr.is_empty());
    }
}

// @see docs/specs/430-browser-fill/spec.md [NFR-1] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-HOST]
#[cfg(target_os = "macos")]
#[test]
fn browser_sequence_uses_one_connection_and_disconnect_closes_a_pending_approval() {
    use oxidevault_access::protocol::{self, Reply, ResultBody};
    use oxidevault_access::transport::LocalListener;
    use std::time::Duration;

    let root = tempfile::tempdir_in("/private/tmp").unwrap();
    let listener = LocalListener::bind(&root.path().join("ipc")).unwrap();
    let mut child = host(root.path(), ORIGIN);
    send(&mut child, &json!({"v":4,"id":"r1","op":"pair_begin","role":"browser"}));
    let mut stream = listener.accept().unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let req = protocol::read_request(&mut stream).unwrap();
    protocol::write_reply(
        &mut stream,
        &Reply::success(req.id(), ResultBody::PairCode { code: "123456".into() }).unwrap(),
    )
    .unwrap();
    assert_eq!(response(&mut child)["result"]["code"], "123456");
    send(
        &mut child,
        &json!({"v":4,"id":"r2","op":"pair_confirm","code":"123456"}),
    );
    assert_eq!(protocol::read_request(&mut stream).unwrap().id(), "r2");
    // Chrome closes the port during a pending GPUI decision. The desktop's reader sees EOF.
    drop(child.stdin.take());
    let mut byte = [0];
    assert_eq!(stream.read(&mut byte).unwrap(), 0);
    assert!(child.wait_with_output().unwrap().stderr.is_empty());
}

#[cfg(target_os = "macos")]
fn authenticate_through_the_host(answer: oxidevault_access::protocol::ResultBody) -> (Option<Value>, Vec<u8>) {
    use oxidevault_access::protocol::{self, Reply};
    use oxidevault_access::transport::LocalListener;
    use std::time::Duration;

    let root = tempfile::tempdir_in("/private/tmp").expect("synthetic exchange");
    let listener = LocalListener::bind(&root.path().join("ipc")).expect("synthetic exchange");
    let mut child = host(root.path(), ORIGIN);
    let bearer = "5b".repeat(32);
    send(
        &mut child,
        &json!({"v":4,"id":"r1","op":"authenticate","role":"browser","bearer":bearer,"build":"synthetic"}),
    );
    let mut stream = listener.accept().expect("synthetic exchange");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("synthetic exchange");
    let req = protocol::read_request(&mut stream).expect("synthetic exchange");
    protocol::write_reply(
        &mut stream,
        &Reply::success(req.id(), answer).expect("synthetic exchange"),
    )
    .expect("synthetic exchange");
    let reply = {
        // An answer the host refuses ends it without a frame.
        let stdout = child.stdout.as_mut().expect("synthetic exchange");
        let mut header = [0; 4];
        match stdout.read_exact(&mut header) {
            Ok(()) => {
                let mut body = vec![0; u32::from_ne_bytes(header) as usize];
                stdout.read_exact(&mut body).expect("synthetic exchange");
                Some(serde_json::from_slice(&body).expect("synthetic exchange"))
            }
            Err(_) => None,
        }
    };
    drop(child.stdin.take());
    let out = child.wait_with_output().expect("synthetic exchange");
    (reply, out.stderr)
}

#[cfg(target_os = "macos")]
#[test]
fn a_session_answer_to_authenticate_reaches_the_browser_and_another_answer_does_not() {
    use oxidevault_access::protocol::ResultBody;

    let (reply, stderr) = authenticate_through_the_host(ResultBody::Session {
        build: "0.2.6+synthetic".into(),
    });
    let reply = reply.expect("a session is passed on");
    assert_eq!(reply["id"], "r1");
    assert_eq!(reply["ok"], true);
    assert_eq!(reply["result"]["build"], "0.2.6+synthetic");
    assert!(stderr.is_empty());

    for wrong in [ResultBody::Authenticated, ResultBody::Shown] {
        let (reply, stderr) = authenticate_through_the_host(wrong);
        assert!(reply.is_none(), "a wrong answer must not reach the browser");
        assert!(stderr.is_empty());
    }
}
