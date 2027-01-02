//! Read the effective helper order from each checkout. Never run a configured helper.
// @see docs/specs/420-git-helper/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-OVR]
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use oxidevault_access::protocol::{Operation, Request};
use zeroize::Zeroizing;

use crate::Failure;

fn unsafe_config() -> Failure {
    Failure::input(
        "cannot verify Git helper order or undo safely. Review repository settings and registered worktrees, including missing folders",
    )
}

fn read(dir: &Path, args: &[&str], allow_missing: bool) -> Result<Zeroizing<String>, Failure> {
    let mut child = Command::new("/usr/bin/git")
        .arg("--no-pager")
        .args(args)
        .current_dir(dir)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| unsafe_config())?;
    const LIMIT: usize = 1024 * 1024;
    let mut data = Zeroizing::new(String::with_capacity(LIMIT + 1));
    let read = child
        .stdout
        .take()
        .ok_or_else(unsafe_config)?
        .take((LIMIT + 1) as u64)
        .read_to_string(&mut data);
    let status = child.wait().map_err(|_| unsafe_config())?;
    if read.is_err()
        || data.len() > LIMIT
        || !(status.success() || allow_missing && status.code() == Some(1) && data.is_empty())
    {
        return Err(unsafe_config());
    }
    Ok(data)
}

fn printable(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
}

