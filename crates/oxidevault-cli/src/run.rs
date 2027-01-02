//! The paired terminal receives values only for a user-approved launch. The
//! official client rechecks its frozen executable identity immediately before exec and
//! starts the child with a minimal environment: a fixed search path, the account's home
//! folder, a short list of checked caller variables and the approved template assignments.
//!
//! The masking level is worked out once, before the request. After the answer nothing less
//! is done, and an agent's pairing always gets the fullest level.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-5] [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-RUN] [DES-MASK]

use std::collections::BTreeMap;
use std::env;
use std::ffi::{CString, OsString};
use std::fs;
use std::io::{self, IsTerminal as _};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

use std::path::{Path, PathBuf};
use std::process::{self, Command};

use zeroize::Zeroizing;

use oxidevault_access::protocol::{BindingState, Code, Masking, Operation, PairingUse, ResultBody, Secret};
use oxidevault_access::template::{Value, forbidden_key};

use crate::client::Client;
use crate::mask::Forms;
use crate::spawn::{self, Ended, Form, Prepared};
use crate::{Asked, Failure, Scope, guide, interpreter, open_template, parse_template, project, render};

type Identity = (u64, u64, u64, i64, i64, i64, i64);

fn stamp(m: &fs::Metadata) -> Identity {
    (
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
}

fn identity(path: &Path) -> Result<Identity, Failure> {
    fs::metadata(path)
        .map(|m| stamp(&m))
        .map_err(|_| Failure::remote(Code::PlanChanged))
}

/// Read the template and say which file was read, from the one open file: its identity is
/// taken before and after the read and must be the same. An identity taken from the path
/// later could be that of another file, put there after this one was read.
fn read_stamped(scope: &Scope) -> Result<(oxidevault_access::template::Template, Identity), Failure> {
    let changed = |_| Failure::remote(Code::PlanChanged);
    let file = open_template(scope)?;
    let before = stamp(&file.metadata().map_err(changed)?);
    let template = parse_template(&file, scope)?;
    if stamp(&file.metadata().map_err(changed)?) != before {
        return Err(Failure::remote(Code::PlanChanged));
    }
    Ok((template, before))
}

/// Whether a released value is exactly the literal that this client read for its key. Only
/// such a value is left unmasked: it is in a project file already. Any other value came from
/// the vault, also when the file changed between this client's read and the desktop's.
fn is_literal(template: &oxidevault_access::template::Template, key: &str, released: &str) -> bool {
    matches!(template.entries().get(key), Some(Value::Literal(text)) if text.as_str() == released)
}

fn directory_id(path: &Path) -> Option<(u64, u64)> {
    let meta = fs::metadata(path).ok()?;
    meta.is_dir().then_some((meta.dev(), meta.ino()))
}

/// Whether the process's real working directory is the folder with this identity. The
/// project path is canonical, but the child keeps the working directory it was started in.
fn in_directory(directory: (u64, u64)) -> bool {
    directory_id(Path::new(".")) == Some(directory)
}

/// A Unix time as the local clock time, `HH:MM`, for the end of a grant. The system's own
/// `date` does the conversion, so the zone is the person's. When it cannot run, the time is
/// written in UTC and says so.
fn clock_time(secs: u64) -> String {
    let local = Command::new("/bin/date")
        .args(["-r", &secs.to_string(), "+%H:%M"])
        .env_clear()
        .envs(env::var_os("TZ").map(|zone| ("TZ", zone)))
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|text| text.trim().to_owned())
        .filter(|text| text.len() == 5 && text.as_bytes()[2] == b':');
    local.unwrap_or_else(|| format!("{:02}:{:02} UTC", secs % 86_400 / 3_600, secs % 3_600 / 60))
}

/// Search path of the child and its subprocesses. The caller's own `PATH` is used only
/// to resolve the executable before the request and never reaches the child.
pub(crate) const CHILD_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// Caller variables the child may keep, each only when its value passes a check: the
/// temporary folder and the terminal and locale settings. `HOME` is never one of them.
const CALLER_KEYS: [&str; 5] = ["TMPDIR", "TERM", "LANG", "LC_ALL", "LC_CTYPE"];

/// The most bytes a terminal or locale value may have.
const SETTING_LIMIT: usize = 64;

/// Whether a terminal or locale value is plain: 1 to 64 bytes of ASCII letters, digits
/// and `_`, `.`, `@`, `-`. A path or any other text is refused.
fn plain_setting(value: &[u8]) -> bool {
    (1..=SETTING_LIMIT).contains(&value.len())
        && value
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'@' | b'-'))
}

