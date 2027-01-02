//! Terminal interface regression tests using synthetic input only.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-OVR]
use std::process::Command;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_oxidevault-cli"))
}

#[test]
fn equals_form_reads_the_same_template() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join(".env.oxidevault.staging"), "EXAMPLE=test\n").unwrap();
    let check = |args: &[&str]| {
        cli()
            .current_dir(d.path())
            .args(["check", "--offline"])
            .args(args)
            .output()
            .unwrap()
    };
    let expected = check(&["--env", "staging"]);
    assert!(expected.status.success());
    assert_eq!(check(&["--env=staging"]), expected);
}

#[test]
fn suggest_without_repeating_the_option_value() {
    let out = cli().args(["status", "--evn=SECRET_MARKER"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let msg = String::from_utf8(out.stderr).unwrap();
    assert!(
        msg.contains("--evn") && msg.contains("--env") && !msg.contains("SECRET_MARKER"),
        "{msg}"
    );
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-OVR]
#[test]
fn all_shells_have_completions() {
    for shell in ["bash", "zsh", "fish"] {
        let out = cli().args(["completions", shell]).output().unwrap();
        assert!(out.status.success());
        let script = String::from_utf8(out.stdout).unwrap();
        let hook = if shell == "fish" { "-l hook" } else { "--hook" };
        assert!(script.contains("status") && script.contains(hook), "{shell}");
    }
}

#[test]
fn watch_requires_a_terminal() {
    let out = cli().arg("watch").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty() && String::from_utf8(out.stderr).unwrap().contains("terminal"));
}

#[test]
fn command_typo_offers_the_actual_command() {
    let out = cli().arg("stats").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("status"));
}

/// The macOS installation guide links only the CLI into the user's bin folder.
/// A program beside that link must never take precedence over the bundled companion.
#[cfg(target_os = "macos")]
#[test]
fn watch_follows_the_cli_symlink_to_the_bundled_companion() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let bundle = root.path().join("MacOS");
    let bin = root.path().join("bin");
    std::fs::create_dir(&bundle).unwrap();
    std::fs::create_dir(&bin).unwrap();
    let executable = bundle.join("oxidevault-cli");
    std::fs::copy(env!("CARGO_BIN_EXE_oxidevault-cli"), &executable).unwrap();
    symlink(&executable, bin.join("oxidevault-cli")).unwrap();
    symlink("/usr/bin/true", bundle.join("oxidevault-tui")).unwrap();
    symlink("/usr/bin/false", bin.join("oxidevault-tui")).unwrap();
    let output = Command::new("/usr/bin/script")
        .args(["-q", "/dev/null"])
        .arg(bin.join("oxidevault-cli"))
        .arg("watch")
        .current_dir(&bundle)
        .env_clear()
        .env("HOME", root.path())
        .env("TERM", "xterm")
        .env("PATH", &bin)
        .output()
        .unwrap();
    assert!(output.status.success(), "watch must start the bundled helper");
}
