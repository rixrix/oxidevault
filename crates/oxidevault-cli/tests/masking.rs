//! `run` as a parent that filters output: what is masked, what the child is given, how
//! signals and statuses pass, and what happens when output cannot be written. The real
//! program runs against a scripted desktop, on pipes and on a pseudo-terminal. Every value
//! is synthetic.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-MASK]

#![cfg(target_os = "macos")]

use std::collections::BTreeMap;
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::process::Command;
use std::time::{Duration, Instant};

use oxidevault_access::protocol::{Code, Masking, Operation, PairingUse, Release, ResultBody, Secret};

#[path = "fixtures/harness.rs"]
#[allow(dead_code, reason = "each test file uses part of the shared harness")]
mod harness;

use harness::{Done, LITERAL, MARKER, Setup};

const PLAIN: &[&str] = &[];
/// Gives the client a terminal on all three streams.
const TERMINAL: &[&str] = &["/usr/bin/script", "-q", "/dev/null"];

const INT: i32 = 2;
const KILL: i32 = 9;
const SEGV: i32 = 11;
const PIPE: i32 = 13;
const TERM: i32 = 15;

/// What one run did and what the desktop saw of it.
struct Ran {
    done: Done,
    /// The level each launch request stated.
    stated: Vec<Masking>,
    /// Whether the client reported that nothing started.
    start_failed: bool,
}

/// `run` with `options`, started through `wrapper`, for a pairing of this use.
fn command(setup: &Setup, wrapper: &[&str], options: &[&str], child: &[&str]) -> Command {
    let own = setup.cli(&[]);
    let mut all: Vec<&str> = wrapper.to_vec();
    all.push(own.get_program().to_str().expect("UTF-8 program"));
    all.push("run");
    all.extend(options);
    all.push("--");
    all.extend(child);
    let mut cmd = Command::new(all[0]);
    cmd.current_dir(&setup.project)
        .env("OXIDEVAULT_ACCESS_DIR", &setup.root)
        .env("TZ", "UTC")
        .args(&all[1..]);
    cmd
}

fn run_as(
    setup: &Setup,
    pairing_use: PairingUse,
    wrapper: &[&str],
    options: &[&str],
    child: &[&str],
) -> io::Result<Ran> {
    run_with(setup, pairing_use, wrapper, options, child, LITERAL)
}

/// As [`run_as`], and the desktop releases `port` for the key `PORT`.
fn run_with(
    setup: &Setup,
    pairing_use: PairingUse,
    wrapper: &[&str],
    options: &[&str],
    child: &[&str],
    port: &str,
) -> io::Result<Ran> {
    let (mut stated, mut start_failed) = (Vec::new(), false);
    let done = setup.answered(&mut command(setup, wrapper, options, child), b"", |op| {
        Some(Ok(match op {
            Operation::Launch { masking, .. } => {
                stated.push(*masking);
                ResultBody::Released {
                    env: BTreeMap::from([
                        ("PORT".to_owned(), Secret::new(port.into())),
                        ("TEST_VALUE".to_owned(), Secret::new(MARKER.into())),
                    ]),
                    release: Release::Approved,
                    pairing_use,
                }
            }
            Operation::LaunchFailed { .. } => {
                start_failed = true;
                ResultBody::Authenticated
            }
            _ => ResultBody::Authenticated,
        }))
    })?;
    Ok(Ran {
        done,
        stated,
        start_failed,
    })
}

fn person(setup: &Setup, options: &[&str], script: &str) -> io::Result<Ran> {
    run_as(setup, PairingUse::Person, PLAIN, options, &["/bin/sh", "-c", script])
}

fn agent(setup: &Setup, script: &str) -> io::Result<Ran> {
    run_as(setup, PairingUse::Agent, PLAIN, &[], &["/bin/sh", "-c", script])
}

/// A redirection by the calling shell, before the client starts.
fn redirected(line: &str) -> [&str; 4] {
    ["/bin/sh", "-c", line, "sh"]
}

const EVERY_FORM: &str = r#"
printf '%s\n' "raw $TEST_VALUE" "literal $PORT"
printf 'split '; for part in SYNTH ETIC_FI ELD_MARKER; do printf %s "$part"; sleep 0.05; done; echo
printf 'base64 '; printf %s "$TEST_VALUE" | /usr/bin/base64
printf 'hex '; printf %s "$TEST_VALUE" | /usr/bin/xxd -p
/bin/sh -c 'echo "grandchild $TEST_VALUE" >&2'
"#;

#[test]
fn a_captured_value_is_masked_in_each_form_and_a_literal_is_not() -> io::Result<()> {
    let setup = Setup::new()?;
    for pairing_use in [PairingUse::Person, PairingUse::Agent] {
        let ran = run_as(&setup, pairing_use, PLAIN, &[], &["/bin/sh", "-c", EVERY_FORM])?;
        assert_eq!(ran.done.code, Some(0));
        assert_eq!(ran.stated, [Masking::Captured]);
        assert_eq!(
            ran.done.stdout,
            format!("raw [masked]\nliteral {LITERAL}\nsplit [masked]\nbase64 [masked]\nhex [masked]\n")
        );
        assert!(ran.done.stderr.ends_with("grandchild [masked]\n"));
        assert!(!ran.done.stderr.contains(MARKER));
    }
    Ok(())
}

/// The two pipelines of the pilot's positive control, which encode every byte.
const EVERY_BYTE: &str = r#"
bytes() { printf %s "$TEST_VALUE" | /usr/bin/od -An -v -tx1 | /usr/bin/tr -d '\n'; }
printf 'percent %s\n' "$(bytes | /usr/bin/sed 's/  */%/g; s/%$//')"
printf 'json %s\n' "$(bytes | /usr/bin/sed 's/  */\\u00/g; s/\\u00$//')"
printf 'PERCENT %s\n' "$(bytes | /usr/bin/tr a-f A-F | /usr/bin/sed 's/  */%/g; s/%$//')"
"#;

#[test]
fn a_value_with_every_byte_encoded_is_masked() -> io::Result<()> {
    let setup = Setup::new()?;
    for pairing_use in [PairingUse::Person, PairingUse::Agent] {
        let ran = run_as(&setup, pairing_use, PLAIN, &[], &["/bin/sh", "-c", EVERY_BYTE])?;
        assert_eq!(ran.done.code, Some(0));
        assert_eq!(ran.done.stdout, "percent [masked]\njson [masked]\nPERCENT [masked]\n");
    }
    Ok(())
}