/// Whether a caller `TMPDIR` is safe to hand on: an absolute path to an existing folder
/// that `uid` owns and that neither the group nor others can write.
fn private_temporary_folder(value: &OsString, uid: u32) -> bool {
    let path = Path::new(value);
    path.is_absolute()
        && fs::metadata(path).is_ok_and(|meta| meta.is_dir() && meta.uid() == uid && meta.mode() & 0o022 == 0)
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-5] [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
/// Build the environment of the child, and of the child only: the fixed search path, the
/// home folder of the effective user from the account database, the caller variables that
/// pass their checks, then the approved template assignments. A template assignment
/// replaces a baseline variable of the same name. The template parser refuses `PATH`, so
/// the search path stays fixed.
///
/// The caller's `HOME` is never read: an approval does not cover where a command looks
/// for its configuration. `TMPDIR` is kept only for a private folder of `uid`, and the
/// terminal and locale values only when they are plain. Anything else is left out.
///
/// This process's own environment is read here and never changed.
fn child_environment(
    caller: impl Fn(&str) -> Option<OsString>,
    home: Option<&Path>,
    uid: u32,
    template: &BTreeMap<String, Secret>,
) -> io::Result<Zeroizing<Vec<CString>>> {
    let mut environment = Zeroizing::new(Vec::with_capacity(2 + CALLER_KEYS.len() + template.len()));
    if !template.contains_key("PATH") {
        environment.push(native_variable(b"PATH", CHILD_PATH.as_bytes())?);
    }
    if let Some(home) = home.filter(|_| !template.contains_key("HOME")) {
        environment.push(native_variable(b"HOME", home.as_os_str().as_bytes())?);
    }
    for key in CALLER_KEYS {
        if template.contains_key(key) {
            continue;
        }
        let Some(value) = caller(key) else { continue };
        let keep = if key == "TMPDIR" {
            private_temporary_folder(&value, uid)
        } else {
            plain_setting(value.as_bytes())
        };
        if keep {
            environment.push(native_variable(key.as_bytes(), value.as_bytes())?);
        }
    }
    for (key, value) in template {
        environment.push(native_variable(key.as_bytes(), value.expose().as_bytes())?);
    }
    Ok(environment)
}

/// The path, the arguments and the environment of the child, the same for every form of start.
fn prepare(exe: &Path, argv: &[String], env_values: &BTreeMap<String, Secret>) -> io::Result<Prepared> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    let path = CString::new(exe.as_os_str().as_bytes()).map_err(|_| invalid())?;
    let mut args = Zeroizing::new(Vec::with_capacity(argv.len() + 1));
    args.push(path.clone());
    for arg in argv {
        args.push(CString::new(arg.as_bytes()).map_err(|_| invalid())?);
    }
    let home = oxidevault_access::account::effective_home();
    let environment = child_environment(
        |key| env::var_os(key),
        home.as_deref(),
        oxidevault_access::account::effective_uid(),
        env_values,
    )?;
    Ok(Prepared {
        path,
        args,
        environment,
    })
}

/// The level stated in the request, from the option and from which streams are terminals.
fn level(asked: Asked, stdout_terminal: bool, stderr_terminal: bool) -> Masking {
    match (asked, stdout_terminal, stderr_terminal) {
        (Asked::Mask, ..) => Masking::Full,
        (Asked::NoMask, ..) => Masking::Off,
        (Asked::Default, true, true) => Masking::Terminal,
        (Asked::Default, false, true) => Masking::Stdout,
        (Asked::Default, true, false) => Masking::Stderr,
        (Asked::Default, false, false) => Masking::Captured,
    }
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-MASK]
/// The level to apply after the answer. The desktop alone says whose pairing this is.
fn applied(stated: Masking, pairing_use: PairingUse) -> Masking {
    match pairing_use {
        PairingUse::Agent => Masking::Full,
        PairingUse::Person => stated,
    }
}

/// How to start at this level. `None` replaces this process, because nothing is filtered.
fn form(level: Masking) -> Option<Form> {
    match level {
        Masking::Off | Masking::Terminal => None,
        Masking::Stdout => Some(Form::Attached {
            stdout: true,
            stderr: false,
        }),
        Masking::Stderr => Some(Form::Attached {
            stdout: false,
            stderr: true,
        }),
        Masking::Captured => Some(Form::Attached {
            stdout: true,
            stderr: true,
        }),
        Masking::Full => Some(Form::Detached),
    }
}

