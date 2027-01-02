//! Exercise Git's line protocol with a paired, isolated desktop fixture.
// @see docs/specs/420-git-helper/spec.md [FR-1] [FR-2] [FR-3] [FR-4] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-OVR] [DES-REQUEST] [DES-REPLY]
#![cfg(target_os = "macos")]

#[path = "fixtures/harness.rs"]
#[allow(dead_code, reason = "the helper uses only the paired desktop fixture")]
mod harness;

use harness::{MARKER, Setup};
use oxidevault_access::protocol::{Code, Operation, ResultBody, Secret};
use std::io;

const VALID: &[u8] = b"protocol=https\nhost=Git.example.test:8443\npath=team/repo\n\n";

// @see docs/specs/420-git-helper/spec.md [FR-3] [FR-4] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-REPLY]
#[test]
fn only_the_approved_get_releases_a_pair() -> io::Result<()> {
    let setup = Setup::new()?;
    for allow in [true, false] {
        let mut cmd = setup.cli(&["git-credential", "get"]);
        cmd.env_remove("OXIDEVAULT_CLIENT");
        let mut calls = 0;
        let done = setup.answered(&mut cmd, VALID, |op| {
            calls += 1;
            let Operation::GitCredential { host, path } = op else {
                panic!("unexpected request");
            };
            assert!(host.eq_ignore_ascii_case("git.example.test:8443"));
            assert_eq!(path.as_deref(), Some("team/repo"));
            Some(if allow {
                Ok(ResultBody::Credential {
                    username: Some(Secret::new("demo".into())),
                    password: Secret::new(MARKER.into()),
                })
            } else {
                Err(Code::Denied)
            })
        })?;
        assert_eq!(calls, 1);
        assert_eq!(done.code, Some(0));
        assert!(done.stderr.is_empty());
        if allow {
            assert!(done.stdout == format!("username=demo\npassword={MARKER}\n\n"));
        } else {
            assert!(done.stdout.is_empty());
        }
    }
    Ok(())
}

// @see docs/specs/420-git-helper/spec.md [FR-3] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-REQUEST]
#[test]
fn real_git_can_close_the_helper_pipe_after_the_last_field() -> io::Result<()> {
    let setup = Setup::new()?;
    let mut git = std::process::Command::new("/usr/bin/git");
    git.current_dir(&setup.project)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &setup.project)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CEILING_DIRECTORIES",
            setup.project.parent().expect("isolated root"),
        )
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("OXIDEVAULT_ACCESS_DIR", &setup.root)
        .args([
            "-c",
            "credential.helper=",
            "-c",
            concat!(
                "credential.helper=",
                env!("CARGO_BIN_EXE_oxidevault-cli"),
                " git-credential"
            ),
            "credential",
            "fill",
        ]);
    let done = setup.answered(&mut git, VALID, |op| {
        assert!(matches!(op, Operation::GitCredential { .. }));
        Some(Ok(ResultBody::Credential {
            username: Some(Secret::new("demo".into())),
            password: Secret::new(MARKER.into()),
        }))
    })?;
    assert_eq!(done.code, Some(0));
    assert!(done.stderr.is_empty() && done.stdout.lines().any(|s| s == format!("password={MARKER}")));
    Ok(())
}

// @see docs/specs/420-git-helper/spec.md [FR-3] [FR-4] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-REPLY]
#[test]
fn existing_username_can_complete_a_password_only_response() -> io::Result<()> {
    let setup = Setup::new()?;
    for stored in [None, Some("different")] {
        let mut cmd = setup.cli(&["git-credential", "get"]);
        cmd.env_remove("OXIDEVAULT_CLIENT");
        let done = setup.answered(
            &mut cmd,
            b"protocol=https\nhost=example.test\nusername=demo\n\n",
            |_| {
                Some(Ok(ResultBody::Credential {
                    username: stored.map(|name: &str| Secret::new(name.into())),
                    password: Secret::new(MARKER.into()),
                }))
            },
        )?;
        assert!(done.stderr.is_empty());
        if stored.is_none() {
            assert!(done.stdout == format!("password={MARKER}\n\n"));
        } else {
            assert!(done.stdout.is_empty());
        }
    }
    Ok(())
}

