//! Whether the interpreter that a script's first line names can start in the child's
//! environment. `diagnose` reports it, and `run` asks before any request.
//!
//! The check never reports a fault on doubt. A program that is not a script, a line that
//! cannot be read and a form that is not recognised each report none.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-5] [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]

use std::fs;
use std::io::{ErrorKind, Read as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use oxidevault_access::template;

/// The system's `env`, the only one whose arguments are understood here.
const ENV: &str = "/usr/bin/env";
/// The most of a first line that macOS reads.
const LINE_LIMIT: u64 = 512;

/// Whether `path` is certainly not a program that can start. Any error but a missing file
/// leaves it open, because this process may only lack the right to look.
fn unusable(path: &Path) -> bool {
    match fs::metadata(path) {
        Ok(meta) => !meta.is_file() || meta.permissions().mode() & 0o111 == 0,
        Err(err) => matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory),
    }
}

/// The first line after `#!`, when the file has one that the system would read whole. The
/// file may have been replaced since it was found, so it is opened as a template is: without
/// following a link or waiting on a FIFO, and only if it is a regular file.
fn first_line(program: &Path) -> Option<String> {
    let mut head = Vec::new();
    template::open_file(program)
        .ok()?
        .take(LINE_LIMIT)
        .read_to_end(&mut head)
        .ok()?;
    let line = head.strip_prefix(b"#!")?;
    // macOS ends the line at a line feed and at a number sign.
    let end = line.iter().position(|byte| matches!(byte, b'\n' | b'#'))?;
    String::from_utf8(line[..end].to_vec()).ok()
}

