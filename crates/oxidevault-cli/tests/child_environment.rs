//! Subprocess checks of the environment the terminal binary gives an approved child: the
//! documented baseline, then the template's keys, and nothing else of the caller's. A
//! scripted broker stands in for the desktop. Children record key names, never values.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-5] [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]

#![cfg(target_os = "macos")]

#[path = "../../oxidevault-access/tests/support/scripted_broker.rs"]
mod scripted_broker;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use oxidevault_access::credential;
use oxidevault_access::protocol::{Bearer, BindingState};
use oxidevault_access::transport::LocalListener;

use scripted_broker::{Environment, Script, serve};

/// The documented search path of every child.
const CHILD_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
/// The caller variables a child may keep.
const BASELINE: [&str; 6] = ["HOME", "TMPDIR", "TERM", "LANG", "LC_ALL", "LC_CTYPE"];
/// Stands for a vault field value and for a literal in a template.
const MARKER: &str = "SYNTHETIC_FIELD_MARKER";
const LITERAL: &str = "SYNTHETIC_LITERAL_MARKER";
/// Caller variables that must never reach a child: a credential of another tool, runtime
/// startup settings, a library search path and the client's own settings.
const CALLER_ONLY: [&str; 7] = [
    "OV_TEST_UNRELATED_TOKEN",
    "NODE_OPTIONS",
    "PYTHONSTARTUP",
    "BASH_ENV",
    "DYLD_LIBRARY_PATH",
    "OXIDEVAULT_ACCESS_DIR",
    "OV_TEST_OTHER_SETTING",
];
/// Writes the name of every variable it received to the file named by its first argument.
/// The exit status says whether `PATH` is the value in its second argument. It runs
/// directly, without a shell, because a shell adds variables of its own.
const RECORD_KEYS: &str = "BEGIN { for (key in ENVIRON) print key > ARGV[1]; close(ARGV[1]); \
                           exit (ENVIRON[\"PATH\"] == ARGV[2]) ? 31 : 32 }";

struct Done {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Done {
    fn assert_no_value(&self) {
        for text in [&self.stdout, &self.stderr] {
            assert!(!text.contains(MARKER) && !text.contains(LITERAL));
        }
    }
}

struct Setup {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    project: PathBuf,
    listener: LocalListener,
}

fn bearer() -> String {
    "5c".repeat(32)
}

/// SHA-256 of a synthetic value, as lowercase hex. A child compares digests, so no value
/// is passed as an argument.
fn digest(value: &str) -> io::Result<String> {
    let mut tool = Command::new("/usr/bin/shasum")
        .args(["-a", "256"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    tool.stdin.take().expect("piped input").write_all(value.as_bytes())?;
    let out = tool.wait_with_output()?;
    assert!(out.status.success());
    Ok(String::from_utf8_lossy(&out.stdout)[..64].to_owned())
}

impl Setup {
    /// A paired profile, a listening endpoint and a project whose template declares the
    /// given lines.
    fn new(template: &str) -> io::Result<Self> {
        let tmp = tempfile::tempdir_in("/private/tmp")?;
        let root = tmp.path().join("profile");
        let project = tmp.path().join("project");
        credential::save(&root, &Bearer::new(bearer())?)?;
        fs::create_dir(&project)?;
        fs::write(project.join(".env.oxidevault"), template)?;
        let listener = LocalListener::bind(&root.join("ipc"))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            _tmp: tmp,
            root,
            project,
            listener,
        })
    }

    /// The client started from an empty environment plus `caller`. The caller's search
    /// path differs from the child's fixed one.
    fn cli(&self, args: &[&str], caller: &[(&str, &str)]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_oxidevault-cli"));
        cmd.current_dir(&self.project)
            .env_clear()
            .env("PATH", "/synthetic/caller/bin:/usr/bin:/bin")
            .env("OXIDEVAULT_ACCESS_DIR", &self.root)
            .envs(caller.iter().copied())
            .args(args);
        cmd
    }

    /// A broker that knows the default environment and releases `values` for it.
    fn script(&self, values: &[(&str, &str)]) -> Script {
        Script {
            pairing_use: oxidevault_access::protocol::PairingUse::Person,
            bearer: bearer(),
            project: self.project.to_str().expect("UTF-8 temporary path").to_owned(),
            environments: BTreeMap::from([(
                None,
                Environment {
                    bindings: BTreeMap::from([("synthetic".to_owned(), BindingState::Ready)]),
                    release: Ok(values
                        .iter()
                        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                        .collect()),
                },
            )]),
            show: Ok(()),
            release: oxidevault_access::protocol::Release::Approved,
            projects: Ok(Vec::new()),
        }
    }

    /// Run the client to completion against one script. Returns the operations seen.
    fn drive(&self, cmd: &mut Command, script: &Script) -> io::Result<(Done, Vec<String>)> {
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut seen = Vec::new();
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            match self.listener.accept() {
                Ok(mut stream) => {
                    // Darwin refuses socket options once the client has already closed its end.
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                    seen.extend(serve(&mut stream, script)?);
                }
                Err(err) if err.kind() != ErrorKind::WouldBlock => return Err(err),
                Err(_) => {
                    if child.try_wait()?.is_some() {
                        break;
                    }
                    if Instant::now() >= end {
                        child.kill()?;
                        child.wait()?;
                        return Err(io::Error::other("the client did not finish"));
                    }
                    sleep(Duration::from_millis(5));
                }
            }
        }
        let out = child.wait_with_output()?;
        Ok((
            Done {
                code: out.status.code(),
                stdout: String::from_utf8(out.stdout).expect("UTF-8 output"),
                stderr: String::from_utf8(out.stderr).expect("UTF-8 diagnostics"),
            },
            seen,
        ))
    }