fn native_variable(key: &[u8], value: &[u8]) -> io::Result<CString> {
    if key.contains(&0) || key.contains(&b'=') || value.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut buffer = Vec::with_capacity(key.len() + value.len() + 2);
    buffer.extend_from_slice(key);
    buffer.push(b'=');
    buffer.extend_from_slice(value);
    buffer.push(0);
    CString::from_vec_with_nul(buffer).map_err(|_| io::ErrorKind::InvalidInput.into())
}

pub(crate) fn executable(program: &str) -> Result<PathBuf, Failure> {
    let usable = |p: &Path| fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    let input = Path::new(program);
    let path = if program.contains('/') {
        if !usable(input) {
            return Err(Failure::input("executable unavailable"));
        }
        input.to_path_buf()
    } else {
        env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .map(|p| p.join(input))
            .find(|p| usable(p))
            .ok_or_else(|| Failure::input("executable unavailable"))?
    };
    path.canonicalize()
        .map_err(|_| Failure::input("executable unavailable"))
}

/// Name the aliases a refused launch still needs. The follow-up question reads no value.
/// When it cannot be answered, every alias of the template is named.
fn unbound(client: &mut Client, project: &str, scope: &Scope, aliases: &[&str]) -> Failure {
    let answer = client.request(Operation::CheckBindings {
        project: project.to_owned(),
        environment: scope.environment.clone(),
    });
    let named: Vec<&str> = match &answer {
        Ok((_, ResultBody::Bindings { bindings })) => aliases
            .iter()
            .copied()
            .filter(|alias| bindings.get(*alias) != Some(&BindingState::Ready))
            .collect(),
        _ => Vec::new(),
    };
    let named = if named.is_empty() { aliases } else { &named };
    Failure::remote(Code::MissingBinding).with_next(guide::missing(named, scope.environment.as_deref()))
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-5] [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
pub(crate) fn launch(args: &[OsString], scope: &Scope, asked: Asked) -> Result<(), Failure> {
    let launcher = (asked == Asked::Mask)
        .then(spawn::launcher::supervise)
        .transpose()
        .map_err(|_| Failure::transport())?;
    // The shared parser has already refused a reserved key. Check again before anything
    // is resolved or sent, so this command cannot start with one if a reader changes.
    let (template, template_stamp) = read_stamped(scope)?;
    if template.entries().keys().any(|key| forbidden_key(key)) {
        return Err(Failure::input("template sets a reserved environment key"));
    }
    let (name, rest) = args
        .split_first()
        .ok_or_else(|| Failure::input("run requires an executable"))?;
    let name = name
        .to_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Failure::input("invalid executable name"))?;
    let argv = rest
        .iter()
        .map(|s| {
            s.to_str()
                .map(str::to_owned)
                .ok_or_else(|| Failure::input("arguments must be UTF-8"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let cwd = project()?;
    let directory = directory_id(Path::new(&cwd)).ok_or_else(|| Failure::input("project unavailable"))?;
    if !in_directory(directory) {
        return Err(Failure::remote(Code::PlanChanged));
    }
    let exe = executable(name)?;
    if let Some(name) = interpreter::missing(&exe, CHILD_PATH) {
        return Err(
            Failure::input("the program's interpreter cannot start in the child's environment")
                .with_next(guide::interpreter_needed(&name)),
        );
    }
    let stamp = identity(&exe)?;
    let path = exe
        .to_str()
        .ok_or_else(|| Failure::input("executable path must be UTF-8"))?;
    let template_path = Path::new(&cwd).join(&scope.file);
    // Worked out once, here. Nothing after the answer lowers it.
    let stated = level(asked, io::stdout().is_terminal(), io::stderr().is_terminal());
    let mut client = Client::authenticated()?;
    let released = client.request_asking(
        Operation::Launch {
            masking: stated,
            project: cwd.clone(),
            environment: scope.environment.clone(),
            executable: path.to_owned(),
            argv: argv.clone(),
        },
        guide::WAITING_AFTER,
        guide::WAITING,
    );
    let (request, env, pairing_use) = match released {
        Ok((
            request,
            ResultBody::Released {
                pairing_use,
                env,
                release,
            },
        )) => {
            // Said on stderr only. Nothing about the release reaches the child or stdout, and
            // neither the arguments nor any value is named.
            guide::note(&render::release_line(release, path, clock_time));
            (request, env, pairing_use)
        }
        Ok(_) => return Err(Failure::transport()),
        Err(err) if err.remote == Some(Code::MissingBinding) => {
            let aliases: Vec<_> = template.aliases().into_iter().collect();
            return Err(unbound(&mut client, &cwd, scope, &aliases));
        }
        Err(err) if err.remote == Some(Code::WrongCapability) && stated == Masking::Off => {
            return Err(guide::always_masked(err));
        }
        Err(err) => return Err(err),
    };
    let form = form(applied(stated, pairing_use));
    let forms = form.map(|_| {
        Forms::new(
            env.iter()
                .filter(|(key, value)| !is_literal(&template, key, value.expose()))
                .map(|(_, value)| value.expose()),
        )
    });
    let prepared = prepare(&exe, &argv, &env);
    let (_, ResultBody::Authenticated) = client.request(Operation::LaunchAck {
        request: request.clone(),
    })?
    else {
        return Err(Failure::transport());
    };
    if directory_id(Path::new(&cwd)) != Some(directory)
        || !in_directory(directory)
        || identity(&exe).ok() != Some(stamp)
        || identity(&template_path).ok() != Some(template_stamp)
        || env.keys().ne(template.entries().keys())
    {
        drop(env);
        let _ = client.request(Operation::LaunchFailed { request });
        return Err(Failure::remote(Code::PlanChanged));
    }
    drop(env);
    // The broker socket has close-on-exec. The child receives the minimal environment
    // from `child_environment` and nothing else of this process's environment. An error
    // means that nothing was started, in either form.
    let started = prepared.and_then(|program| match form.zip(forms) {
        None => program.replace().map(|never| match never {}),
        Some((form, forms)) => spawn::start(&program, form, forms, launcher.as_deref()),
    });
    let running = match started {
        Ok(running) => running,
        Err(err) => {
            let _ = client.request(Operation::LaunchFailed { request });
            return Err(Failure::local(
                5,
                if err.kind() == io::ErrorKind::PermissionDenied {
                    "permission denied starting command"
                } else {
                    "could not start command"
                },
            ));
        }
    };
    // The desktop serves a limited number of connections, and this command may run for hours.
    drop(client);
    match running.wait() {
        Ended::Status(code) => process::exit(code),
        Ended::Signal(signal) => spawn::end_by(signal),
        Ended::OutputFailed => Err(Failure::local(
            5,
            "could not filter or write the command's output, so the command was told to end",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(environment: &[CString]) -> Vec<String> {
        environment
            .iter()
            .map(|pair| {
                let text = pair.to_str().expect("UTF-8 pair");
                text.split_once('=').expect("KEY=value").0.to_owned()
            })
            .collect()
    }

    fn value(environment: &[CString], key: &str) -> Option<String> {
        environment.iter().find_map(|pair| {
            let (name, value) = pair.to_str().ok()?.split_once('=')?;
            (name == key).then(|| value.to_owned())
        })
    }

    fn released(pairs: &[(&str, &str)]) -> BTreeMap<String, Secret> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), Secret::new((*value).to_owned())))
            .collect()
    }

    #[test]
    fn the_level_follows_the_option_and_the_streams_and_an_agent_gets_the_fullest() {
        for (asked, out, err, expected) in [
            (Asked::Default, true, true, Masking::Terminal),
            (Asked::Default, false, true, Masking::Stdout),
            (Asked::Default, true, false, Masking::Stderr),
            (Asked::Default, false, false, Masking::Captured),
        ] {
            assert_eq!(level(asked, out, err), expected);
            assert_eq!(level(Asked::Mask, out, err), Masking::Full);
            assert_eq!(level(Asked::NoMask, out, err), Masking::Off);
        }
        for stated in Masking::ALL {
            assert_eq!(applied(stated, PairingUse::Person), stated);
            assert_eq!(applied(stated, PairingUse::Agent), Masking::Full);
            assert_eq!(
                form(stated).is_none(),
                matches!(stated, Masking::Off | Masking::Terminal)
            );
        }
        assert_eq!(form(Masking::Full), Some(Form::Detached));
    }

    const UID: u32 = 4_000_000;

    fn environment_of(
        caller: &[(&str, &str)],
        home: Option<&str>,
        uid: u32,
        template: &BTreeMap<String, Secret>,
    ) -> Zeroizing<Vec<CString>> {
        let caller: BTreeMap<String, OsString> = caller.iter().map(|(k, v)| ((*k).to_owned(), (*v).into())).collect();
        child_environment(|key| caller.get(key).cloned(), home.map(Path::new), uid, template)
            .expect("valid environment")
    }

    #[test]
    fn the_child_environment_is_the_baseline_then_the_template() {
        let caller = [
            ("PATH", "/synthetic/caller/bin"),
            ("HOME", "/synthetic/caller-home"),
            ("TERM", "synthetic-term"),
            ("LANG", "en_US.UTF-8"),
            ("OV_TEST_UNRELATED_TOKEN", "caller-only"),
            ("NODE_OPTIONS", "caller-only"),
            ("DYLD_INSERT_LIBRARIES", "caller-only"),
        ];
        let environment = environment_of(
            &caller,
            Some("/synthetic/account-home"),
            UID,
            &released(&[("APP_MODE", "synthetic"), ("TERM", "from-template")]),
        );
        // TMPDIR, LC_ALL and LC_CTYPE are absent in the caller and stay absent.
        assert_eq!(keys(&environment), ["PATH", "HOME", "LANG", "APP_MODE", "TERM"]);
        assert_eq!(value(&environment, "PATH").as_deref(), Some(CHILD_PATH));
        assert_eq!(value(&environment, "HOME").as_deref(), Some("/synthetic/account-home"));
        assert_eq!(value(&environment, "LANG").as_deref(), Some("en_US.UTF-8"));
        assert_eq!(value(&environment, "TERM").as_deref(), Some("from-template"));
    }

    #[test]
    fn a_caller_home_is_ignored_and_the_account_home_is_used() {
        let caller = [("HOME", "/tmp/planted")];
        let environment = environment_of(&caller, Some("/synthetic/account-home"), UID, &BTreeMap::new());
        assert_eq!(value(&environment, "HOME").as_deref(), Some("/synthetic/account-home"));
        let environment = environment_of(&caller, None, UID, &BTreeMap::new());
        assert_eq!(value(&environment, "HOME"), None);
        let environment = environment_of(
            &caller,
            Some("/synthetic/account-home"),
            UID,
            &released(&[("HOME", "/t")]),
        );
        assert_eq!(value(&environment, "HOME").as_deref(), Some("/t"));
    }

    #[test]
    fn a_hostile_temporary_folder_is_dropped() {
        let dir = tempfile::tempdir().expect("temporary folder");
        let path = dir.path().to_str().expect("UTF-8 path").to_owned();
        let own = fs::metadata(dir.path()).expect("metadata").uid();
        let tmpdir = |text: &str, uid: u32| {
            value(
                &environment_of(&[("TMPDIR", text)], None, uid, &BTreeMap::new()),
                "TMPDIR",
            )
        };
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).expect("mode");
        assert_eq!(tmpdir(&path, own).as_deref(), Some(path.as_str()));
        // Another owner, a missing folder, a relative path and a plain file are dropped.
        assert_eq!(tmpdir(&path, own.wrapping_add(1)), None);
        assert_eq!(tmpdir(&format!("{path}/missing"), own), None);
        assert_eq!(tmpdir("relative/tmp", own), None);
        fs::write(dir.path().join("file"), b"").expect("file");
        assert_eq!(tmpdir(&format!("{path}/file"), own), None);
        // A folder that the group or others can write is dropped.
        for mode in [0o770, 0o707, 0o777, 0o722] {
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(mode)).expect("mode");
            assert_eq!(tmpdir(&path, own), None, "{mode:o}");
        }
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).expect("mode");
    }

    #[test]
    fn a_terminal_or_locale_value_that_is_not_plain_is_dropped() {
        for bad in ["/tmp/x", "", "a b", "x\n", &"a".repeat(65), "caf\u{e9}", "a;b", "a=b"] {
            for key in ["TERM", "LANG", "LC_ALL", "LC_CTYPE"] {
                let environment = environment_of(&[(key, bad)], None, UID, &BTreeMap::new());
                assert_eq!(value(&environment, key), None, "{key}={bad:?}");
            }
        }
        for good in ["xterm-256color", "en_US.UTF-8", "de_DE@euro", &"a".repeat(64)] {
            let environment = environment_of(&[("LANG", good)], None, UID, &BTreeMap::new());
            assert_eq!(value(&environment, "LANG").as_deref(), Some(good));
        }
    }

    #[test]
    fn an_empty_caller_and_template_leave_only_the_fixed_search_path() {
        let environment = child_environment(|_| None, None, UID, &BTreeMap::new()).expect("valid environment");
        assert_eq!(keys(&environment), ["PATH"]);
        assert_eq!(value(&environment, "PATH").as_deref(), Some(CHILD_PATH));
    }

    #[test]
    fn a_value_that_cannot_be_passed_starts_nothing() {
        assert!(child_environment(|_| None, None, UID, &released(&[("A", "nul\0inside")])).is_err());
        assert!(child_environment(|_| None, None, UID, &released(&[("A=B", "x")])).is_err());
    }
}
