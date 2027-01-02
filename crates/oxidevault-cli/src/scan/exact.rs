//! Select project names without opening file contents. The desktop reopens
//! the selected files independently after approval.
// @see docs/specs/410-agent-tools/spec.md [FR-5] [NFR-1] [NFR-2]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]

use std::io::{self, Write};
use std::os::fd::OwnedFd;

use nix::dir::{Dir, OwningIter};
use nix::fcntl::{AtFlags, OFlag, open, openat};
use nix::libc::{S_IFDIR, S_IFMT, S_IFREG};
use nix::sys::stat::{Mode, fstatat};
use oxidevault_access::protocol::{
    Code, MAX_SCAN_PATHS, Operation, Request, ResultBody, displayable, valid_relative_path, valid_scan_receipt,
    write_request,
};

use crate::{Failure, client::Client, guide, project, render};

fn narrow() -> Failure {
    Failure::input("exact scan selection is too large").with_next(guide::Guidance::new(
        "narrow the project to at most 512 files and 32 KiB of encoded relative paths.",
    ))
}

fn unreadable() -> Failure {
    Failure::input("cannot enumerate project files for exact scan").with_next(guide::Guidance::new(
        "check folder permissions and use displayable UTF-8 relative paths.",
    ))
}

struct Folder {
    prefix: String,
    fd: OwnedFd,
    entries: OwningIter,
}

impl Folder {
    fn new(prefix: String, fd: OwnedFd) -> Result<Self, Failure> {
        let dir = Dir::from_fd(fd.try_clone().map_err(|_| unreadable())?).map_err(|_| unreadable())?;
        Ok(Self {
            prefix,
            fd,
            entries: dir.into_iter(),
        })
    }
}

// @see docs/specs/410-agent-tools/spec.md [FR-5] [NFR-1] [NFR-2]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]
// Descend one component at a time, even if a directory is replaced during enumeration.
// Retain only the current ancestry and the bounded list of file names.
fn select() -> Result<(Vec<String>, usize), Failure> {
    let flags = OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC | OFlag::O_NONBLOCK;
    let root = open(".", flags, Mode::empty()).map_err(|_| unreadable())?;
    let mut folders = vec![Folder::new(String::new(), root)?];
    let mut paths = Vec::new();
    let mut excluded = 0;
    while let Some(folder) = folders.last_mut() {
        let Some(entry) = folder.entries.next() else {
            folders.pop();
            continue;
        };
        let entry = entry.map_err(|_| unreadable())?;
        let name = entry.file_name().to_str().map_err(|_| unreadable())?;
        if matches!(name, "." | "..") || name.eq_ignore_ascii_case(".git") {
            continue;
        }
        let path = format!("{}{name}", folder.prefix);
        if !valid_relative_path(&path) {
            return Err(unreadable());
        }
        let info = fstatat(&folder.fd, name, AtFlags::AT_SYMLINK_NOFOLLOW).map_err(|_| unreadable())?;
        match info.st_mode & S_IFMT {
            S_IFREG => {
                if paths.len() == MAX_SCAN_PATHS {
                    return Err(narrow());
                }
                paths.push(path);
            }
            S_IFDIR => {
                let fd = openat(&folder.fd, name, flags, Mode::empty()).map_err(|_| unreadable())?;
                folders.push(Folder::new(format!("{path}/"), fd)?);
            }
            _ => excluded += 1,
        }
    }
    if paths.is_empty() {
        return Err(Failure::input("no regular project files to scan"));
    }
    paths.sort_unstable();
    Ok((paths, excluded))
}

// @see docs/specs/410-agent-tools/spec.md [FR-5] [NFR-1] [NFR-2]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]
pub(crate) fn run(environment: Option<String>, json: bool, out: &mut impl Write) -> Result<(), Failure> {
    let project = project()?;
    if !displayable(&project) || project.len() > 4096 {
        return Err(Failure::input("invalid project path for exact scan"));
    }
    let (paths, excluded) = select()?;
    let op = Operation::ScanExact {
        project,
        environment,
        paths: paths.clone(),
    };
    // Request construction checks the encoded paths and worst-case receipt.
    // Check the complete frame with a maximal ID before opening any connection.
    let request = Request::new(&"r".repeat(128), op).map_err(|_| narrow())?;
    write_request(&mut io::sink(), &request).map_err(|_| narrow())?;
    let mut client = Client::authenticated()?;
    // A countdown would expose response timing in captured diagnostics.
    guide::note("Requesting exact scan approval in OxideVault.");
    let (
        _,
        ResultBody::Scanned {
            examined,
            skipped,
            not_compared,
        },
    ) = client.request(request.into_operation()).map_err(|err| {
        if err.remote == Some(Code::ResultTooLarge) {
            Failure::local(5, "exact scan exceeded the desktop limit").with_next(guide::Guidance::new(
                "narrow the project to at most 16 MiB of file data and check the size of its bound values.",
            ))
        } else {
            err
        }
    })?
    else {
        return Err(Failure::transport());
    };
    if !valid_scan_receipt(&paths, examined, &skipped) {
        return Err(Failure::transport());
    }
    writeln!(
        out,
        "{}",
        render::scan_receipt(examined, skipped.len(), excluded, not_compared, json)
    )
    .map_err(|_| Failure::transport())
}