/// The template that this client read says that `PORT` is a literal. The desktop read the
/// file later and released a vault value for that key, as after a replaced template.
#[test]
fn a_released_value_that_is_not_the_templates_literal_is_masked() -> io::Result<()> {
    const SWAPPED: &str = "SYNTHETIC_SWAPPED_VALUE";
    let setup = Setup::new()?;
    let child = ["/bin/sh", "-c", r#"echo "port $PORT"; echo "port $PORT" >&2"#];
    for pairing_use in [PairingUse::Person, PairingUse::Agent] {
        let ran = run_with(&setup, pairing_use, PLAIN, &[], &child, SWAPPED)?;
        assert_eq!(ran.done.stdout, "port [masked]\n");
        assert!(ran.done.stderr.ends_with("port [masked]\n") && !ran.done.stderr.contains(SWAPPED));
        // The literal of the template is in a project file already and stays readable.
        let ran = run_with(&setup, pairing_use, PLAIN, &[], &child, LITERAL)?;
        assert_eq!(ran.done.stdout, format!("port {LITERAL}\n"));
    }
    Ok(())
}

#[test]
fn the_level_is_stated_from_the_streams_and_the_options() -> io::Result<()> {
    let setup = Setup::new()?;
    let script = r#"echo "out $TEST_VALUE"; echo "err $TEST_VALUE" >&2"#;
    let child = ["/bin/sh", "-c", script];
    let on_terminal = |line: &'static str| [TERMINAL, &redirected(line)].concat();
    let person = |wrapper: &[&str], options: &[&str]| run_as(&setup, PairingUse::Person, wrapper, options, &child);

    // A person's terminal is unchanged, and so is an unmasked run.
    let ran = person(TERMINAL, &[])?;
    assert_eq!(ran.stated, [Masking::Terminal]);
    assert!(ran.done.stdout.contains(&format!("out {MARKER}")) && ran.done.stdout.contains(&format!("err {MARKER}")));
    let ran = person(PLAIN, &["--no-mask"])?;
    assert_eq!(ran.stated, [Masking::Off]);
    assert_eq!(ran.done.stdout, format!("out {MARKER}\n"));
    assert!(ran.done.stderr.ends_with(&format!("err {MARKER}\n")));

    // Only the captured stream is masked.
    let ran = person(&on_terminal("exec \"$@\" 2>err.txt"), &[])?;
    assert_eq!(ran.stated, [Masking::Stderr]);
    assert!(ran.done.stdout.contains(&format!("out {MARKER}")));
    let err = fs::read_to_string(setup.project.join("err.txt"))?;
    assert!(err.ends_with("err [masked]\n") && !err.contains(MARKER));
    let ran = person(&on_terminal("exec \"$@\" >out.txt"), &[])?;
    assert_eq!(ran.stated, [Masking::Stdout]);
    assert!(ran.done.stdout.contains(&format!("err {MARKER}")));
    assert_eq!(fs::read_to_string(setup.project.join("out.txt"))?, "out [masked]\n");

    // Everything is masked on a terminal too, when it is asked for or the pairing is an agent's.
    let asked = person(TERMINAL, &["--mask"])?;
    assert_eq!(asked.stated, [Masking::Full]);
    let ruled = run_as(&setup, PairingUse::Agent, TERMINAL, &[], &child)?;
    assert_eq!(ruled.stated, [Masking::Terminal]);
    for ran in [asked, ruled] {
        assert!(ran.done.stdout.contains("out [masked]") && ran.done.stdout.contains("err [masked]"));
        assert!(!ran.done.stdout.contains(MARKER));
    }
    Ok(())
}

#[test]
fn a_detached_child_has_no_terminal_and_no_other_descriptor() -> io::Result<()> {
    const LOOK: &str = r#"
for stream in 0 1 2; do test -t $stream && echo "terminal $stream"; done
(: </dev/tty) 2>/dev/null && echo "controlling terminal"
(: <&9) 2>/dev/null && echo "descriptor 9"
read line && echo "input $line"
echo looked"#;
    let setup = Setup::new()?;
    fs::write(setup.project.join("held"), "held\n")?;
    let holding = [TERMINAL, &redirected("exec 9<held; exec \"$@\"")].concat();
    let look = ["/bin/sh", "-c", LOOK];
    let seen = |pairing_use, options: &[&str]| -> io::Result<String> {
        Ok(run_as(&setup, pairing_use, &holding, options, &look)?.done.stdout)
    };
    for stdout in [seen(PairingUse::Agent, &[])?, seen(PairingUse::Person, &["--mask"])?] {
        assert!(stdout.contains("looked"));
        for absent in ["terminal", "descriptor", "input"] {
            assert!(!stdout.contains(absent), "{stdout}");
        }
    }
    // The same command of a person keeps all of them, so the look above can find them. Its
    // input is the open terminal, so it does not read.
    let look = ["/bin/sh", "-c", &LOOK.replace("read line", "false")];
    let ran = run_as(&setup, PairingUse::Person, &holding, &[], &look)?;
    for present in [
        "terminal 0",
        "terminal 1",
        "terminal 2",
        "controlling terminal",
        "descriptor 9",
    ] {
        assert!(ran.done.stdout.contains(present), "{present}: {}", ran.done.stdout);
    }
    // Input that is not a terminal still reaches a detached child.
    let input = redirected("exec \"$@\" <held");
    let ran = run_as(&setup, PairingUse::Agent, &input, &[], &["/bin/cat"])?;
    assert_eq!(ran.done.stdout, "held\n");
    Ok(())
}

#[test]
fn statuses_and_signals_of_the_child_pass_through() -> io::Result<()> {
    let setup = Setup::new()?;
    for (script, code, signal) in [
        ("exit 0", Some(0), None),
        ("exit 1", Some(1), None),
        ("exit 127", Some(127), None),
        ("kill -TERM $$", None, Some(TERM)),
        ("kill -INT $$", None, Some(INT)),
        // The client leaves no crash report of its own for these.
        ("kill -KILL $$", Some(128 + KILL), None),
        ("kill -SEGV $$", Some(128 + SEGV), None),
        // The default action, although this process's runtime ignores a broken pipe.
        ("kill -PIPE $$; echo survived", Some(128 + PIPE), None),
    ] {
        for ran in [
            person(&setup, &[], script)?,
            agent(&setup, script)?,
            person(&setup, &["--mask"], script)?,
        ] {
            assert_eq!((ran.done.code, ran.done.signal), (code, signal), "{script}");
            assert_eq!(ran.done.stdout, "", "{script}");
        }
    }
    Ok(())
}

#[test]
fn a_signal_to_the_client_reaches_the_child() -> io::Result<()> {
    // The child asks its parent, the client, and ends only when the signal comes back.
    let script = |name: &str| {
        format!(
            "trap 'echo got {name}; exit 9' {name}; kill -{name} $PPID; n=0; \
             while [ $n -lt 30 ]; do sleep 0.1; n=$((n+1)); done; echo never"
        )
    };
    let setup = Setup::new()?;
    for name in ["TERM", "HUP", "INT", "QUIT"] {
        let ran = agent(&setup, &script(name))?;
        assert_eq!(
            (ran.done.code, ran.done.stdout.as_str()),
            (Some(9), format!("got {name}\n").as_str())
        );
    }
    for name in ["TERM", "HUP"] {
        let ran = person(&setup, &[], &script(name))?;
        assert_eq!(
            (ran.done.code, ran.done.stdout.as_str()),
            (Some(9), format!("got {name}\n").as_str())
        );
    }
    Ok(())
}

/// An attached child shares the terminal's foreground group with the client, and Ctrl-C
/// reaches both. Only then does the client send no second interrupt.
#[test]
fn an_interrupt_is_passed_on_unless_the_terminal_sent_it_to_both() -> io::Result<()> {
    let script = "trap 'echo got INT; exit 9' INT; kill -INT $PPID; n=0; \
                  while [ $n -lt 30 ]; do sleep 0.1; n=$((n+1)); done; echo never";
    let child = ["/bin/sh", "-c", script];
    let setup = Setup::new()?;
    let out = || fs::read_to_string(setup.project.join("out.txt"));
    // In the foreground of a terminal the interrupt may be the terminal's own.
    let foreground = [TERMINAL, &redirected("exec \"$@\" >out.txt 2>err.txt")].concat();
    run_as(&setup, PairingUse::Person, &foreground, &[], &child)?;
    assert_eq!(out()?, "never\n");
    // In a background job no key press reaches the client, so the signal was sent to it alone.
    let background = [
        TERMINAL,
        &["/bin/sh", "-c", "set -m; \"$@\" >out.txt 2>err.txt & wait", "sh"],
    ]
    .concat();
    run_as(&setup, PairingUse::Person, &background, &[], &child)?;
    assert_eq!(out()?, "got INT\n");
    Ok(())
}

/// A background process writes without end and nobody reads the client's output. The client
/// still ends about two seconds after the command.
#[test]
fn a_reader_that_stops_reading_does_not_delay_the_end() -> io::Result<()> {
    let setup = Setup::new()?;
    let script = "(while echo \"more $TEST_VALUE\"; do :; done) & : >child-ended; echo now";
    let wrapper = [
        "/bin/sh",
        "-c",
        "{ \"$@\"; echo $? >client-ended; } | { sleep 7; /bin/cat >/dev/null; }",
        "sh",
    ];
    for pairing_use in [PairingUse::Person, PairingUse::Agent] {
        run_as(&setup, pairing_use, &wrapper, &[], &["/bin/sh", "-c", script])?;
        let at = |name: &str| fs::metadata(setup.project.join(name))?.modified();
        let took = at("client-ended")?
            .duration_since(at("child-ended")?)
            .expect("the client ends after the command");
        assert!(took < Duration::from_millis(2600), "{took:?}");
        // The status is the command's own.
        assert_eq!(fs::read_to_string(setup.project.join("client-ended"))?, "0\n");
        for name in ["child-ended", "client-ended"] {
            fs::remove_file(setup.project.join(name))?;
        }
    }
    Ok(())
}

/// Whether a process of this number is still there. A process that was ended and not yet
/// waited for by its parent counts as gone only once it is.
fn alive(pid: &str) -> bool {
    let pid = pid.parse::<i32>().expect("fixture process number");
    assert!(pid > 1, "expected one fixture process");
    match nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None) {
        Ok(()) => true,
        Err(nix::errno::Errno::ESRCH) => false,
        Err(error) => panic!("could not check fixture process: {error}"),
    }
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-MASK]
/// A successful supervised request still has one approval, preserves the exit
/// status and keeps both streams masked.
#[test]
fn a_supervised_agent_run_masks_both_streams_and_preserves_status() -> io::Result<()> {
    let setup = Setup::new()?;
    let script = r#"echo "out $TEST_VALUE"; echo "err $TEST_VALUE" >&2; exit 23"#;
    let ran = run_as(
        &setup,
        PairingUse::Agent,
        PLAIN,
        &["--mask"],
        &["/bin/sh", "-c", script],
    )?;
    assert_eq!(ran.stated, [Masking::Full]);
    assert_eq!(ran.done.code, Some(23));
    assert_eq!(ran.done.stdout, "out [masked]\n");
    assert!(ran.done.stderr.ends_with("err [masked]\n"));
    ran.done.assert_no_value();
    Ok(())
}

