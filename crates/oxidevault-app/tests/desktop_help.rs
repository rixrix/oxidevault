//! Help must return to the caller without starting the desktop event loop.
//!
//! @see docs/specs/200-desktop-shell/spec.md [FR-1]
//! @see docs/specs/200-desktop-shell/design.md [DES-OVR]

use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

// @see docs/specs/200-desktop-shell/spec.md [FR-1]
// @see docs/specs/200-desktop-shell/design.md [DES-OVR]
#[test]
fn help_prints_desktop_usage_and_points_to_the_terminal_client() {
    for argument in ["--help", "-h", "help"] {
        let home = tempfile::tempdir().expect("create isolated home");
        let prefs = home.path().join("preferences.json");
        let mut child = Command::new(env!("CARGO_BIN_EXE_oxidevault"))
            .current_dir(home.path())
            .env("HOME", home.path())
            .env("OV_PREFS", &prefs)
            .env_remove("OV_VAULT")
            .arg(argument)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start desktop executable");
        let deadline = Instant::now() + Duration::from_secs(10);
        while child.try_wait().expect("poll desktop executable").is_none() {
            if Instant::now() >= deadline {
                let _ = child.kill();
                child.wait().expect("reap stalled desktop executable");
                panic!("oxidevault {argument} did not exit");
            }
            thread::sleep(Duration::from_millis(20));
        }
        let output = child.wait_with_output().expect("read desktop help");
        assert!(output.status.success(), "oxidevault {argument} failed");
        let text = String::from_utf8(output.stdout).expect("UTF-8 help");
        assert!(text.contains("oxidevault [path/to/vault.kdbx]"));
        assert!(text.contains("oxidevault-cli --help"));
        assert!(!prefs.exists(), "help should not create desktop preferences");
    }
}
