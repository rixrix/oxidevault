//! Prepare and recheck the exact project inputs named in a terminal release.
use oxidevault_access::protocol::Code;
use oxidevault_access::template::{MAX_BYTES, Template, forbidden_key};
use sha2::{Digest as _, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Read as _;
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

pub(super) fn project(path: &Path) -> Result<PathBuf, Code> {
    let dir = path.canonicalize().map_err(|_| Code::InvalidRequest)?;
    if !dir.is_dir() {
        return Err(Code::InvalidRequest);
    }
    Ok(dir)
}
pub(super) fn template(project: &Path) -> Result<(Template, [u8; 32]), Code> {
    let path = project.join(".env.oxidevault");
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        return Err(Code::InvalidTemplate);
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| Code::InvalidTemplate)?;
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES as u64)
    {
        return Err(Code::InvalidTemplate);
    }
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Code::InvalidTemplate)?;
    let parsed = Template::read(bytes.as_slice()).map_err(|_| Code::InvalidTemplate)?;
    if parsed.entries().keys().any(|k| forbidden_key(k)) {
        return Err(Code::InvalidTemplate);
    }
    Ok((parsed, Sha256::digest(&bytes).into()))
}
#[derive(PartialEq)]
pub(super) struct Identity {
    dev: u64,
    ino: u64,
    size: u64,
    changed: (i64, i64),
}
impl Identity {
    pub(super) fn executable(path: &Path) -> Result<Self, Code> {
        let m = fs::symlink_metadata(path).map_err(|_| Code::PlanChanged)?;
        if !m.is_file() || m.permissions().mode() & 0o111 == 0 {
            return Err(Code::PlanChanged);
        }
        Ok(Self {
            dev: m.dev(),
            ino: m.ino(),
            size: m.len(),
            changed: (m.ctime(), m.ctime_nsec()),
        })
    }
}

/// Directory contents may change while a developer is working. Freeze the directory itself.
pub(super) fn directory_identity(project: &Path) -> Result<(u64, u64), Code> {
    let meta = fs::symlink_metadata(project).map_err(|_| Code::PlanChanged)?;
    if !meta.is_dir() {
        return Err(Code::PlanChanged);
    }
    Ok((meta.dev(), meta.ino()))
}
