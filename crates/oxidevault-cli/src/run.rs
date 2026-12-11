//! The paired terminal receives values only for a user-approved launch. The
//! official client rechecks its frozen executable identity immediately before exec and
//! starts the child with a minimal environment: a fixed search path, a short list of
//! caller variables and the approved template assignments.
//!
//! @see docs/specs/900-sprint/09-browser-and-agent-access/09-browser-and-agent-access.md [FR-4] [DES-RUN]

use std::collections::BTreeMap;
use std::env;
use std::ffi::{CString, OsString};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

use nix::unistd::execve;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

use oxidevault_access::protocol::{BindingState, Code, Operation, ResultBody, Secret};
use oxidevault_access::template::forbidden_key;

use crate::client::Client;
use crate::{Failure, Scope, guide, project, read_template};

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

/// Search path of the child and its subprocesses. The caller's own `PATH` is used only
/// to resolve the executable before the request and never reaches the child.
const CHILD_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// Caller variables the child keeps when the caller has them: the home and temporary
/// folders, the terminal type and the locale. Every other caller variable is dropped.
const CALLER_KEYS: [&str; 6] = ["HOME", "TMPDIR", "TERM", "LANG", "LC_ALL", "LC_CTYPE"];

/// Build the environment of the child, and of the child only: the fixed search path,
/// then the allowed caller variables that `caller` has, then the approved template
/// assignments. A template assignment replaces an allowed caller variable of the same
/// name. The template parser refuses `PATH`, so the search path stays fixed.
///
/// This process's own environment is read here and never changed.
fn child_environment(
    caller: impl Fn(&str) -> Option<OsString>,
    template: &BTreeMap<String, Secret>,
) -> io::Result<Zeroizing<Vec<CString>>> {
    let mut environment = Zeroizing::new(Vec::with_capacity(1 + CALLER_KEYS.len() + template.len()));
    if !template.contains_key("PATH") {
        environment.push(native_variable(b"PATH", CHILD_PATH.as_bytes())?);
    }
    for key in CALLER_KEYS {
        if template.contains_key(key) {
            continue;
        }
        if let Some(value) = caller(key) {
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
    let environment = child_environment(|key| env::var_os(key), env_values)?;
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
    let exe = executable(name)?;
    let stamp = identity(&exe)?;
    let path = exe
        .to_str()
        .ok_or_else(|| Failure::input("executable path must be UTF-8"))?;
    let template_path = Path::new(&cwd).join(&scope.file);
    let template_stamp = identity(&template_path)?;
    let mut client = Client::authenticated()?;
    guide::note(guide::WAITING);
    let released = client.request(Operation::Launch {
        project: cwd.clone(),
        environment: scope.environment.clone(),
        executable: path.to_owned(),
        argv: argv.clone(),
    });
    let (request, env) = match released {
        Ok((request, ResultBody::Released { env })) => (request, env),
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

    #[test]
    fn the_child_environment_is_the_baseline_then_the_template() {
        let caller = |key: &str| match key {
            "PATH" => Some("/synthetic/caller/bin".into()),
            "HOME" => Some("/synthetic/home".into()),
            "TERM" => Some("synthetic-term".into()),
            "LANG" => Some(OsString::new()),
            "OV_TEST_UNRELATED_TOKEN" | "NODE_OPTIONS" | "DYLD_INSERT_LIBRARIES" => Some("caller-only".into()),
            _ => None,
        };
        let environment = child_environment(
            caller,
            &released(&[("APP_MODE", "synthetic"), ("TERM", "from-template")]),
        )
        .expect("valid environment");
        // TMPDIR, LC_ALL and LC_CTYPE are absent in the caller and stay absent. An empty
        // caller value is still present.
        assert_eq!(keys(&environment), ["PATH", "HOME", "LANG", "APP_MODE", "TERM"]);
        assert_eq!(value(&environment, "PATH").as_deref(), Some(CHILD_PATH));
        assert_eq!(value(&environment, "HOME").as_deref(), Some("/synthetic/home"));
        assert_eq!(value(&environment, "LANG").as_deref(), Some(""));
        assert_eq!(value(&environment, "TERM").as_deref(), Some("from-template"));
    }

    #[test]
    fn an_empty_caller_and_template_leave_only_the_fixed_search_path() {
        let environment = child_environment(|_| None, &BTreeMap::new()).expect("valid environment");
        assert_eq!(keys(&environment), ["PATH"]);
        assert_eq!(value(&environment, "PATH").as_deref(), Some(CHILD_PATH));
    }

    #[test]
    fn a_value_that_cannot_be_passed_starts_nothing() {
        assert!(child_environment(|_| None, &released(&[("A", "nul\0inside")])).is_err());
        assert!(child_environment(|_| None, &released(&[("A=B", "x")])).is_err());
    }
}