fn common(dir: &Path) -> Result<PathBuf, Failure> {
    let raw = read(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"], false)?;
    let path = raw
        .strip_suffix('\n')
        .filter(|p| printable(p))
        .ok_or_else(unsafe_config)?;
    Path::new(path).canonicalize().map_err(|_| unsafe_config())
}

// @see docs/specs/420-git-helper/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-OVR]
fn inspect(dir: &Path, config: &Path, key: &str, helper: &str, setup: bool) -> Result<(), Failure> {
    let raw = read(
        dir,
        &[
            "config",
            "--includes",
            "--null",
            "--show-scope",
            "--show-origin",
            "--get-regexp",
            r"^credential(\..*)?\.[^.]+$",
        ],
        true,
    )?;
    let mut fields = raw.split_terminator('\0');
    let mut stage = 0;
    let section = key.strip_suffix(".helper").ok_or_else(unsafe_config)?;
    let mut local_section = false;
    while let Some(scope) = fields.next() {
        let origin = fields.next().ok_or_else(unsafe_config)?;
        let (name, value) = fields
            .next()
            .and_then(|v| v.split_once('\n'))
            .ok_or_else(unsafe_config)?;
        // Git appends within an existing section. Even a username-only
        // section can put our reset ahead of a later generic helper.
        if setup
            && scope == "local"
            && name
                .rsplit_once('.')
                .is_some_and(|(prefix, _)| prefix.eq_ignore_ascii_case(section))
        {
            local_section = true;
        }
        if !name.ends_with(".helper") {
            continue;
        }
        let exact = name.eq_ignore_ascii_case(key);
        if setup && local_section && !exact && name == "credential.helper" {
            return Err(unsafe_config());
        }
        // Git also supports partial URLs, patterns and paths. Never claim an
        // ambiguous rule cannot match. Do not expose a helper value in errors.
        if !exact && name != "credential.helper" {
            let other = name
                .strip_prefix("credential.https://")
                .and_then(|s| s.strip_suffix(".helper"))
                .ok_or_else(unsafe_config)?;
            let target = &key["credential.https://".len()..key.len() - ".helper".len()];
            // Git may treat port 443 as the default in URL configuration.
            // Keep the broker's explicit-port distinction, but reject an
            // ambiguous configuration before suggesting changes.
            let endpoint = |host: &str| host.strip_suffix(":443").unwrap_or(host).to_ascii_lowercase();
            if !valid_host(other) || endpoint(other) == endpoint(target) {
                return Err(unsafe_config());
            }
            continue;
        }
        if matches!(scope, "worktree" | "command") {
            return Err(Failure::input(
                "a later Git helper may receive credentials. Check worktree and command settings",
            ));
        }
        // An inherited reset is outside the file targeted by local undo.
        // It cannot stand in for the reset we require in that file.
        if stage == 0 && matches!(scope, "system" | "global") {
            continue;
        }
        // Existing helpers ahead of our reset are left in place. Never
        // reproduce their values. A pre-existing reset or identical entry
        // makes an exact value-based undo ambiguous.
        if stage == 0 && (!exact || (!value.is_empty() && value != helper)) {
            continue;
        }
        if !exact || setup || scope != "local" || name != key {
            return Err(unsafe_config());
        }
        let file = origin.strip_prefix("file:").ok_or_else(unsafe_config)?;
        if dir.join(file).canonicalize().ok().as_deref() != Some(config) {
            return Err(unsafe_config());
        }
        stage = match (stage, value) {
            (0, "") => 1,
            (1, v) if v == helper => 2,
            _ => return Err(unsafe_config()),
        };
    }
    if !setup && stage != 2 {
        return Err(Failure::input(
            "expected a host-specific empty reset followed only by this Git helper",
        ));
    }
    Ok(())
}

fn valid_host(host: &str) -> bool {
    Request::new(
        "git",
        Operation::GitCredential {
            host: host.into(),
            path: None,
        },
    )
    .is_ok()
}

// @see docs/specs/420-git-helper/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/420-git-helper/design.md [DES-OVR]
pub(super) fn report(host: &str, setup: bool, out: &mut impl Write) -> Result<(), Failure> {
    if !valid_host(host) {
        return Err(Failure::input("expected an HTTPS host with an optional port"));
    }
    if [
        "GIT_DIR",
        "GIT_COMMON_DIR",
        "GIT_WORK_TREE",
        "GIT_CONFIG",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ]
    .iter()
    .any(|k| std::env::var_os(k).is_some())
    {
        return Err(unsafe_config());
    }
    let exe = std::env::current_exe().map_err(|_| unsafe_config())?;
    let path = exe
        .to_str()
        .filter(|s| s.starts_with('/') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_-+.".contains(&b)))
        .ok_or_else(unsafe_config)?;
    let helper = format!("{path} git-credential");
    let key = format!("credential.https://{}.helper", host.to_ascii_lowercase());
    let root = Path::new(".");
    let config = common(root)?.join("config");
    if !config.is_file() || config.is_symlink() {
        return Err(unsafe_config());
    }
    let list = read(root, &["worktree", "list", "--porcelain", "-z"], false)?;
    let mut text = format!(
        "Shared repository configuration: {}\nAffected checkouts:\n",
        config.display()
    );
    if list.split('\0').any(|line| {
        line == "locked" || line.starts_with("locked ") || line == "prunable" || line.starts_with("prunable ")
    }) {
        return Err(unsafe_config());
    }
    let mut count = 0;
    for row in list.split('\0').filter_map(|s| s.strip_prefix("worktree ")) {
        let dir = Path::new(row);
        if !printable(row) || !dir.is_absolute() || common(dir)?.join("config") != config {
            return Err(unsafe_config());
        }
        inspect(dir, &config, &key, &helper, setup)?;
        writeln!(text, "  {row}").map_err(|_| unsafe_config())?;
        count += 1;
    }
    if count == 0 {
        return Err(unsafe_config());
    }
    if setup {
        writeln!(
            text,
            "Review all checkouts first. Apply from this repository only:
git config --local --add '{key}' ''
git config --local --add '{key}' '{helper}'
Check before use:
{path} diagnose --git {}
Undo before making any other change to this key:
git config --local --fixed-value --unset-all '{key}' '{helper}'
git config --local --fixed-value --unset-all '{key}' ''",
            host.to_ascii_lowercase()
        )
        .map_err(|_| unsafe_config())?;
    } else {
        text.push_str("Each checkout resets the helper list and uses only this helper for the requested host.\n");
    }
    text.push_str("Only the current configuration was checked. Later helpers can receive the credential.\n");
    out.write_all(text.as_bytes()).map_err(|_| Failure::transport())
}