// @see docs/specs/420-git-helper/spec.md [FR-3] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-REQUEST]
#[test]
fn invalid_or_inert_inputs_never_connect() -> io::Result<()> {
    let setup = Setup::new()?;
    for (action, bytes) in [
        ("store", VALID),
        ("erase", VALID),
        ("get", b"protocol=http\nhost=a\n\n"),
        ("get", b"protocol=https\nhost=a\nhost=b\n\n"),
        ("get", b"protocol=https\nhost=a\npath=a\npath=b\n\n"),
        ("get", b"protocol=https\nhost=a\nusername=u\r\n\n"),
        ("get", b"protocol=https\nhost=a\npassword=a\0b\n\n"),
        ("get", b"protocol=https\nhost=a\ninvalid\n\n"),
        ("get", b"protocol=https\n\n"),
        ("get", b"host=a\n\n"),
        ("get", b"protocol=https\nhost=[1::2::3]\n\n"),
        ("get", b"protocol=https\nhost=git.example.test:0443\n\n"),
        (
            "get",
            b"protocol=https\nhost=git.example.test\nusername=a\nusername=b\n\n",
        ),
    ] {
        let done = setup.drive(&mut setup.cli(&["git-credential", action]), bytes, |_| {
            Err(io::Error::other("unexpected connection"))
        })?;
        assert_eq!(done.code, Some(0));
        assert!(done.stdout.is_empty() && done.stderr.is_empty());
    }
    Ok(())
}

// @see docs/specs/420-git-helper/spec.md [FR-3] [FR-4] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-REPLY]
#[test]
fn malformed_response_fields_never_reach_git() -> io::Result<()> {
    let setup = Setup::new()?;
    for (name, password) in [
        ("x\ny", "safe"),
        ("demo", "token\rextra"),
        ("demo", "embedded\0"),
        ("demo", ""),
    ] {
        let mut cmd = setup.cli(&["git-credential", "get"]);
        cmd.env_remove("OXIDEVAULT_CLIENT");
        let mut seen = false;
        let done = setup.answered(&mut cmd, VALID, |_| {
            seen = true;
            Some(Ok(ResultBody::Credential {
                username: Some(Secret::new(name.into())),
                password: Secret::new(password.into()),
            }))
        })?;
        assert!(seen && done.stdout.is_empty() && done.stderr.is_empty());
    }
    Ok(())
}