/// Losing the launcher before approval closes the pending request. The broker
/// keeps its end open until it sees EOF, so its own disconnect cannot cause a pass.
#[test]
fn losing_the_launcher_cancels_the_pending_request() -> io::Result<()> {
    use oxidevault_access::protocol::{Reply, read_request, write_reply};
    use std::io::Read as _;

    let setup = Setup::new()?;
    let wrapper = redirected(r#"echo $$ >pid; exec "$@""#);
    let mut cmd = command(&setup, &wrapper, &["--mask"], &["/usr/bin/touch", "started"]);
    let mut cancelled = false;
    let done = setup.drive(&mut cmd, b"", |stream| {
        let login = read_request(stream)?;
        assert!(matches!(login.operation(), Operation::Authenticate { .. }));
        write_reply(stream, &Reply::success(login.id(), harness::session())?)?;
        let request = read_request(stream)?;
        assert!(matches!(request.operation(), Operation::Launch { .. }));
        let pid = fs::read_to_string(setup.project.join("pid"))?;
        let sent = Command::new("/bin/kill").args(["-KILL", pid.trim()]).status()?;
        assert!(sent.success());
        stream.set_read_timeout(Some(Duration::from_secs(4)))?;
        assert_eq!(stream.read(&mut [0])?, 0);
        cancelled = true;
        Ok(())
    })?;
    assert!(cancelled);
    assert_eq!(done.signal, Some(KILL));
    assert!(!setup.project.join("started").exists());
    done.assert_no_value();
    Ok(())
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-MASK]
/// A host can kill the CLI without letting it forward a signal. Neither member of
/// this group writes output or accepts TERM. Both have their own finite safety bound.
#[test]
fn a_killed_masked_launcher_leaves_no_silent_group() -> io::Result<()> {
    let setup = Setup::new()?;
    let wrapper = [
        "/bin/sh",
        "-c",
        r#"
        "$@" &
        launcher=$!
        n=0
        while [ "$n" -lt 100 ]; do
            n=$((n+1))
            if [ -s ready ] && [ -s leader ] && [ -s leaf ]; then
                touch stopped
                kill -KILL "$launcher" || exit 2
                wait "$launcher"
                exit 0
            fi
            /bin/sleep 0.05
        done
        exit 1
    "#,
        "fixture",
    ];
    let script = r#"
        trap '' TERM
        echo $$ >leader
        (trap '' TERM; echo ready >ready; exec /bin/sleep 9) &
        echo $! >leaf
        exec /bin/sleep 9
    "#;
    let ran = run_as(
        &setup,
        PairingUse::Agent,
        &wrapper,
        &["--mask"],
        &["/bin/sh", "-c", script],
    )?;
    ran.done.assert_no_value();
    assert_eq!(ran.done.code, Some(0));
    let since = fs::metadata(setup.project.join("stopped"))?.modified()?;
    let leader = fs::read_to_string(setup.project.join("leader"))?;
    let leaf = fs::read_to_string(setup.project.join("leaf"))?;
    while alive(leader.trim()) || alive(leaf.trim()) {
        assert!(
            since.elapsed().expect("clock") < Duration::from_secs(5),
            "silent group survived"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        since.elapsed().expect("clock") < Duration::from_secs(5),
        "cleanup exceeded deadline"
    );
    Ok(())
}

/// Output cannot be written. The command itself ends at once, and a process that it left in
/// its group ignores the request to end. An agent's command has a group of its own, and all
/// of it is ended.
#[test]
fn a_process_left_in_the_commands_group_is_ended_when_output_fails() -> io::Result<()> {
    let setup = Setup::new()?;
    let script = "(trap '' TERM; exec >/dev/null 2>&1; while :; do /bin/sleep 0.2; done) & \
                  echo $! >left; echo \"first $TEST_VALUE\"; exit 0";
    let wrapper = redirected("exec \"$@\" 1</dev/null");
    let begun = Instant::now();
    let ran = run_as(&setup, PairingUse::Agent, &wrapper, &[], &["/bin/sh", "-c", script])?;
    let left = fs::read_to_string(setup.project.join("left"))?;
    let left = left.trim();
    let mut gone = false;
    for _ in 0..20 {
        gone = !alive(left);
        if gone {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if !gone {
        let _ = Command::new("/bin/kill").args(["-KILL", left]).status();
    }
    assert!(gone, "process {left} outlived the client");
    assert_eq!(ran.done.code, Some(5));
    ran.done.assert_no_value();
    assert!(begun.elapsed() < Duration::from_secs(8), "{:?}", begun.elapsed());
    Ok(())
}

/// Output cannot be written, and the client is told to end while it still owes the forced
/// end of the command's group. The process that the command left there ignores a request to
/// end and ends by itself after half a minute. It must not outlive the client: when the
/// command had ended, while it still runs, and when the client is told twice.
#[test]
fn a_client_that_is_told_to_end_still_ends_the_commands_group() -> io::Result<()> {
    let setup = Setup::new()?;
    let wrapper = redirected("exec \"$@\" 1</dev/null");
    // The process left behind signals the client, its parent's parent, after `signals`.
    let left = |signals: &str| {
        format!(
            "client=$PPID; (trap '' TERM; exec >/dev/null 2>&1; {signals}; \
             n=0; while [ $n -lt 150 ]; do /bin/sleep 0.2; n=$((n+1)); done) & echo $! >left; \
             echo \"first $TEST_VALUE\""
        )
    };
    let once = "/bin/sleep 0.5; /bin/kill -TERM $client";
    let twice = "/bin/sleep 0.4; /bin/kill -TERM $client; /bin/sleep 0.2; /bin/kill -TERM $client";
    for (name, script) in [
        ("the command had ended", format!("{}; exit 0", left(once))),
        ("told twice", format!("{}; exit 0", left(twice))),
        (
            "interrupt",
            format!("{}; exit 0", left("/bin/sleep 0.5; /bin/kill -INT $client")),
        ),
        (
            "the command still runs",
            format!("trap '' TERM; {}; exec /bin/sleep 30", left(once)),
        ),
    ] {
        let begun = Instant::now();
        let ran = run_as(&setup, PairingUse::Agent, &wrapper, &[], &["/bin/sh", "-c", &script])?;
        let process = fs::read_to_string(setup.project.join("left"))?;
        let process = process.trim();
        let mut gone = false;
        for _ in 0..20 {
            gone = !alive(process);
            if gone {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !gone {
            let _ = Command::new("/bin/kill").args(["-KILL", process]).status();
        }
        assert!(gone, "{name}: process {process} outlived the client");
        // It ends as told, or with the status of output that failed. Never with success.
        assert!(
            ran.done.code == Some(5) || ran.done.signal.is_some(),
            "{name}: {:?} {:?}",
            ran.done.code,
            ran.done.signal
        );
        ran.done.assert_no_value();
        assert!(
            begun.elapsed() < Duration::from_secs(8),
            "{name}: {:?}",
            begun.elapsed()
        );
    }
    Ok(())
}

/// Wait up to a second for a process to be gone, and end it when it is not, so a failing
/// test leaves nothing running.
fn gone_soon(pid: &str) -> bool {
    for _ in 0..20 {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = Command::new("/bin/kill").args(["-KILL", pid]).status();
    false
}

/// A process that runs for half a minute and writes its number to `left`. `before` runs in
/// it first, and the command goes on only when it has had the time to.
fn leaves(before: &str) -> String {
    format!(
        "({before}; n=0; while [ $n -lt 150 ]; do /bin/sleep 0.2; n=$((n+1)); done) & echo $! >left; \
         /bin/sleep 0.3; echo \"first $TEST_VALUE\""
    )
}

/// An agent's command ends by itself and leaves a process in its group. Output did not fail
/// and nobody told the client to end. The process holds the released values, so it ends
/// with the command: whether the command succeeded, whether the process still holds the
/// command's streams, and whether it honours a request to end. The command's own status and
/// output stay as they were.
#[test]
fn a_process_left_in_an_agents_group_ends_with_the_command() -> io::Result<()> {
    let setup = Setup::new()?;
    let quiet = "exec >/dev/null 2>&1";
    for (name, script, code, least, most) in [
        (
            "quiet",
            format!("{}; : >command-ended; exit 0", leaves(quiet)),
            0,
            0,
            1500,
        ),
        (
            "the command failed",
            format!("{}; : >command-ended; exit 3", leaves(quiet)),
            3,
            0,
            1500,
        ),
        (
            "holds the streams",
            format!("{}; : >command-ended; exit 0", leaves(":")),
            0,
            0,
            1500,
        ),
        (
            "quiet and ignores the request",
            format!(
                "{}; : >command-ended; exit 0",
                leaves("trap '' TERM; exec >/dev/null 2>&1")
            ),
            0,
            1700,
            4000,
        ),
        (
            "holds the streams and ignores the request",
            format!("{}; : >command-ended; exit 4", leaves("trap '' TERM")),
            4,
            1700,
            4000,
        ),
    ] {
        let ran = agent(&setup, &script)?;
        // From the end of the command, so a slow start of the programs does not count.
        let ended = fs::metadata(setup.project.join("command-ended"))?.modified()?;
        let took = setup
            .ended
            .get()
            .expect("the client ended")
            .duration_since(ended)
            .unwrap_or_default();
        let left = fs::read_to_string(setup.project.join("left"))?;
        assert!(
            gone_soon(left.trim()),
            "{name}: process {} outlived the client",
            left.trim()
        );
        assert_eq!(ran.done.code, Some(code), "{name}");
        assert_eq!(ran.done.stdout, "first [masked]\n", "{name}");
        ran.done.assert_no_value();
        assert!(
            took >= Duration::from_millis(least) && took < Duration::from_millis(most),
            "{name}: {took:?}"
        );
    }
    Ok(())
}

/// The command has ended, and the client cannot write the rest of its output because the
/// reader reads nothing for a while. What the command left in its group closed both streams
/// and ignores the request to end. It is ended after 2 seconds all the same and not when the
/// reader goes on, and the reader still gets all output and the command's status.
///
/// The times are those of files, so a slow start of the programs does not count: when the
/// command ended, the last sign of life of the process, and when the reader began to read.
#[test]
fn a_blocked_reader_does_not_delay_the_end_of_what_a_command_left() -> io::Result<()> {
    let setup = Setup::new()?;
    // The reader begins 5 seconds after the command has ended.
    let wrapper = [
        "/bin/sh",
        "-c",
        "{ \"$@\" 2>err.txt; echo $? >client-ended; } | { \
         while ! [ -e command-ended ]; do /bin/sleep 0.1; done; /bin/sleep 5; \
         : >reads; /bin/cat >out.txt; }",
        "sh",
    ];
    // More than one pipe holds, and little enough for the command to end by itself.
    let script = "(trap '' TERM; exec >/dev/null 2>&1; n=0; \
                  while [ $n -lt 150 ]; do echo >alive; /bin/sleep 0.1; n=$((n+1)); done) & \
                  echo $! >left; \
                  /usr/bin/head -c 70000 /dev/zero | /usr/bin/tr '\\0' x; echo; echo \"end $TEST_VALUE\"; \
                  : >command-ended; exit 3";
    for (pairing_use, options) in [(PairingUse::Agent, PLAIN), (PairingUse::Person, &["--mask"][..])] {
        run_as(&setup, pairing_use, &wrapper, options, &["/bin/sh", "-c", script])?;
        let read = |name: &str| fs::read_to_string(setup.project.join(name));
        let at = |name: &str| fs::metadata(setup.project.join(name))?.modified();
        let left = read("left")?;
        assert!(gone_soon(left.trim()), "process {} outlived the client", left.trim());
        let lived = at("alive")?.duration_since(at("command-ended")?).unwrap_or_default();
        assert!(
            lived > Duration::from_millis(300) && lived < Duration::from_secs(4),
            "{pairing_use:?}: it lived for {lived:?} after the command"
        );
        // The client was held up by the reader for the whole time, and not done early.
        assert!(at("client-ended")? >= at("reads")?, "{pairing_use:?}");
        let (out, end) = (read("out.txt")?, "\nend [masked]\n");
        assert_eq!(out.len(), 70_000 + end.len(), "{pairing_use:?}");
        assert!(out.ends_with(end) && out.starts_with("xxxx"), "{pairing_use:?}");
        assert_eq!(read("client-ended")?, "3\n");
        assert!(!read("err.txt")?.contains("dropped"), "{pairing_use:?}");
        for name in ["left", "alive", "command-ended", "client-ended", "reads", "out.txt"] {
            fs::remove_file(setup.project.join(name))?;
        }
    }
    Ok(())
}

/// Which of the command's streams the process that it left behind keeps open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Keeps {
    Stdout,
    Stderr,
    Neither,
}

/// Both readers read nothing until 4 seconds after the command has ended. A process that it
/// left behind keeps one stream open. Only that stream is given up after 2 seconds: the
/// other one has no writer left, so its reader gets all of it. The reader of the stream
/// that is given up begins once the client has ended, so the client did not wait for it.
#[test]
fn a_stream_that_is_kept_open_does_not_cost_the_other_its_output() {
    std::thread::scope(|scope| {
        for (pairing_use, keeps) in [
            (PairingUse::Agent, Keeps::Stderr),
            (PairingUse::Agent, Keeps::Stdout),
            (PairingUse::Agent, Keeps::Neither),
            (PairingUse::Person, Keeps::Stderr),
            (PairingUse::Person, Keeps::Stdout),
        ] {
            scope.spawn(move || {
                one_stream_kept_open(pairing_use, keeps)
                    .unwrap_or_else(|err| panic!("{pairing_use:?} {keeps:?}: {err}"));
            });
        }
    });
}

fn one_stream_kept_open(pairing_use: PairingUse, keeps: Keeps) -> io::Result<()> {
    let case = format!("{pairing_use:?} {keeps:?}");
    let setup = Setup::new()?;
    let after_client = "while ! [ -e client-ended ]; do /bin/sleep 0.1; done";
    let after_command = "while ! [ -e command-ended ]; do /bin/sleep 0.1; done; /bin/sleep 4; : >reads";
    let begins = |stream| if keeps == stream { after_client } else { after_command };
    // Two pipes, and no program holds an end of one that it does not use.
    let line = format!(
        "{{ {{ \"$@\" 2>&3 3>&-; echo $? >client-ended; }} | {{ exec 3>&-; {}; /bin/cat >out.txt; }}; }} 3>&1 | \
         {{ {}; /bin/cat >err.txt; }}",
        begins(Keeps::Stdout),
        begins(Keeps::Stderr),
    );
    let closes = match keeps {
        Keeps::Stdout => "2>/dev/null",
        Keeps::Stderr => ">/dev/null",
        Keeps::Neither => ">/dev/null 2>&1",
    };
    // More than one pipe holds, and little enough for the command to end by itself.
    let script = format!(
        "(trap '' TERM; exec {closes}; n=0; \
         while [ $n -lt 150 ]; do echo >alive; /bin/sleep 0.1; n=$((n+1)); done) & echo $! >left; \
         say() {{ /usr/bin/head -c 70000 /dev/zero | /usr/bin/tr '\\0' x; echo; echo \"end $TEST_VALUE\"; }}; \
         say; say >&2; : >command-ended; exit 3"
    );
    run_as(
        &setup,
        pairing_use,
        &redirected(&line),
        &[],
        &["/bin/sh", "-c", &script],
    )?;
    let read = |name: &str| fs::read_to_string(setup.project.join(name));
    let at = |name: &str| fs::metadata(setup.project.join(name))?.modified();

    // An agent's command takes its group with it in 2 seconds. A person's leaves it alone.
    let gone = gone_soon(read("left")?.trim());
    assert_eq!(
        gone,
        pairing_use == PairingUse::Agent,
        "{case}: the process left behind"
    );
    if gone {
        let lived = at("alive")?.duration_since(at("command-ended")?).unwrap_or_default();
        assert!(
            lived > Duration::from_millis(300) && lived < Duration::from_secs(4),
            "{case}: it lived for {lived:?} after the command"
        );
    }
    assert_eq!(read("client-ended")?, "3\n", "{case}");

    let all = format!("{}\nend [masked]\n", "x".repeat(70_000));
    let (out, mut err) = (read("out.txt")?, read("err.txt")?);
    // What the client itself said before the command started.
    err.drain(..err.find("xxxx").unwrap_or(0));
    for (stream, text) in [(Keeps::Stdout, &out), (Keeps::Stderr, &err)] {
        assert!(!text.contains(MARKER), "{case}: {stream:?} shows a value");
        if keeps == stream {
            assert!(
                !text.is_empty() && all.starts_with(text.as_str()) && *text != all,
                "{case}: {stream:?} is not cut"
            );
            continue;
        }
        let rest = text.strip_prefix(all.as_str());
        assert!(
            rest.is_some(),
            "{case}: {stream:?} has {} of {} bytes",
            text.len(),
            all.len()
        );
        // The client says that it dropped the other stream when it can do so without waiting.
        let rest = rest.unwrap_or_default();
        let may_say = stream == Keeps::Stderr && keeps == Keeps::Stdout;
        assert!(
            rest.is_empty() || (may_say && rest.contains("dropped")),
            "{case}: {rest}"
        );
    }
    assert!(at("client-ended")? >= at("reads")?, "{case}: the client did not wait");
    Ok(())
}

/// The command fills both output pipes. A writer outside the client's control keeps
/// one open and adds a line after cutoff. Let that reader go first, while the other
/// (now closed at its source) still holds the client in its final drain.
#[test]
fn a_late_writer_cannot_resume_when_the_other_stream_is_still_draining() -> io::Result<()> {
    for (held, owed, close, destination) in [("out", "err", "2>/dev/null", "1"), ("err", "out", ">/dev/null", "2")] {
        let setup = Setup::new()?;
        let reader = |name| {
            let delay = if name == owed { "/bin/sleep 1;" } else { "" };
            format!(
                "n=0; while [ ! -e attempted ] && [ $n -lt 120 ]; do /bin/sleep 0.05; n=$((n+1)); done; \
                 if [ ! -e attempted ]; then : >{name}-timeout; fi; \
                 {delay} /bin/cat >{name}"
            )
        };
        let line = format!(
            "{{ {{ \"$@\" 2>&3 3>&-; echo $? >status; }} | {{ exec 3>&-; {}; }}; }} 3>&1 | {{ {}; }}",
            reader("out"),
            reader("err")
        );
        let script = format!(
            "say() {{ /usr/bin/head -c 70000 /dev/zero | /usr/bin/tr '\\0' x; echo; echo \"end $TEST_VALUE\"; }}; \
             say; say >&2; \
             (exec {close}; trap '' PIPE; /bin/sleep 3; echo AFTER-CUTOFF >&{destination}; \
              if [ -e status ]; then : >already-ended; fi; : >attempted; \
              n=0; while [ ! -e stop-writer ] && [ $n -lt 160 ]; do /bin/sleep 0.05; n=$((n+1)); done; \
              if [ -e stop-writer ]; then : >stopped; fi) & \
             echo $! >writer; exit 3"
        );
        let result = run_as(
            &setup,
            PairingUse::Person,
            &redirected(&line),
            &[],
            &["/bin/sh", "-c", &script],
        );
        // Stop our outside writer even on a client error. The bounded loop also
        // lets it exit on its own if the test process is interrupted.
        fs::write(setup.project.join("stop-writer"), b"")?;
        let read = |name: &str| fs::read_to_string(setup.project.join(name));
        let writer = read("writer")?;
        for _ in 0..40 {
            if !alive(writer.trim()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!alive(writer.trim()), "fixture writer survived");
        result?.done.assert_no_value();
        assert!(setup.project.join("stopped").exists(), "writer hit its watchdog");
        assert!(
            setup.project.join("attempted").exists(),
            "fixture writer did not attempt its late line"
        );
        for flag in ["out-timeout", "err-timeout", "already-ended"] {
            assert!(
                !setup.project.join(flag).try_exists()?,
                "late line outside the barrier: {flag}"
            );
        }
        assert_eq!(read("status")?, "3\n");
        let late = read(held)?;
        assert!(late.contains("xxxx") && !late.contains(MARKER));
        assert!(!late.contains("AFTER-CUTOFF"), "resumed the abandoned {held} stream");
        let drained = read(owed)?;
        assert!(drained.contains(&format!("{}\nend [masked]\n", "x".repeat(70_000))));
        assert!(!drained.contains(MARKER));
    }
    Ok(())
}

/// The writer goes away before the two-second cutoff, after the previous early
/// read timeout. Its last line still belongs to the command.
#[test]
fn a_writer_closing_just_before_cutoff_keeps_its_last_line() -> io::Result<()> {
    let setup = Setup::new()?;
    let ran = person(
        &setup,
        &[],
        "( /bin/sleep 1.85; echo \"final $TEST_VALUE\" ) 2>/dev/null & echo first",
    )?;
    assert_eq!(ran.done.code, Some(0));
    assert_eq!(ran.done.stdout, "first\nfinal [masked]\n");
    Ok(())
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-MASK]
/// A cut is not EOF. The remaining bytes could be the beginning of the bound value.
#[test]
fn an_abandoned_stream_does_not_flush_a_partial_match() -> io::Result<()> {
    let setup = Setup::new()?;
    let ran = person(
        &setup,
        &[],
        "printf 'ok SYNTHETIC_FI'; /bin/sleep 2.4 2>/dev/null & echo $! >writer",
    )?;
    assert!(gone_soon(fs::read_to_string(setup.project.join("writer"))?.trim()));
    assert_eq!(ran.done.code, Some(0));
    assert_eq!(ran.done.stdout, "ok ");
    Ok(())
}

/// The harness drains stderr only after exit. A signal during cleanup must still
/// finish the detached group even if the last output write has no space.
#[test]
fn an_interrupt_during_cleanup_with_full_stderr_reaps_the_group() -> io::Result<()> {
    let setup = Setup::new()?;
    // The helper inherits the client's output pipe, not the child's input to
    // the masker. Wait for the group's TERM before checking write readiness.
    let wrapper = redirected(
        r#"
        (n=0
         while [ ! -e cleaning ] && [ $n -lt 100 ]; do /bin/sleep 0.05; n=$((n+1)); done
         [ -e cleaning ] && /usr/bin/perl -e '
            exit 1 unless -p STDERR;
            for (1..40) {
                my $w = "";
                vec($w, fileno(STDERR), 1) = 1;
                my $n = select(undef, $w, undef, 0);
                exit 1 if !defined($n) || $n < 0;
                exit 0 if $n == 0;
                select(undef, undef, undef, 0.01);
            }
            exit 1;
         ' && : >blocked
        ) &
        exec "$@"
    "#,
    );
    let script = r#"
        client=$PPID
        (trap ': >cleaning' TERM
         trap '' INT
         : >ready
         n=0
         while [ ! -e blocked ] && [ $n -lt 100 ]; do /bin/sleep 0.05; n=$((n+1)); done
         [ -e blocked ] || exit 1
         : >signalled
         kill -INT "$client"
         exec /bin/sleep 8
        ) &
        echo $! >left
        n=0
        while [ ! -e ready ] && [ $n -lt 100 ]; do /bin/sleep 0.05; n=$((n+1)); done
        [ -e ready ] || exit 1
        /usr/bin/head -c 70000 /dev/zero >&2 && : >written
        exit 3
    "#;
    let result = run_as(&setup, PairingUse::Agent, &wrapper, &[], &["/bin/sh", "-c", script]);
    assert!(gone_soon(fs::read_to_string(setup.project.join("left"))?.trim()));
    let ran = result?;
    assert!(setup.project.join("written").exists(), "producer did not finish");
    assert!(setup.project.join("blocked").exists(), "no backpressure during cleanup");
    let signalled = fs::metadata(setup.project.join("signalled"))?.modified()?;
    let elapsed = setup
        .ended
        .get()
        .expect("client exit")
        .duration_since(signalled)
        .expect("interrupt precedes exit");
    assert!(elapsed < Duration::from_millis(1600), "cleanup took {elapsed:?}");
    assert!(ran.done.stderr.contains('\0'));
    assert!(ran.done.signal == Some(INT) || ran.done.code == Some(128 + INT));
    ran.done.assert_no_value();
    Ok(())
}

/// Whether a command is detached decides this, and not whose pairing it is: a person's
/// command with `--mask` is detached as well, so what it left in its group ends with it.
#[test]
fn a_process_left_by_a_persons_fully_masked_command_ends_with_it() -> io::Result<()> {
    let setup = Setup::new()?;
    for before in ["exec >/dev/null 2>&1", "trap '' TERM; exec >/dev/null 2>&1"] {
        let ran = person(&setup, &["--mask"], &format!("{}; exit 5", leaves(before)))?;
        let left = fs::read_to_string(setup.project.join("left"))?;
        assert!(
            gone_soon(left.trim()),
            "{before}: process {} outlived the client",
            left.trim()
        );
        assert_eq!(ran.stated, [Masking::Full], "{before}");
        assert_eq!((ran.done.code, ran.done.stdout.as_str()), (Some(5), "first [masked]\n"));
        ran.done.assert_no_value();
    }
    Ok(())
}

/// The same, with a process that writes on and ignores the request to end: what it wrote
/// stays masked, the client ends 2 seconds after the command, and the process with it.
#[test]
fn a_writing_process_left_in_an_agents_group_ends_with_the_command() -> io::Result<()> {
    let setup = Setup::new()?;
    let script = "(trap '' TERM; while echo \"more $TEST_VALUE\"; do /bin/sleep 0.1; done) & echo $! >left; /bin/sleep 0.3; echo now";
    let begun = Instant::now();
    let wrapper = redirected("exec \"$@\" >out.txt 2>err.txt");
    let ran = run_as(&setup, PairingUse::Agent, &wrapper, &[], &["/bin/sh", "-c", script])?;
    let took = begun.elapsed();
    let left = fs::read_to_string(setup.project.join("left"))?;
    assert!(gone_soon(left.trim()), "process {} outlived the client", left.trim());
    assert_eq!(ran.done.code, Some(0));
    let out = fs::read_to_string(setup.project.join("out.txt"))?;
    assert!(out.starts_with("now\n") || out.contains("\nnow\n"), "{out}");
    assert!(out.contains("more [masked]\n") && !out.contains(MARKER), "{out}");
    assert!(
        took >= Duration::from_millis(1700) && took < Duration::from_secs(4),
        "{took:?}"
    );
    Ok(())
}

/// The command has ended and the client still waits for a process of its group that ignores
/// the request to end. A signal that ends the client now, once or twice, does not leave the
/// process running.
#[test]
fn a_client_told_to_end_while_it_ends_what_a_command_left_does_not_leave_it() -> io::Result<()> {
    let setup = Setup::new()?;
    // The signal comes shortly after the command has ended.
    let after = "while ! [ -e command-ended ]; do /bin/sleep 0.05; done; /bin/sleep 0.2; : >signalled";
    // The shell's own `kill`: starting a program takes a second and more on a busy machine.
    let once = "kill -TERM $client";
    let twice = "kill -TERM $client; /bin/sleep 0.1; kill -TERM $client";
    let interrupt = "kill -INT $client";
    for (name, signals) in [("once", once), ("twice", twice), ("interrupt", interrupt)] {
        let script = format!(
            "client=$PPID; {}; : >command-ended; exit 0",
            leaves(&format!("trap '' TERM INT; exec >/dev/null 2>&1; {after}; {signals}"))
        );
        let ran = agent(&setup, &script)?;
        let signalled = fs::metadata(setup.project.join("signalled"))?.modified()?;
        let took = setup
            .ended
            .get()
            .expect("the client ended")
            .duration_since(signalled)
            .unwrap_or_default();
        let left = fs::read_to_string(setup.project.join("left"))?;
        assert!(
            gone_soon(left.trim()),
            "{name}: process {} outlived the client",
            left.trim()
        );
        // It ends as told, or with the command's status when the wait was done first.
        assert!(
            ran.done.signal.is_some() || ran.done.code == Some(0),
            "{name}: {:?} {:?}",
            ran.done.code,
            ran.done.signal
        );
        assert_eq!(ran.done.stdout, "first [masked]\n", "{name}");
        ran.done.assert_no_value();
        // Without the signal the client would go on for 1.7 seconds and more.
        assert!(took < Duration::from_millis(1600), "{name}: {took:?} after the signal");
        for name in ["command-ended", "signalled"] {
            fs::remove_file(setup.project.join(name))?;
        }
    }
    Ok(())
}

/// What ends with an agent's command is its own group and nothing more: a process that
/// left the group for a session of its own runs on, and so does a process that an attached
/// command of a person left, which shares the caller's group. A command that left nothing ends at once.
#[test]
fn only_an_agents_own_group_ends_with_the_command() -> io::Result<()> {
    let setup = Setup::new()?;
    let apart = "/usr/bin/perl -MPOSIX -e 'setsid(); close STDOUT; close STDERR; sleep 20' & echo $! >left; \
                 /bin/sleep 0.3; echo \"first $TEST_VALUE\"";
    let ran = agent(&setup, apart)?;
    let left = fs::read_to_string(setup.project.join("left"))?;
    let stayed = alive(left.trim());
    let _ = Command::new("/bin/kill").args(["-KILL", left.trim()]).status();
    assert!(stayed, "a process in a session of its own was ended");
    assert_eq!((ran.done.code, ran.done.stdout.as_str()), (Some(0), "first [masked]\n"));

    let wrapper = redirected("exec \"$@\" >out.txt");
    let script = format!("{}; exit 0", leaves("exec >/dev/null 2>&1"));
    let ran = run_as(&setup, PairingUse::Person, &wrapper, &[], &["/bin/sh", "-c", &script])?;
    let left = fs::read_to_string(setup.project.join("left"))?;
    let stayed = alive(left.trim());
    let _ = Command::new("/bin/kill").args(["-KILL", left.trim()]).status();
    assert!(stayed, "a process that a person's command left was ended");
    assert_eq!(ran.done.code, Some(0));

    let begun = Instant::now();
    let ran = agent(&setup, "echo \"first $TEST_VALUE\"; exit 6")?;
    assert_eq!((ran.done.code, ran.done.stdout.as_str()), (Some(6), "first [masked]\n"));
    assert!(begun.elapsed() < Duration::from_millis(1500), "{:?}", begun.elapsed());
    Ok(())
}

/// A command that left no process behind, and a reader that reads nothing for a while: the
/// output is too much for the pipe, so the client cannot write it before the reader goes
/// on. Nothing is lost, and nothing is said about a process left behind.
#[test]
fn a_slow_reader_gets_all_output_of_a_command_that_left_nothing_behind() -> io::Result<()> {
    let setup = Setup::new()?;
    let wrapper = [
        "/bin/sh",
        "-c",
        "{ \"$@\" 2>err.txt; echo $? >client-ended; } | { /bin/sleep 4; /bin/cat >out.txt; }",
        "sh",
    ];
    for (pairing_use, script, bytes) in [
        // More than a pipe holds.
        (
            PairingUse::Person,
            "/usr/bin/head -c 200000 /dev/zero | /usr/bin/tr '\\0' x; echo; echo \"end $TEST_VALUE\"",
            200_000,
        ),
        (
            PairingUse::Agent,
            "/usr/bin/head -c 200000 /dev/zero | /usr/bin/tr '\\0' x; echo; echo \"end $TEST_VALUE\"",
            200_000,
        ),
        // A pipe's worth, which the client reads at once and cannot write.
        (
            PairingUse::Agent,
            "/usr/bin/head -c 65536 /dev/zero | /usr/bin/tr '\\0' x; echo; echo \"end $TEST_VALUE\"",
            65_536,
        ),
    ] {
        let begun = Instant::now();
        run_as(&setup, pairing_use, &wrapper, &[], &["/bin/sh", "-c", script])?;
        let out = fs::read_to_string(setup.project.join("out.txt"))?;
        let end = "\nend [masked]\n";
        assert_eq!(out.len(), bytes + end.len(), "{pairing_use:?} {bytes}");
        assert!(out.ends_with(end) && out.starts_with("xxxx"), "{pairing_use:?} {bytes}");
        assert_eq!(fs::read_to_string(setup.project.join("client-ended"))?, "0\n");
        let said = fs::read_to_string(setup.project.join("err.txt"))?;
        assert!(!said.contains("left behind") && !said.contains("dropped"), "{said}");
        // It waited for the reader and did not give up after two seconds.
        assert!(begun.elapsed() > Duration::from_millis(3500), "{:?}", begun.elapsed());
    }
    Ok(())
}

/// How often one interrupt arrives at the command. `to` is what the command signals: the
/// client alone, or the client's whole process group.
///
/// After the signal the command runs nothing but built-in commands of the shell. The
/// system's shell can lose a trapped interrupt that arrives while it waits for a program
/// which then ends normally. That was seen here in 1 of 150 runs without the client. The
/// command counts until the first interrupt has come, for some seconds at most, and a while
/// longer for a second one.
fn interrupts(setup: &Setup, pairing_use: PairingUse, wrapper: &[&str], to: &str) -> io::Result<usize> {
    let script = format!(
        "trap 'echo got >>count' INT; : >count; group=$(/bin/ps -o pgid= -p $PPID | /usr/bin/tr -d ' '); \
         kill -INT {to}; n=0; while [ $n -lt 500000 ] && [ ! -s count ]; do n=$((n+1)); done; \
         n=0; while [ $n -lt 50000 ]; do n=$((n+1)); done"
    );
    run_as(setup, pairing_use, wrapper, &[], &["/bin/sh", "-c", &script])?;
    Ok(fs::read_to_string(setup.project.join("count"))?.lines().count())
}

/// One interrupt reaches the command once: when it is sent to the client alone, and for an
/// agent's command also when it is sent to the client's whole process group, which that
/// command is not in.
#[test]
fn an_interrupt_reaches_the_command_once() -> io::Result<()> {
    let setup = Setup::new()?;
    // A group of its own for the client, so the signal reaches nothing else.
    let own_group = [
        TERMINAL,
        &["/bin/sh", "-c", "set -m; \"$@\" >out.txt 2>err.txt & wait", "sh"],
    ]
    .concat();
    assert_eq!(interrupts(&setup, PairingUse::Agent, &own_group, "$PPID")?, 1);
    assert_eq!(interrupts(&setup, PairingUse::Agent, &own_group, "-- -$group")?, 1);
    assert_eq!(interrupts(&setup, PairingUse::Person, &own_group, "$PPID")?, 1);
    // In the foreground of a terminal a signal to the group is what a key press sends.
    let foreground = [TERMINAL, &redirected("exec \"$@\" >out.txt 2>err.txt")].concat();
    assert_eq!(interrupts(&setup, PairingUse::Person, &foreground, "-- -$group")?, 1);
    Ok(())
}

/// What the client cannot promise: a person's command is in the client's process group.
/// Away from a terminal's foreground, a signal to that group reaches the command from its
/// sender, and the client passes it on as well, because the system does not say whether a
/// signal was sent to a process or to its group. The command gets it once or twice. Which
/// one depends on timing: a shell that has not run its trap yet runs it once for both.
#[test]
fn an_interrupt_to_the_group_reaches_a_persons_command_once_or_twice() -> io::Result<()> {
    let setup = Setup::new()?;
    let own_group = [
        TERMINAL,
        &["/bin/sh", "-c", "set -m; \"$@\" >out.txt 2>err.txt & wait", "sh"],
    ]
    .concat();
    let count = interrupts(&setup, PairingUse::Person, &own_group, "-- -$group")?;
    assert!((1..=2).contains(&count), "{count}");
    Ok(())
}

/// Output cannot be written and the command ignores the request to end.
#[test]
fn a_command_that_ignores_the_request_to_end_is_ended_anyway() -> io::Result<()> {
    let setup = Setup::new()?;
    let script = "trap '' TERM; echo \"first $TEST_VALUE\"; exec /bin/sleep 20";
    let wrapper = redirected("exec \"$@\" 1</dev/null");
    for pairing_use in [PairingUse::Person, PairingUse::Agent] {
        let begun = Instant::now();
        let ran = run_as(&setup, pairing_use, &wrapper, &[], &["/bin/sh", "-c", script])?;
        assert_eq!(ran.done.code, Some(5));
        ran.done.assert_no_value();
        assert!(begun.elapsed() < Duration::from_secs(8), "{:?}", begun.elapsed());
    }
    Ok(())
}

#[test]
fn an_interrupt_while_the_card_is_open_ends_the_client() -> io::Result<()> {
    let setup = Setup::new()?;
    let wrapper = redirected("echo $$ >pid; exec \"$@\"");
    let mut cmd = command(&setup, &wrapper, &["--mask"], &["/bin/echo", "started"]);
    let done = setup.answered(&mut cmd, b"", |op| {
        if matches!(op, Operation::Launch { .. }) {
            let pid = fs::read_to_string(setup.project.join("pid")).expect("the client's number");
            let sent = Command::new("/bin/kill").args(["-INT", pid.trim()]).status();
            assert!(sent.is_ok_and(|status| status.success()));
        }
        None
    })?;
    assert_eq!((done.signal, done.stdout.as_str()), (Some(INT), ""));
    Ok(())
}

#[test]
fn the_desktop_is_let_go_while_the_command_runs() -> io::Result<()> {
    let setup = Setup::new()?;
    let wait =
        "n=0; while [ ! -e let-go ] && [ $n -lt 80 ]; do sleep 0.1; n=$((n+1)); done; test -e let-go && echo done";
    let mut cmd = command(&setup, PLAIN, &[], &["/bin/sh", "-c", wait]);
    let script = setup.script(None, &[], Ok(()));
    let done = setup.drive(&mut cmd, b"", |stream| {
        // Returns when the client closes the connection. Only then may the command end.
        harness::scripted_broker::serve(stream, &script)?;
        fs::write(setup.project.join("let-go"), "")
    })?;
    assert_eq!((done.code, done.stdout.as_str()), (Some(0), "done\n"));
    Ok(())
}

#[test]
fn a_background_process_delays_the_end_by_two_seconds_at_most() -> io::Result<()> {
    let setup = Setup::new()?;
    // What it writes soon after the child is still read. A person's command leaves it
    // running. An agent's is told to end with the command, and what it writes then is read.
    let ran = person(&setup, &[], "(sleep 1; echo \"late $TEST_VALUE\") & echo now")?;
    assert_eq!(
        (ran.done.code, ran.done.stdout.as_str()),
        (Some(0), "now\nlate [masked]\n")
    );
    let ran = agent(
        &setup,
        "(trap 'echo \"late $TEST_VALUE\"; exit 0' TERM; sleep 8) & sleep 0.3; echo now",
    )?;
    assert_eq!(
        (ran.done.code, ran.done.stdout.as_str()),
        (Some(0), "now\nlate [masked]\n")
    );
    for script in [
        "(sleep 8) & echo now",
        "(while echo \"more $TEST_VALUE\"; do :; done) & echo now",
    ] {
        let begun = Instant::now();
        // To a file, because this harness reads a pipe only after the client has ended.
        let wrapper = redirected("exec \"$@\" >out.txt");
        let ran = run_as(&setup, PairingUse::Person, &wrapper, &[], &["/bin/sh", "-c", script])?;
        let took = begun.elapsed();
        assert_eq!(ran.done.code, Some(0), "{script}");
        let out = fs::read_to_string(setup.project.join("out.txt"))?;
        assert!(out.contains("now\n") && !out.contains(MARKER));
        assert!(
            took >= Duration::from_millis(1700) && took < Duration::from_secs(6),
            "{took:?}"
        );
    }
    Ok(())
}

/// The output is zero bytes as the system gives them: changing them to letters takes longer
/// than the test's time limit on a busy machine, and the filter treats every byte alike.
///
/// The whole client, not only the filter's buffer: its peak memory is the same for a short
/// output and a long one. `time -l` reports the peak of the client and of the programs it
/// waited for, which are the same few in both runs.
#[test]
fn a_long_output_does_not_grow_the_clients_memory() -> io::Result<()> {
    let setup = Setup::new()?;
    let wrapper = ["/usr/bin/time", "-l", "/bin/sh", "-c", "exec \"$@\" >/dev/null", "sh"];
    let peak = |megabytes: u32| -> io::Result<u64> {
        let script = format!("/usr/bin/head -c {megabytes}000000 /dev/zero; echo \" $TEST_VALUE\"");
        let ran = run_as(&setup, PairingUse::Person, &wrapper, &[], &["/bin/sh", "-c", &script])?;
        assert_eq!(ran.done.code, Some(0), "{}", ran.done.stderr);
        let line = ran
            .done
            .stderr
            .lines()
            .find(|line| line.contains("maximum resident set size"))
            .expect("the peak");
        Ok(line
            .split_whitespace()
            .next()
            .and_then(|n| n.parse().ok())
            .expect("bytes"))
    };
    let long = if cfg!(debug_assertions) { 24 } else { 100 };
    let (small, large) = (peak(1)?, peak(long)?);
    println!("peak memory: {small} bytes for 1 MB, {large} bytes for {long} MB");
    assert!(large < small + 4 * 1024 * 1024, "{small} then {large}");
    Ok(())
}

#[test]
fn two_streams_to_one_file_keep_their_order() -> io::Result<()> {
    let setup = Setup::new()?;
    let lines = "n=0; while [ $n -lt 200 ]; do echo \"out $n\"; echo \"err $n $TEST_VALUE\" >&2; n=$((n+1)); done";
    let wrapper = redirected("exec \"$@\" >both.txt 2>&1");
    let ran = run_as(&setup, PairingUse::Agent, &wrapper, &[], &["/bin/sh", "-c", lines])?;
    assert_eq!(ran.done.code, Some(0));
    let both = fs::read_to_string(setup.project.join("both.txt"))?;
    let expected: String = (0..200).map(|n| format!("out {n}\nerr {n} [masked]\n")).collect();
    // The client's own line about the release comes first.
    assert!(both.ends_with(&expected), "{both}");
    Ok(())
}

#[test]
fn a_prompt_without_a_line_end_is_written_at_once() -> io::Result<()> {
    let setup = Setup::new()?;
    // The child goes on only after its own prompt has reached the file.
    let script = "printf 'Name: '; n=0; while [ $n -lt 50 ]; do \
                  [ -s prompt.txt ] && echo seen && exit 0; sleep 0.1; n=$((n+1)); done; echo late";
    let wrapper = redirected("exec \"$@\" >prompt.txt");
    run_as(&setup, PairingUse::Agent, &wrapper, &[], &["/bin/sh", "-c", script])?;
    assert_eq!(fs::read_to_string(setup.project.join("prompt.txt"))?, "Name: seen\n");
    Ok(())
}

#[test]
fn output_that_cannot_be_written_ends_the_child_and_shows_no_value() -> io::Result<()> {
    let setup = Setup::new()?;
    let script = "trap 'echo told >told; exit 0' TERM; echo \"first $TEST_VALUE\"; \
                  n=0; while [ $n -lt 50 ]; do sleep 0.1; n=$((n+1)); done; echo \"last $TEST_VALUE\" >&2";
    // Standard output is open for reading only, so each write to it fails.
    let wrapper = redirected("exec \"$@\" 1</dev/null");
    for pairing_use in [PairingUse::Person, PairingUse::Agent] {
        let ran = run_as(&setup, pairing_use, &wrapper, &[], &["/bin/sh", "-c", script])?;
        assert_eq!(ran.done.code, Some(5));
        ran.done.assert_no_value();
        assert!(
            ran.done.stderr.contains("could not filter or write"),
            "{}",
            ran.done.stderr
        );
        fs::remove_file(setup.project.join("told"))?;
    }
    Ok(())
}

#[test]
fn a_file_of_unknown_format_is_refused_in_every_form() -> io::Result<()> {
    let setup = Setup::new()?;
    let file = setup.project.join("text-command");
    fs::write(&file, "echo run by a shell >ran\n")?;
    fs::set_permissions(&file, Permissions::from_mode(0o700))?;
    for (pairing_use, options) in [
        (PairingUse::Person, &["--no-mask"][..]),
        (PairingUse::Person, &[]),
        (PairingUse::Person, &["--mask"]),
        (PairingUse::Agent, &[]),
    ] {
        let ran = run_as(&setup, pairing_use, PLAIN, options, &["./text-command"])?;
        assert_eq!((ran.done.code, ran.start_failed), (Some(5), true));
        assert!(ran.done.stderr.contains("could not start command"));
        assert!(!setup.project.join("ran").exists());
        ran.done.assert_no_value();
    }
    Ok(())
}

#[test]
fn a_missing_interpreter_is_refused_before_any_request() -> io::Result<()> {
    let setup = Setup::new()?;
    let file = setup.project.join("tool");
    fs::write(&file, "#!/usr/bin/env ov-synthetic-interpreter\n")?;
    fs::set_permissions(&file, Permissions::from_mode(0o700))?;
    let mut connections = 0;
    let done = setup.drive(&mut command(&setup, PLAIN, &[], &["./tool"]), b"", |_| {
        connections += 1;
        Ok(())
    })?;
    assert_eq!((done.code, connections), (Some(2), 0));
    assert_eq!(done.stderr.matches("Next: ").count(), 1);
    assert!(done.stderr.contains("ov-synthetic-interpreter"), "{}", done.stderr);
    // A program that is not a script starts from any folder.
    // macOS ends a copy of its own programs, so this one is a copy of the client.
    fs::copy(setup.cli(&[]).get_program(), setup.project.join("own-copy"))?;
    let ran = run_as(&setup, PairingUse::Person, PLAIN, &[], &["./own-copy", "--version"])?;
    assert_eq!(ran.done.code, Some(0), "{}", ran.done.stderr);
    assert!(ran.done.stdout.starts_with("oxidevault-cli "));
    Ok(())
}

#[test]
fn an_agent_pairing_is_told_that_it_always_masks() -> io::Result<()> {
    let setup = Setup::new()?;
    let refused = |options: &[&str]| {
        setup.answered(&mut command(&setup, PLAIN, options, &["/bin/echo"]), b"", |_| {
            Some(Err(Code::WrongCapability))
        })
    };
    let done = refused(&["--no-mask"])?;
    assert_eq!((done.code, done.stdout.as_str()), (Some(4), ""));
    assert!(
        done.stderr.contains("this pairing is an agent's and always masks"),
        "{}",
        done.stderr
    );
    assert!(done.stderr.contains("Next: run this again without --no-mask."));
    // Without the option the refusal has another reason.
    assert!(!refused(&[])?.stderr.contains("agent's"));

    let both = setup.cli(&["run", "--mask", "--no-mask", "--", "/bin/echo"]).output()?;
    assert_eq!(both.status.code(), Some(2));
    Ok(())
}
