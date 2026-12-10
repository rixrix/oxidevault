//! The paired terminal receives values only for a user-approved launch. The
//! official client rechecks its frozen executable identity immediately before exec.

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

use oxidevault_access::protocol::{Code, Operation, ResultBody, Secret};
use oxidevault_access::template::forbidden_key;

use crate::client::Client;
use crate::{Failure, project, read_template};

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
    let mut environment = Zeroizing::new(Vec::new());
    for (key, value) in env::vars_os() {
        if !key.to_str().is_some_and(|k| env_values.contains_key(k)) {
            environment.push(native_variable(key.as_bytes(), value.as_bytes())?);
        }
    }
    for (key, value) in env_values {
        environment.push(native_variable(key.as_bytes(), value.expose().as_bytes())?);
    }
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

pub(crate) fn launch(args: &[OsString]) -> Result<(), Failure> {
    let template = read_template()?;
    if template.entries().keys().any(|key| forbidden_key(key)) {
        return Err(Failure::input("template contains a program-loader environment key"));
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
    let template_path = Path::new(&cwd).join(".env.oxidevault");
    let template_stamp = identity(&template_path)?;
    let mut client = Client::authenticated()?;
    let (request, ResultBody::Released { env }) = client.request(Operation::Launch {
        project: cwd.clone(),
        executable: path.to_owned(),
        argv: argv.clone(),
    })?
    else {
        return Err(Failure::transport());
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
    // The broker socket has close-on-exec. Only the declared process environment
    // passes to the child. A returned error means no process image was replaced.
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
