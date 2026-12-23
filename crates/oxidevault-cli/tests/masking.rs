//! `run` as a parent that filters output: what is masked, what the child is given, how
//! signals and statuses pass, and what happens when output cannot be written. The real
//! program runs against a scripted desktop, on pipes and on a pseudo-terminal. Every value
//! is synthetic.
//!
//! @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-8] [NFR-1] [DES-LAUNCH] [DES-API] [DES-SEC] [DES-ERR]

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
        for ran in [person(&setup, &[], script)?, agent(&setup, script)?] {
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
    Command::new("/bin/kill")
        .args(["-0", pid])
        .output()
        .is_ok_and(|done| done.status.success())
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
    // What it writes soon after the child is still read.
    let ran = agent(&setup, "(sleep 1; echo \"late $TEST_VALUE\") & echo now")?;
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
