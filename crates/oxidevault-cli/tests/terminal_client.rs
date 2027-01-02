//! Subprocess checks of the installed-style terminal binary against a synthetic
//! broker over the OS-verified transport. Desktop consent is tested in the app.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-2] [FR-3] [FR-5] [FR-6] [NFR-1] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-PAIR] [DES-RUN]

#![cfg(target_os = "macos")]

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use oxidevault_access::credential;
use oxidevault_access::protocol::{
    Bearer, BindingState, Code, Operation, Reply, ResultBody, Secret, read_request, write_reply,
};
use oxidevault_access::transport::LocalListener;

struct Setup {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    project: PathBuf,
    listener: LocalListener,
}

impl Setup {
    fn new() -> io::Result<Self> {
        let tmp = tempfile::tempdir_in("/private/tmp")?;
        let root = tmp.path().join("profile");
        let project = tmp.path().join("project");
        credential::save(&root, &Bearer::new("91".repeat(32))?)?;
        fs::create_dir(&project)?;
        fs::write(project.join(".env.oxidevault"), "TEST_VALUE={{synthetic}}\n")?;
        let listener = LocalListener::bind(&root.join("ipc"))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            _tmp: tmp,
            root,
            project,
            listener,
        })
    }

    fn cli(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_oxidevault-cli"));
        cmd.current_dir(&self.project)
            .env("OXIDEVAULT_ACCESS_DIR", &self.root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    fn accept(&self, child: &mut Child) -> io::Result<UnixStream> {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            match self.listener.accept() {
                Ok(stream) => {
                    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
                    return Ok(stream);
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock && Instant::now() < end => {
                    if child.try_wait()?.is_some() {
                        return Err(io::Error::other("client exited before handshake"));
                    }
                    sleep(Duration::from_millis(10));
                }
                Err(err) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(err);
                }
            }
        }
    }

    fn authenticate(&self, child: &mut Child) -> io::Result<UnixStream> {
        let mut stream = self.accept(child)?;
        let req = read_request(&mut stream)?;
        match req.operation() {
            Operation::Authenticate {
                role: oxidevault_access::protocol::Role::Terminal,
                bearer,
                ..
            } => assert_eq!(bearer.expose(), "91".repeat(32)),
            other => panic!("unexpected request {other:?}"),
        }
        write_reply(
            &mut stream,
            &Reply::success(
                req.id(),
                ResultBody::Session {
                    build: "0.2.6+synthetic".into(),
                },
            )?,
        )?;
        Ok(stream)
    }
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-5] [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
#[test]
fn foreground_cli_runs_child_once_and_preserves_exit_code() -> io::Result<()> {
    const MARKER: &str = "ov-terminal-fixture";
    if std::env::var_os("OV_CLI_CHILD_MODE").is_some() {
        assert_eq!(std::env::var("TEST_VALUE").as_deref(), Ok(MARKER));
        fs::write("started", b"once")?;
        std::process::exit(23);
    }
    let setup = Setup::new()?;
    // The child receives none of the caller's variables, so the template selects its mode.
    fs::write(
        setup.project.join(".env.oxidevault"),
        "TEST_VALUE={{synthetic}}\nOV_CLI_CHILD_MODE=1\n",
    )?;
    for allow in [false, true] {
        let mut p = setup
            .cli()
            .args(["run", "--"])
            .arg(std::env::current_exe()?)
            .args(["--exact", "foreground_cli_runs_child_once_and_preserves_exit_code"])
            .env("TEST_VALUE", "older")
            .spawn()?;
        let mut stream = setup.authenticate(&mut p)?;
        let req = read_request(&mut stream)?;
        assert!(
            matches!(req.operation(),Operation::Launch{project,environment:None,..} if Path::new(project)==setup.project)
        );
        if allow {
            write_reply(
                &mut stream,
                &Reply::success(
                    req.id(),
                    ResultBody::Released {
                        pairing_use: oxidevault_access::protocol::PairingUse::Person,
                        env: BTreeMap::from([
                            ("OV_CLI_CHILD_MODE".into(), Secret::new("1".into())),
                            ("TEST_VALUE".into(), Secret::new(MARKER.into())),
                        ]),
                        release: oxidevault_access::protocol::Release::Approved,
                    },
                )?,
            )?;
            let ack = read_request(&mut stream)?;
            assert!(matches!(ack.operation(),Operation::LaunchAck{request} if request==req.id()));
            write_reply(&mut stream, &Reply::success(ack.id(), ResultBody::Authenticated)?)?;
        } else {
            write_reply(&mut stream, &Reply::failure(req.id(), Code::Denied)?)?;
        }
        let out = p.wait_with_output()?;
        assert_eq!(out.status.code(), Some(if allow { 23 } else { 4 }));
        assert!(!String::from_utf8_lossy(&out.stderr).contains(MARKER));
        assert!(!String::from_utf8_lossy(&out.stdout).contains(MARKER));
        assert_eq!(setup.project.join("started").exists(), allow);
    }
    Ok(())
}

#[test]
fn readiness_and_offline_discovery() -> io::Result<()> {
    let setup = Setup::new()?;
    let offline = setup.cli().args(["check", "--offline"]).output()?;
    assert!(offline.status.success());
    assert!(matches!(setup.listener.accept(),Err(e) if e.kind()==ErrorKind::WouldBlock));
    for (state, expected) in [(BindingState::Missing, 3), (BindingState::Ready, 0)] {
        let mut p = setup.cli().arg("check").spawn()?;
        let mut stream = setup.authenticate(&mut p)?;
        let req = read_request(&mut stream)?;
        assert!(
            matches!(req.operation(), Operation::CheckBindings{project,environment:None} if Path::new(project)==setup.project)
        );
        write_reply(
            &mut stream,
            &Reply::success(
                req.id(),
                ResultBody::Bindings {
                    bindings: BTreeMap::from([("synthetic".into(), state)]),
                },
            )?,
        )?;
        assert_eq!(p.wait_with_output()?.status.code(), Some(expected));
    }
    Ok(())
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-PAIR]
#[test]
fn enrollment_persists_bearer_only_after_comparison() -> io::Result<()> {
    let setup = Setup::new()?;
    credential::remove(&setup.root)?;
    let mut p = Command::new("/usr/bin/script")
        .args(["-q", "/dev/null", env!("CARGO_BIN_EXE_oxidevault-cli"), "pair"])
        .current_dir(&setup.project)
        .env("OXIDEVAULT_ACCESS_DIR", &setup.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stream = setup.accept(&mut p)?;
    let first = read_request(&mut stream)?;
    assert!(matches!(
        first.operation(),
        Operation::PairBegin {
            role: oxidevault_access::protocol::Role::Terminal,
            ..
        }
    ));
    write_reply(
        &mut stream,
        &Reply::success(first.id(), ResultBody::PairCode { code: "135790".into() })?,
    )?;
    p.stdin.as_mut().expect("terminal input").write_all(b"135790\n")?;
    let confirmation = read_request(&mut stream)?;
    assert_ne!(first.id(), confirmation.id());
    assert!(matches!(confirmation.operation(),Operation::PairConfirm{code} if code=="135790"));
    let token = "ae".repeat(32);
    write_reply(
        &mut stream,
        &Reply::success(
            confirmation.id(),
            ResultBody::Paired {
                bearer: Bearer::new(token.clone())?,
            },
        )?,
    )?;
    let out = p.wait_with_output()?;
    assert!(out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains(&token));
    assert!(!String::from_utf8_lossy(&out.stderr).contains(&token));
    assert_eq!(credential::load(&setup.root)?.expose(), token);
    Ok(())
}

#[test]
fn python_child_reads_a_real_terminal_and_returns_its_own_status() -> io::Result<()> {
    let setup = Setup::new()?;
    // macOS script(1) creates the terminal. Keep its stdin open until Python exits.
    let code = "import os,sys,pathlib\nassert sys.stdin.isatty() and sys.stdout.isatty()\nassert os.environ['TEST_VALUE'] == 'x' * 13\npathlib.Path('ready').touch()\nsys.exit(17 if input() == 'terminal-line' else 9)";
    let mut child = Command::new("/usr/bin/script")
        .args([
            "-q",
            "/dev/null",
            env!("CARGO_BIN_EXE_oxidevault-cli"),
            "run",
            "--",
            "/usr/bin/python3",
            "-c",
            code,
        ])
        .current_dir(&setup.project)
        .env("OXIDEVAULT_ACCESS_DIR", &setup.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().expect("piped terminal input");
    let mut stream = setup.authenticate(&mut child)?;
    let req = read_request(&mut stream)?;
    assert!(matches!(req.operation(),Operation::Launch{argv,..} if argv == &["-c",code]));
    write_reply(
        &mut stream,
        &Reply::success(
            req.id(),
            ResultBody::Released {
                pairing_use: oxidevault_access::protocol::PairingUse::Person,
                env: BTreeMap::from([("TEST_VALUE".into(), Secret::new("x".repeat(13)))]),
                release: oxidevault_access::protocol::Release::Approved,
            },
        )?,
    )?;
    let ack = read_request(&mut stream)?;
    assert!(matches!(ack.operation(),Operation::LaunchAck{request} if request==req.id()));
    write_reply(&mut stream, &Reply::success(ack.id(), ResultBody::Authenticated)?)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    while !setup.project.join("ready").try_exists()? {
        if child.try_wait()?.is_some() || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("Python did not receive the prepared terminal"));
        }
        sleep(Duration::from_millis(20));
    }
    input.write_all(b"terminal-line\n")?;
    input.flush()?;
    let out = child.wait_with_output()?;
    drop(input);
    assert_eq!(out.status.code(), Some(17));
    assert!(!String::from_utf8_lossy(&out.stdout).contains(&"x".repeat(13)));
    Ok(())
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-5] [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
#[test]
fn an_acknowledged_release_still_refuses_an_implicit_shell_or_replaced_project() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    for swap_project in [false, true] {
        let setup = Setup::new()?;
        let replacement = setup.root.join("alternate");
        fs::create_dir(&replacement)?;
        // Retain the same declared template inode on either side of the directory swap.
        fs::hard_link(
            setup.project.join(".env.oxidevault"),
            replacement.join(".env.oxidevault"),
        )?;
        let raw = setup.root.join("text-command");
        fs::write(&raw, "exit 24\n")?;
        fs::set_permissions(&raw, fs::Permissions::from_mode(0o700))?;
        let program = if swap_project { Path::new("/usr/bin/true") } else { &raw };
        let mut child = setup.cli().args(["run", "--"]).arg(program).spawn()?;
        let mut stream = setup.authenticate(&mut child)?;
        let launch = read_request(&mut stream)?;
        assert!(matches!(launch.operation(), Operation::Launch { .. }));
        write_reply(
            &mut stream,
            &Reply::success(
                launch.id(),
                ResultBody::Released {
                    pairing_use: oxidevault_access::protocol::PairingUse::Person,
                    env: BTreeMap::from([("TEST_VALUE".into(), Secret::new("SYNTHETIC_LOCAL_MARKER".into()))]),
                    release: oxidevault_access::protocol::Release::Approved,
                },
            )?,
        )?;
        let receipt = read_request(&mut stream)?;
        assert!(matches!(receipt.operation(),Operation::LaunchAck{request} if request==launch.id()));
        if swap_project {
            fs::rename(&setup.project, setup.root.join("previous"))?;
            fs::rename(&replacement, &setup.project)?;
        }
        write_reply(&mut stream, &Reply::success(receipt.id(), ResultBody::Authenticated)?)?;
        let failure = read_request(&mut stream)?;
        assert!(matches!(failure.operation(),Operation::LaunchFailed{request} if request==launch.id()));
        write_reply(&mut stream, &Reply::success(failure.id(), ResultBody::Authenticated)?)?;
        let out = child.wait_with_output()?;
        assert_eq!(out.status.code(), Some(if swap_project { 4 } else { 5 }));
        assert!(out.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&out.stderr).contains("SYNTHETIC_LOCAL_MARKER"));
    }
    Ok(())
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-PAIR]
/// Two sessions under their own `OXIDEVAULT_CLIENT` present their own token files, never
/// the default one or each other's. A desktop that holds its eight requests answers `busy`,
/// and the terminal says what the limit is.
///
#[test]
fn each_labelled_session_presents_its_own_token_and_a_full_desktop_names_the_limit() -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;

    let setup = Setup::new()?;
    let clients = setup.root.join("clients");
    fs::DirBuilder::new().mode(0o700).create(&clients)?;
    let sessions = [("editor-1", "a2".repeat(32)), ("editor-2", "b3".repeat(32))];
    for (label, token) in &sessions {
        credential::save(&clients.join(label), &Bearer::new(token.clone())?)?;
    }
    for (label, token) in &sessions {
        let mut p = setup
            .cli()
            .env("OXIDEVAULT_CLIENT", label)
            .args(["run", "--", "/usr/bin/true"])
            .spawn()?;
        let mut stream = setup.accept(&mut p)?;
        let req = read_request(&mut stream)?;
        let Operation::Authenticate { bearer, .. } = req.operation() else {
            panic!("unexpected request {:?}", req.operation());
        };
        assert!(bearer.expose() == token, "{label} presented another session's token");
        write_reply(
            &mut stream,
            &Reply::success(
                req.id(),
                ResultBody::Session {
                    build: "0.2.6+synthetic".into(),
                },
            )?,
        )?;
        let req = read_request(&mut stream)?;
        assert!(matches!(req.operation(), Operation::Launch { .. }));
        write_reply(&mut stream, &Reply::failure(req.id(), Code::Busy)?)?;
        let out = p.wait_with_output()?;
        assert_eq!(out.status.code(), Some(3));
        assert!(out.stdout.is_empty());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.ends_with(
                "oxidevault-cli: busy\nNext: answer a waiting request in OxideVault, then run this again. It holds one\n      \
                 request per client and eight in total.\n"
            ),
            "{stderr}"
        );
        assert!(!stderr.contains(token.as_str()), "a token reached the terminal");
    }
    Ok(())
}
