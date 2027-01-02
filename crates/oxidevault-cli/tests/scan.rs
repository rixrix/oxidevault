//! Offline checks with an isolated home and disposable Git index.
// @see docs/specs/410-agent-tools/spec.md [FR-4] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-FILES]

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

fn git(root: &Path, args: &[&str]) {
    let result = Command::new("git")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").expect("tool path"))
        .env("HOME", root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(root)
        .args(args)
        .output()
        .expect("Git");
    assert!(result.status.success());
}

fn scan(root: &Path, home: &Path, args: &[&str], code: i32) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_oxidevault-cli"))
        .env_clear()
        .env("HOME", home)
        .env("USERPROFILE", home)
        .current_dir(root)
        .arg("scan")
        .args(args)
        .output()
        .expect("scan");
    assert_eq!(result.status.code(), Some(code));
    assert!(result.stderr.is_empty());
    let text = String::from_utf8(result.stdout).expect("UTF-8");
    assert!(!text.contains("SyntheticMarker") && !text.contains('\u{1b}'));
    text
}

// @see docs/specs/410-agent-tools/spec.md [FR-4] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-FILES]
#[test]
fn index_only_and_working_findings_stay_separate_and_read_only() {
    let dir = tempfile::tempdir().expect("scratch");
    let home = dir.path().join("home");
    let root = dir.path().join("project");
    fs::create_dir(&home).unwrap();
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q"]);
    fs::write(root.join("sample"), "\n\nPASSWORD=SyntheticMarker").unwrap();
    git(&root, &["add", "sample"]);
    fs::write(root.join("sample"), "ordinary").unwrap();
    fs::write(root.join("working"), "\nAPI_KEY=SyntheticMarker").unwrap();
    fs::create_dir(root.join(".claude")).unwrap();
    fs::write(
        root.join(".claude/settings.json"),
        r#"{"env":{"TOKEN":"SyntheticMarker"}}"#,
    )
    .unwrap();
    fs::create_dir(home.join(".codex")).unwrap();
    fs::write(home.join(".codex/config.toml"), "API_TOKEN = \"SyntheticMarker\"").unwrap();
    let snapshot =
        || ["sample", "working", ".git/index", ".claude/settings.json"].map(|p| fs::read(root.join(p)).unwrap());
    let before = snapshot();
    let first = scan(&root, &home, &["--json"], 6);
    assert_eq!(first, scan(&root, &home, &["--json"], 6));
    let report: Value = serde_json::from_str(&first).unwrap();
    let hits = report["findings"].as_array().unwrap();
    assert_eq!(hits.len(), 3);
    for (source, path, line) in [
        ("project", "working", 2),
        ("index", "sample", 3),
        ("agent", ".claude/settings.json", 1),
    ] {
        assert!(
            hits.iter()
                .any(|h| h["source"] == source && h["path"] == path && h["line"] == line)
        );
    }
    assert!(!first.contains("config.toml"));
    let both = scan(&root, &home, &["--home"], 6);
    assert!(both.contains(".codex/config.toml"));
    assert_eq!(before, snapshot());
    git(&root, &["add", "sample"]);
    fs::write(root.join("working"), "clean").unwrap();
    fs::write(root.join(".claude/settings.json"), "{}").unwrap();
    scan(&root, &home, &[], 0);
}

#[test]
fn bounded_inputs_escaped_paths_and_container_exclusions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut large = vec![b' '; 1024 * 1024];
    large[..10].copy_from_slice(b"TOKEN=demo");
    fs::write(root.join("limit"), &large).unwrap();
    large.push(0);
    fs::write(root.join("over"), large).unwrap();
    fs::write(root.join("bin"), [0, 1, 2]).unwrap();
    fs::write(root.join("Dockerfile"), "FROM scratch\nCOPY . /app").unwrap();
    fs::write(root.join(".env"), "public").unwrap();
    fs::create_dir(root.join(".codex")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("limit", root.join("link")).unwrap();
        fs::write(root.join("line\nTOKEN=SyntheticMarker"), "PASSWORD=SyntheticMarker").unwrap();
        let text = scan(root, root, &[], 6);
        assert!(text.contains("link") && text.contains("redacted"));
    }
    let check = || scan(root, root, &["--json"], 6);
    let first = check();
    for expected in ["limit", "oversize", "binary", "included"] {
        assert!(first.contains(expected));
    }
    fs::write(root.join(".dockerignore"), ".env\n.codex/\n").unwrap();
    let excluded = check();
    assert!(excluded.contains("excluded") && !excluded.contains("included"));
    fs::write(root.join(".dockerignore"), ".env\n!**/keep\n").unwrap();
    let unknown = check();
    assert!(unknown.contains("unknown") && !unknown.contains("excluded"));
}

// @see docs/specs/410-agent-tools/spec.md [FR-4] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-FILES]
#[test]
fn broken_index_is_incomplete() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".git"), "not a repository").unwrap();
    assert!(scan(dir.path(), dir.path(), &["--json"], 5).contains("incomplete"));
}

#[test]
fn redaction_does_not_merge_different_paths_or_skips() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for ending in ["a", "b"] {
        fs::write(
            root.join(format!("TOKEN=SyntheticMarker-{ending}")),
            r#"{"password":"false"}"#,
        )
        .unwrap();
        fs::write(root.join(format!("SECRET=SyntheticMarker-{ending}")), [0]).unwrap();
    }
    let first = scan(root, root, &["--json"], 6);
    assert_eq!(first, scan(root, root, &["--json"], 6));
    let report: Value = serde_json::from_str(&first).unwrap();
    for key in ["findings", "skipped"] {
        let rows = report[key].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0]["path"], rows[1]["path"]);
    }
}

#[cfg(unix)]
#[test]
fn linked_container_metadata_never_confirms_an_exclusion() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join(".env"), "plain").unwrap();
    fs::write(root.join(".dockerignore"), ".env").unwrap();
    let docker = root.join("Dockerfile");
    symlink("missing", &docker).unwrap();
    let check = || {
        let text = scan(root, root, &["--json"], 0);
        assert!(text.contains("unknown") && !text.contains("excluded"));
    };
    check();
    fs::remove_file(&docker).unwrap();
    fs::write(docker, "FROM scratch").unwrap();
    symlink("missing", root.join("Dockerfile.dockerignore")).unwrap();
    check();
}

#[test]
fn missing_staged_object_is_incomplete_without_running_helpers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q"]);
    fs::write(root.join("file"), "TOKEN=SyntheticMarker").unwrap();
    git(root, &["add", "file"]);
    git(root, &["config", "diff.external", "touch unexpected"]);
    git(root, &["config", "core.fsmonitor", "touch unexpected"]);
    let objects = root.join(".git/objects");
    let folder = fs::read_dir(objects)
        .unwrap()
        .flatten()
        .find(|f| f.file_name().len() == 2)
        .unwrap();
    let blob = fs::read_dir(folder.path()).unwrap().next().unwrap().unwrap().path();
    fs::remove_file(blob).unwrap();
    fs::write(root.join("file"), "clean").unwrap();
    let text = scan(root, root, &["--json"], 5);
    assert!(text.contains("incomplete") && text.contains("index"));
    assert!(!root.join("unexpected").exists());
}