    /// Key names the recording child wrote.
    fn recorded(&self, name: &str) -> io::Result<BTreeSet<String>> {
        Ok(fs::read_to_string(self.project.join(name))?
            .lines()
            .map(str::to_owned)
            .collect())
    }
}

fn set(keys: &[&str]) -> BTreeSet<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

/// Every caller-only variable, with a synthetic value.
fn caller_only() -> Vec<(&'static str, &'static str)> {
    CALLER_ONLY
        .iter()
        .filter(|key| **key != "OXIDEVAULT_ACCESS_DIR")
        .map(|key| (*key, "synthetic-caller-only"))
        .collect()
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-5] [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
#[test]
fn the_child_receives_the_baseline_present_in_the_caller_and_the_template_keys() -> io::Result<()> {
    let setup = Setup::new(&format!("PORT={LITERAL}\nTEST_VALUE={{{{synthetic}}}}\n"))?;
    let script = setup.script(&[("PORT", LITERAL), ("TEST_VALUE", MARKER)]);
    // Each case sets a different part of the baseline in the caller.
    for (name, present) in [
        ("some", &["HOME", "TERM", "LANG"][..]),
        ("all", &BASELINE[..]),
        ("none", &[]),
    ] {
        let mut caller = caller_only();
        // `/synthetic/tmp` is no existing private folder, so the child never gets it.
        caller.extend(present.iter().map(|key| match *key {
            "HOME" => (*key, "/synthetic/planted-home"),
            "TMPDIR" => (*key, "/synthetic/tmp"),
            _ => (*key, "synthetic-baseline"),
        }));
        let run = ["run", "--", "/usr/bin/awk", RECORD_KEYS, name, CHILD_PATH];
        let (done, seen) = setup.drive(&mut setup.cli(&run, &caller), &script)?;
        // 31: the child's search path is the fixed one, not the caller's.
        assert_eq!(done.code, Some(31), "{name}: {}", done.stderr);
        assert_eq!(seen, ["Authenticate", "Launch", "LaunchAck"]);
        done.assert_no_value();

        // HOME always comes from the account database. TMPDIR was refused above.
        let mut expected = set(&["PATH", "PORT", "TEST_VALUE", "HOME"]);
        expected.extend(set(present).into_iter().filter(|key| key != "TMPDIR"));
        let keys = setup.recorded(name)?;
        assert_eq!(keys, expected, "{name}");
        for key in CALLER_ONLY {
            assert!(!keys.contains(key), "{name}: {key} reached the child");
        }
        for key in BASELINE {
            let expected = match key {
                "HOME" => true,
                "TMPDIR" => false,
                _ => present.contains(&key),
            };
            assert_eq!(keys.contains(key), expected, "{name}: {key}");
        }
    }
    Ok(())
}

#[test]
fn template_values_arrive_and_replace_a_baseline_key_of_the_same_name() -> io::Result<()> {
    const TERM_LITERAL: &str = "synthetic-term-literal";
    let setup = Setup::new(&format!(
        "PORT={LITERAL}\nTEST_VALUE={{{{synthetic}}}}\nTERM={TERM_LITERAL}\n"
    ))?;
    let script = setup.script(&[("PORT", LITERAL), ("TEST_VALUE", MARKER), ("TERM", TERM_LITERAL)]);
    // The child compares each value with a digest and reports only through its status.
    // It names its tools by absolute path and through the fixed search path.
    let check = "sum() { printf %s \"$1\" | /usr/bin/shasum -a 256 | cut -c1-64; }\n\
                 test \"$(sum \"$TEST_VALUE\")\" = \"$1\" || exit 41\n\
                 test \"$(sum \"$PORT\")\" = \"$2\" || exit 42\n\
                 test \"$(sum \"$TERM\")\" = \"$3\" || exit 43\n\
                 test \"$(sum \"$HOME\")\" = \"$4\" || exit 44\n\
                 test -z \"${OV_TEST_UNRELATED_TOKEN+set}${NODE_OPTIONS+set}${PYTHONSTARTUP+set}\" || exit 45\n\
                 test \"$PATH\" = \"$5\" || exit 46\n\
                 exit 37";
    let digests = [
        digest(MARKER)?,
        digest(LITERAL)?,
        digest(TERM_LITERAL)?,
        digest(
            oxidevault_access::account::effective_home()
                .and_then(|home| home.into_os_string().into_string().ok())
                .expect("the test user has a home folder")
                .as_str(),
        )?,
    ];
    let mut run = vec!["run", "--", "/bin/sh", "-c", check, "sh"];
    run.extend(digests.iter().map(String::as_str));
    run.push(CHILD_PATH);
    let mut caller = caller_only();
    caller.extend([("HOME", "/synthetic/planted-home"), ("TERM", "caller-term")]);
    let (done, seen) = setup.drive(&mut setup.cli(&run, &caller), &script)?;
    assert_eq!(done.code, Some(37), "{}", done.stderr);
    assert_eq!(seen, ["Authenticate", "Launch", "LaunchAck"]);
    done.assert_no_value();
    Ok(())
}

#[test]
fn a_reserved_template_key_is_refused_before_the_desktop_is_contacted() -> io::Result<()> {
    for key in [
        "PATH",
        "Path",
        "NODE_OPTIONS",
        "PYTHONSTARTUP",
        "ENV",
        "DYLD_INSERT_LIBRARIES",
        "dyld_library_path",
    ] {
        let setup = Setup::new(&format!("TEST_VALUE={{{{synthetic}}}}\n{key}={LITERAL}\n"))?;
        for command in [
            &["run", "--", "/usr/bin/true"][..],
            &["check", "--offline"],
            &["check"],
            &["status"],
            &["setup"],
        ] {
            let out = setup.cli(command, &[]).stdin(Stdio::null()).output()?;
            assert_eq!(out.status.code(), Some(2), "{key} {command:?}");
            let stderr = String::from_utf8(out.stderr).expect("UTF-8 diagnostics");
            assert!(
                stderr.starts_with(&format!(
                    "oxidevault-cli: line 2, key {key}: reserved environment key\n"
                )),
                "{key} {command:?}: {stderr}"
            );
            assert!(!stderr.contains(LITERAL) && out.stdout.is_empty());
            // Nothing was sent: no connection is waiting.
            assert!(matches!(setup.listener.accept(), Err(err) if err.kind() == ErrorKind::WouldBlock));
        }
    }
    Ok(())
}
