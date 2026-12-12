//! The paired terminal receives values only for a user-approved launch. The
//! official client rechecks its frozen executable identity immediately before exec and
//! starts the child with a minimal environment: a fixed search path, the account's home
//! folder, a short list of checked caller variables and the approved template assignments.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-4] [FR-18] [DES-RUN] [DES-GRANT]

use std::collections::BTreeMap;
use std::env;
use std::ffi::{CString, OsString};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

use nix::unistd::execve;
use std::path::{Path, PathBuf};
use std::process::Command;
use zeroize::Zeroizing;

use oxidevault_access::protocol::{BindingState, Code, Operation, ResultBody, Secret};
use oxidevault_access::template::forbidden_key;

use crate::client::Client;
use crate::{Failure, Scope, guide, project, read_template, render};

type Identity = (u64, u64, u64, i64, i64, i64, i64);

fn identity(path: &Path) -> Result<Identity, Failure> {
    let m = fs::metadata(path).map_err(|_| Failure::remote(Code::PlanChanged))?;
    Ok((
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    ))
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
const CHILD_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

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

// execve returns only on failure. Unlike execvp, it has no fallback that passes
// an unrecognized executable to a shell. The process keeps its kernel-held cwd.
fn direct_exec(
    exe: &Path,
    argv: &[String],
    env_values: &BTreeMap<String, Secret>,
) -> io::Result<std::convert::Infallible> {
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
    execve(&path, &args, &environment).map_err(io::Error::from)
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

fn executable(program: &str) -> Result<PathBuf, Failure> {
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

pub(crate) fn launch(args: &[OsString], scope: &Scope) -> Result<(), Failure> {
    // The shared parser has already refused a reserved key. Check again before anything
    // is resolved or sent, so this command cannot start with one if a reader changes.
    let template = read_template(scope)?;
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
    let stamp = identity(&exe)?;
    let path = exe
        .to_str()
        .ok_or_else(|| Failure::input("executable path must be UTF-8"))?;
    let template_path = Path::new(&cwd).join(&scope.file);
    let template_stamp = identity(&template_path)?;
    let mut client = Client::authenticated()?;
    let released = client.request_asking(
        Operation::Launch {
            project: cwd.clone(),
            environment: scope.environment.clone(),
            executable: path.to_owned(),
            argv: argv.clone(),
        },
        guide::WAITING_AFTER,
        guide::WAITING,
    );
    let (request, env) = match released {
        Ok((request, ResultBody::Released { env, release })) => {
            // Said on stderr only. Nothing about the release reaches the child or stdout, and
            // neither the arguments nor any value is named.
            guide::note(&render::release_line(release, path, clock_time));
            (request, env)
        }
        Ok(_) => return Err(Failure::transport()),
        Err(err) if err.remote == Some(Code::MissingBinding) => {
            let aliases: Vec<_> = template.aliases().into_iter().collect();
            return Err(unbound(&mut client, &cwd, scope, &aliases));
        }
        Err(err) => return Err(err),
    };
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
    // The broker socket has close-on-exec. The child receives the minimal environment
    // from `child_environment` and nothing else of this process's environment. A
    // returned error means no process image was replaced.
    let err = match direct_exec(&exe, &argv, &env) {
        Ok(never) => match never {},
        Err(err) => err,
    };
    drop(env);
    let _ = client.request(Operation::LaunchFailed { request });
    Err(Failure::local(
        5,
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            "permission denied starting command"
        } else {
            "could not start command"
        },
    ))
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