/// The program that `env` would look up on the search path, or `None` when the form is not
/// recognised. Only `-S`, `-i` and `-v` are known to take no separate argument here: the
/// system has already split the line, so the text of `-S` is simply the words after it.
fn env_target<'a>(words: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut options = true;
    for word in words {
        // Quotes, escapes and variables are read by `env` itself.
        if word.contains(['"', '\'', '\\', '$']) {
            return None;
        }
        if options && matches!(word, "-S" | "-i" | "-v") {
            continue;
        }
        if options && word.starts_with('-') {
            return None;
        }
        match word.split_once('=') {
            // The line sets its own search path, so the child's does not decide.
            Some(("PATH", _)) => return None,
            Some(_) => options = false,
            None => return Some(word),
        }
    }
    None
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-5] [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
/// The interpreter that `program` needs and that cannot start with `search` as the search
/// path. `None` when there is no fault to report.
pub(crate) fn missing(program: &Path, search: &str) -> Option<String> {
    let line = first_line(program)?;
    let mut words = line.split([' ', '\t']).filter(|word| !word.is_empty());
    let interpreter = Path::new(words.next()?);
    if !interpreter.is_absolute() {
        return None;
    }
    if unusable(interpreter) {
        return Some(interpreter.display().to_string());
    }
    // Any program can be called `env`, and only the system's is known to read its arguments so.
    if fs::canonicalize(interpreter).ok()? != Path::new(ENV) {
        return None;
    }
    let name = env_target(words)?;
    let absent = if name.contains('/') {
        Path::new(name).is_absolute() && unusable(Path::new(name))
    } else {
        search.split(':').all(|folder| unusable(&Path::new(folder).join(name)))
    };
    absent.then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const SEARCH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

    fn script(name: &str, bytes: &[u8]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("ov-interpreter-{}-{name}", std::process::id()));
        fs::write(&path, bytes).unwrap();
        path
    }

    fn check(name: &str, bytes: &[u8]) -> Option<String> {
        let path = script(name, bytes);
        let found = missing(&path, SEARCH);
        fs::remove_file(path).unwrap();
        found
    }

    #[test]
    fn a_missing_interpreter_is_named() {
        for (name, line, expected) in [
            ("path", "#!/nonexistent/bin/tool -x\n", "/nonexistent/bin/tool"),
            ("folder", "#!/usr\n", "/usr"),
            ("env", "#!/usr/bin/env ov-absent-tool\n", "ov-absent-tool"),
            ("split", "#!/usr/bin/env -S ov-absent-tool --flag\n", "ov-absent-tool"),
            ("clear", "#! /usr/bin/env\t-i  ov-absent-tool\n", "ov-absent-tool"),
            ("assign", "#!/usr/bin/env MODE=test ov-absent-tool\n", "ov-absent-tool"),
            (
                "split-assign",
                "#!/usr/bin/env -S MODE=test ov-absent-tool\n",
                "ov-absent-tool",
            ),
            ("env-path", "#!/usr/bin/env /nonexistent/tool\n", "/nonexistent/tool"),
        ] {
            assert_eq!(check(name, line.as_bytes()).as_deref(), Some(expected), "{line}");
        }
    }

    #[test]
    fn a_usable_or_doubtful_form_reports_no_fault() {
        for (name, bytes) in [
            ("none", &b"echo no first line\n"[..]),
            ("empty", b""),
            ("binary", b"\xcf\xfa\xed\xfe\x00\x01"),
            ("not-text", b"#!/nonexistent/\xff\n"),
            ("path-present", b"#!/bin/sh -e\n"),
            ("env-present", b"#!/usr/bin/env sh\n"),
            ("env-alone", b"#!/usr/bin/env\n"),
            ("relative", b"#!ov-absent-tool\n"),
            ("unset", b"#!/usr/bin/env -u NAME ov-absent-tool\n"),
            ("split-unset", b"#!/usr/bin/env -S -u NAME ov-absent-tool\n"),
            ("chdir", b"#!/usr/bin/env -C /tmp ov-absent-tool\n"),
            ("search", b"#!/usr/bin/env -P /opt/bin ov-absent-tool\n"),
            ("own-path", b"#!/usr/bin/env -S PATH=/opt/bin ov-absent-tool\n"),
            ("quoted", b"#!/usr/bin/env -S \"ov-absent-tool\"\n"),
            ("no-line-end", b"#!/nonexistent/tool"),
        ] {
            assert_eq!(check(name, bytes), None, "{name}");
        }
        let long = [b"#!/nonexistent/", "a".repeat(600).as_bytes(), b"\n"].concat();
        assert_eq!(check("long", &long), None);
    }

    #[test]
    fn another_program_named_env_reports_no_fault() {
        let tmp = tempfile::tempdir().unwrap();
        let (env, script) = (tmp.path().join("env"), tmp.path().join("script"));
        std::os::unix::fs::symlink("/bin/echo", &env).unwrap();
        fs::write(&script, format!("#!{} ov-absent-tool\n", env.display())).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        // The script works, so nothing may be reported.
        assert!(std::process::Command::new(&script).output().unwrap().status.success());
        assert_eq!(missing(&script, SEARCH), None);
    }

    #[test]
    fn a_program_replaced_by_a_fifo_does_not_block() {
        let tmp = tempfile::tempdir().unwrap();
        let program = tmp.path().join("program");
        fs::write(&program, "#!/nonexistent/tool\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let found = crate::run::executable(program.to_str().unwrap()).ok().unwrap();
        fs::remove_file(&program).unwrap();
        let made = std::process::Command::new("/usr/bin/mkfifo")
            .arg(&program)
            .status()
            .unwrap();
        assert!(made.success());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(missing(&found, SEARCH)));
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)), Ok(None));
    }

    #[test]
    fn a_file_that_cannot_be_read_reports_no_fault() {
        let path = script("unreadable", b"#!/nonexistent/tool\n");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o111)).unwrap();
        assert_eq!(missing(&path, SEARCH), None);
        fs::remove_file(path).unwrap();
        assert_eq!(missing(Path::new("/nonexistent/script"), SEARCH), None);
    }
}
