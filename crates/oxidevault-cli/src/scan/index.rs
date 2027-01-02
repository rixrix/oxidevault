//! Inspect staged changes by object ID, independent of the working copy.
// @see docs/specs/410-agent-tools/spec.md [FR-4] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-FILES]

use std::ffi::OsStr;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::process::{ChildStdout, Command, Stdio};

use zeroize::Zeroizing;

use super::{LIMIT, Report};

// @see docs/specs/410-agent-tools/spec.md [FR-4] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-FILES]
pub(super) fn visit(root: &Path, report: &mut Report) {
    // A linked worktree uses a regular file. Distinguish an absent repository
    // from a broken one, where omitting the index could hide staged changes.
    for folder in root.ancestors() {
        match fs::symlink_metadata(folder.join(".git")) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Ok(meta) if (meta.is_file() || meta.is_dir()) && changes(root, report).is_ok() => return,
            _ => {}
        }
        report.incomplete("index", Path::new("."), "unreadable");
        return;
    }
}

// @see docs/specs/410-agent-tools/spec.md [FR-4] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-FILES]
fn changes(root: &Path, report: &mut Report) -> io::Result<()> {
    // --cached also works before the first commit. Treat renames as deletion
    // plus addition so a move into this subtree always checks the new path.
    let args = [
        "diff",
        "--cached",
        "--raw",
        "--relative",
        "--no-abbrev",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=none",
        "--ita-invisible-in-index",
        "--",
        ".",
    ];
    git(root, &args, |stdout| {
        let mut fields = BufReader::new(stdout).split(0);
        while let Some(header) = fields.next() {
            let header = header?;
            let name = fields.next().ok_or(io::ErrorKind::UnexpectedEof)??;
            #[cfg(unix)]
            let name = <OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(&name);
            #[cfg(not(unix))]
            let name = OsStr::new(str::from_utf8(&name).map_err(|_| io::ErrorKind::InvalidData)?);
            let path = Path::new(name);
            let header = str::from_utf8(&header).map_err(|_| io::ErrorKind::InvalidData)?;
            let mut parts = header.split(' ');
            let [Some(_), Some(mode), Some(_), Some(id), Some(status)] = std::array::from_fn(|_| parts.next()) else {
                return Err(io::ErrorKind::InvalidData.into());
            };
            match (status, mode) {
                ("D", _) => report.skip("index", path, "deleted"),
                ("U", _) => report.incomplete("index", path, "unmerged"),
                (_, "120000") => report.skip("index", path, "link"),
                (_, "160000") => report.skip("index", path, "non-file"),
                ("A" | "M" | "T", "100644" | "100755") if id.bytes().all(|b| b.is_ascii_hexdigit()) => {
                    blob(root, path, id, report);
                }
                _ => report.incomplete("index", path, "unreadable"),
            }
        }
        Ok(())
    })
}

fn blob(root: &Path, path: &Path, id: &str, report: &mut Report) {
    let mut bytes = Zeroizing::new(Vec::with_capacity(LIMIT + 1));
    let result = git(root, &["cat-file", "blob", id], |stdout| {
        stdout.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
        Ok(())
    });
    // Closing the pipe after the sentinel can give Git a broken pipe. The
    // sentinel alone proves the size skip. Never scan partial shorter reads.
    if result.is_ok() || bytes.len() > LIMIT {
        report.check("index", path, &bytes);
    } else {
        report.incomplete("index", path, "unreadable");
    }
}

fn git(root: &Path, args: &[&str], read: impl FnOnce(ChildStdout) -> io::Result<()>) -> io::Result<()> {
    // Ignore caller overrides, tracing, global configuration and project
    // helpers. A missing object in a partial clone must stay local.
    #[cfg(unix)]
    let program = "/usr/bin/git";
    #[cfg(not(unix))]
    let program = r"C:\Program Files\Git\cmd\git.exe";
    let mut child = Command::new(program)
        .current_dir(root)
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .args([
            "--no-optional-locks",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let result = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("missing pipe"))
        .and_then(read);
    if !child.wait()?.success() {
        return Err(io::Error::other("Git failed"));
    }
    result
}