// @see docs/specs/420-git-helper/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-OVR]
#[test]
fn setup_and_undo_share_only_the_repository_config() -> io::Result<()> {
    use std::path::Path;
    use std::process::Command;
    let root = tempfile::tempdir_in("/private/tmp")?;
    let main = root.path().join("main");
    let linked = root.path().join("linked");
    let global = root.path().join("global");
    let run = |dir: &Path, program: &str, args: &[&str]| {
        Command::new(program)
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", root.path())
            .env("GIT_CONFIG_GLOBAL", &global)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .current_dir(dir)
            .output()
    };
    let git = |dir: &Path, args: &[&str]| -> io::Result<()> {
        let result = run(dir, "/usr/bin/git", args)?;
        assert!(result.status.success(), "fixture Git command failed");
        Ok(())
    };
    let cli = env!("CARGO_BIN_EXE_oxidevault-cli");
    let host = "git.example.test:8443";
    let key = "credential.https://git.example.test:8443.helper";
    git(root.path(), &["init", "--template=", "-b", "main", "main"])?;
    // The system Git on older macOS runners needs a commit before worktree add.
    git(
        &main,
        &[
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=synthetic@example.com",
            "commit",
            "--allow-empty",
            "-m",
            "fixture",
        ],
    )?;
    git(&main, &["worktree", "add", "-b", "topic", "../linked"])?;
    git(&main, &["config", "extensions.worktreeConfig", "true"])?;
    std::fs::write(&global, "[include]\n    path = inherited\n")?;
    std::fs::write(
        root.path().join("inherited"),
        format!("[credential]\n    helper = {MARKER}\n[credential \"https://{host}\"]\n    helper =\n"),
    )?;
    git(&main, &["config", "--add", "credential.helper", MARKER])?;
    git(&main, &["config", "--add", key, MARKER])?;
    git(
        &main,
        &["config", "--add", "credential.https://git.example.test.helper", MARKER],
    )?;
    git(&main, &["worktree", "lock", "../linked"])?;
    let locked = run(&main, cli, &["git-credential", "setup", host])?;
    assert!(!locked.status.success() && locked.stdout.is_empty());
    git(&main, &["worktree", "unlock", "../linked"])?;
    let config = main.join(".git/config");
    let before = std::fs::read(&config)?;
    let plan = run(&linked, cli, &["git-credential", "setup", host])?;
    assert!(plan.status.success() && plan.stderr.is_empty());
    let text = String::from_utf8(plan.stdout).expect("utf8");
    for path in [&config, &linked, &main] {
        assert!(text.contains(path.to_str().expect("utf8")));
    }
    assert!(!text.contains(MARKER));
    assert!(before == std::fs::read(&config)?);
    let commands: Vec<_> = text.lines().filter(|s| s.starts_with("git config ")).collect();
    let helper = format!("{cli} git-credential");
    assert_eq!(
        commands,
        [
            format!("git config --local --add '{key}' ''"),
            format!("git config --local --add '{key}' '{helper}'"),
            format!("git config --local --fixed-value --unset-all '{key}' '{helper}'"),
            format!("git config --local --fixed-value --unset-all '{key}' ''")
        ]
    );
    let diagnose = |dir: &Path, ok: bool| -> io::Result<()> {
        let output = run(dir, cli, &["diagnose", "--git", host])?;
        assert_eq!(output.status.success(), ok);
        assert!(!String::from_utf8_lossy(&output.stderr).contains(MARKER));
        assert!(!String::from_utf8_lossy(&output.stdout).contains(MARKER));
        Ok(())
    };
    diagnose(&main, false)?;
    // A reset inherited from a different file cannot replace our own.
    git(&linked, &["config", "--local", "--add", key, &helper])?;
    diagnose(&main, false)?;
    git(
        &linked,
        &["config", "--local", "--fixed-value", "--unset-all", key, &helper],
    )?;
    git(&linked, &["config", "--local", "--add", key, ""])?;
    diagnose(&linked, false)?;
    git(&linked, &["config", "--local", "--add", key, &helper])?;
    diagnose(&main, true)?;
    diagnose(&linked, true)?;
    git(&linked, &["config", "--worktree", "--add", key, MARKER])?;
    diagnose(&main, false)?;
    diagnose(&linked, false)?;
    git(&linked, &["config", "--worktree", "--unset-all", key])?;
    let later = root.path().join("later");
    std::fs::write(&later, format!("[credential]\n    helper = {MARKER}\n"))?;
    git(
        &main,
        &["config", "--local", "include.path", later.to_str().expect("path")],
    )?;
    diagnose(&linked, false)?;
    git(&main, &["config", "--local", "--unset", "include.path"])?;
    diagnose(&linked, true)?;
    for value in [&helper[..], ""] {
        git(
            &linked,
            &["config", "--local", "--fixed-value", "--unset-all", key, value],
        )?;
    }
    assert!(before == std::fs::read(config)?);
    git(
        &main,
        &["config", "--add", "credential.https://git.helper.username", "fixture"],
    )?;
    git(&main, &["config", "--unset-all", "credential.helper"])?;
    git(&main, &["config", "--add", "credential.helper", MARKER])?;
    let suffix_plan = run(&linked, cli, &["git-credential", "setup", "git.helper"])?;
    assert!(!suffix_plan.status.success() && suffix_plan.stdout.is_empty());
    let unsafe_plan = run(&linked, cli, &["git-credential", "setup", host])?;
    assert!(!unsafe_plan.status.success() && unsafe_plan.stdout.is_empty());
    diagnose(&linked, false)?;
    Ok(())
}

// @see docs/specs/420-git-helper/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-OVR]
#[test]
#[ignore = "requires macOS Git, OpenSSL, Python 3 and an available loopback socket"]
fn https_push_reaches_only_the_bound_helper_and_undo_restores_both_checkouts() -> io::Result<()> {
    let setup = Setup::new()?;
    let mut fixture = std::process::Command::new("/usr/bin/python3");
    fixture.env_clear().env("OXIDEVAULT_ACCESS_DIR", &setup.root).args([
        "-IB",
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/git_https.py"),
        env!("CARGO_BIN_EXE_oxidevault-cli"),
    ]);
    let mut requests = 0;
    let done = setup.answered(&mut fixture, b"", |op| {
        requests += 1;
        assert!(matches!(op,Operation::GitCredential {host,path:None} if host.starts_with("127.0.0.1:")));
        Some(Ok(ResultBody::Credential {
            username: Some(Secret::new("fixture".into())),
            password: Secret::new("fixture-only".into()),
        }))
    })?;
    assert!(!done.stderr.contains("fixture-only") && done.stdout.is_empty());
    assert_eq!(done.code, Some(0), "isolated HTTPS flow failed");
    assert_eq!(requests, 1);
    Ok(())
}
