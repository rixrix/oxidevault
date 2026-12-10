//! Subprocess coverage for origin filtering, bounded framing and the verified macOS broker.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};

const ORIGIN: &str = "chrome-extension://bnalilkmbijhjcklmbgpdcbaldnjdfna/";

fn host(root: &Path, origin: &str) -> Child {
    Command::new(env!("CARGO_BIN_EXE_oxidevault-native-host"))
        .arg(origin)
        .env("OXIDEVAULT_ACCESS_DIR", root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn native host")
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
        send(&mut child, &json!({"v":1,"id":"r1","op":"pair_begin","role":role}));
        assert_eq!(response(&mut child), json!({"v":1,"id":"r1","ok":false,"code":code}));
        assert!(child.wait_with_output().unwrap().stderr.is_empty());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn browser_sequence_uses_one_connection_and_disconnect_closes_a_pending_approval() {
    use oxidevault_access::protocol::{self, Reply, ResultBody};
    use oxidevault_access::transport::LocalListener;
    use std::time::Duration;

    let root = tempfile::tempdir_in("/private/tmp").unwrap();
    let listener = LocalListener::bind(&root.path().join("ipc")).unwrap();
    let mut child = host(root.path(), ORIGIN);
    send(&mut child, &json!({"v":1,"id":"r1","op":"pair_begin","role":"browser"}));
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
        &json!({"v":1,"id":"r2","op":"pair_confirm","code":"123456"}),
    );
    assert_eq!(protocol::read_request(&mut stream).unwrap().id(), "r2");
    // Chrome closes the port during a pending GPUI decision. The desktop's reader sees EOF.
    drop(child.stdin.take());
    let mut byte = [0];
    assert_eq!(stream.read(&mut byte).unwrap(), 0);
    assert!(child.wait_with_output().unwrap().stderr.is_empty());
}
