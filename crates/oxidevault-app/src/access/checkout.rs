//! The worktree and branch of a project folder, for the request card.
//!
//! The run card reads a Git head as a hint. A binding offer also checks the linked
//! directory, common directory and return pointer. Neither runs a program or reads
//! Git objects, refs or configuration. Every file is
//! opened without following a final link, must be a regular file, and is read up to a small
//! bound. A file that is missing, too large, not text or not in a known shape gives nothing,
//! and so does a folder that is not a repository. The result is a hint the folder can change,
//! and the card says so.
// @see docs/specs/310-project-bindings/spec.md [FR-4] [NFR-1]
// @see docs/specs/310-project-bindings/design.md [DES-COPY]

use std::fs;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use oxidevault_access::template;

use super::ui::display_text;

/// The most any one Git file is read for. A head is a line of at most a few hundred bytes.
const MAX_FILE: u64 = 1024;
/// The longest branch name shown. Longer is treated as malformed.
const MAX_BRANCH: usize = 255;
/// Characters of a commit name shown for a detached head.
const SHORT_HASH: usize = 7;
/// How long a card waits for the folder. The read is a few small files and takes microseconds
/// on a local disk. A folder that cannot answer in this time shows nothing, so a slow or
/// hung file system never holds the screen and the row never appears after the card is drawn.
pub(crate) const BUDGET: Duration = Duration::from_millis(80);

/// What the head says the folder has checked out.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Head {
    Branch(String),
    /// The first characters of the commit a detached head names.
    Detached(String),
}

/// The checkout of a project folder, as read from the folder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Checkout {
    /// The name Git gave a linked worktree. `None` for the main working tree and a submodule.
    pub worktree: Option<String>,
    pub head: Head,
}

impl Checkout {
    /// The row's text, escaped for display: invisible and control characters never reach the
    /// screen as they are.
    pub(crate) fn text(&self) -> String {
        let place = match &self.worktree {
            Some(name) => format!("Worktree {}", display_text(name)),
            None => "Main working tree".to_owned(),
        };
        match &self.head {
            Head::Branch(name) => format!("{place} \u{b7} branch {}", display_text(name)),
            Head::Detached(hash) => format!("{place} \u{b7} detached at {}", display_text(hash)),
        }
    }
}

/// Read the checkout of `project`, or `None` when it has none that can be read safely.
pub(crate) fn read(project: &Path) -> Option<Checkout> {
    let dot = project.join(".git");
    // Not followed: a link in place of `.git` shows nothing.
    let metadata = fs::symlink_metadata(&dot).ok()?;
    let (worktree, head_path) = if metadata.is_dir() {
        (None, dot.join("HEAD"))
    } else if metadata.is_file() {
        let (gitdir, worktree) = linked_gitdir(project, &dot)?;
        (worktree, gitdir.join("HEAD"))
    } else {
        return None;
    };
    let head = parse_head(&bounded(&head_path)?)?;
    Some(Checkout { worktree, head })
}

/// [`read`] with a time limit. A folder that does not answer in `budget` shows nothing.
///
/// The read runs on its own short-lived thread, so the caller waits at most `budget`. The
/// thread ends by itself and nothing it holds outlives it.
pub(crate) fn read_within(project: &Path, budget: Duration) -> Option<Checkout> {
    within(project, budget, read)
}

fn within(
    project: &Path,
    budget: Duration,
    reader: impl FnOnce(&Path) -> Option<Checkout> + Send + 'static,
) -> Option<Checkout> {
    let (sender, receiver) = mpsc::channel();
    let project = project.to_path_buf();
    std::thread::Builder::new()
        .name("checkout-read".into())
        .spawn(move || {
            // A closed receiver means the card stopped waiting. The result is dropped.
            let _ = sender.send(reader(&project));
        })
        .ok()?;
    receiver.recv_timeout(budget).ok().flatten()
}

/// Open a Git file the way the template is opened: no final link, a regular file, never
/// waiting on a pipe. At most [`MAX_FILE`] bytes are read, and one byte more is a refusal.
fn bounded(path: &Path) -> Option<Vec<u8>> {
    let file = template::open_file(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_FILE).then_some(bytes)
}

/// The directory a linked worktree's `.git` file names, and the worktree's name.
///
/// The file is one line, `gitdir: <path>`. The path may be relative to the project folder.
/// It must end in `worktrees/<name>` (a linked worktree) or `modules/<name>` (a submodule)
/// and name a real directory, not a link. Anything else is not followed.
fn linked_gitdir(project: &Path, dot: &Path) -> Option<(PathBuf, Option<String>)> {
    let text = String::from_utf8(bounded(dot)?).ok()?;
    let line = text.strip_suffix('\n').unwrap_or(&text);
    let line = line.strip_suffix('\r').unwrap_or(line);
    let named = line.strip_prefix("gitdir: ")?;
    if named.is_empty() || named.contains(['\n', '\0']) {
        return None;
    }
    let path = Path::new(named);
    let gitdir = if path.is_absolute() {
        path.to_path_buf()
    } else {
        project.join(path)
    };
    let mut parts = gitdir.components().rev();
    let (Some(Component::Normal(name)), Some(Component::Normal(kind))) = (parts.next(), parts.next()) else {
        return None;
    };
    let name = name.to_str()?;
    let worktree = match kind.to_str()? {
        "worktrees" => Some(name.to_owned()),
        "modules" => None,
        _ => return None,
    };
    fs::symlink_metadata(&gitdir)
        .ok()?
        .is_dir()
        .then_some((gitdir, worktree))
}

/// `ref: refs/heads/<branch>` or a bare commit name. Other shapes are not understood.
fn parse_head(bytes: &[u8]) -> Option<Head> {
    let text = std::str::from_utf8(bytes).ok()?;
    let line = text.strip_suffix('\n').unwrap_or(text);
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.contains(['\n', '\r', '\0']) {
        return None;
    }
    if let Some(reference) = line.strip_prefix("ref: ") {
        let branch = reference.strip_prefix("refs/heads/")?;
        return (!branch.is_empty() && branch.len() <= MAX_BRANCH).then(|| Head::Branch(branch.to_owned()));
    }
    let hex = matches!(line.len(), 40 | 64) && line.bytes().all(|byte| byte.is_ascii_hexdigit());
    hex.then(|| Head::Detached(line.chars().take(SHORT_HASH).collect()))
}

/// Identity used for a copy decision. The card's abbreviated detached hash alone
/// cannot identify the head that the user reviewed.
#[derive(Clone, Eq, PartialEq)]
pub(super) struct Verified {
    common: PathBuf,
    admin: PathBuf,
    relative: PathBuf,
    head: Vec<u8>,
    pub(super) checkout: Checkout,
}

impl Verified {
    pub(super) fn matches(&self, other: &Self) -> bool {
        self.common == other.common && self.admin != other.admin && self.relative == other.relative
    }
}

fn pointer(admin: &Path, name: &str) -> Option<PathBuf> {
    let bytes = bounded(&admin.join(name))?;
    let line = std::str::from_utf8(&bytes).ok()?;
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.is_empty() || line.contains(['\r', '\n', '\0']) {
        return None;
    }
    let path = admin.join(line);
    if fs::symlink_metadata(&path).ok()?.is_symlink() {
        return None;
    }
    path.canonicalize().ok()
}

/// Stop at the nearest checkout, even if its metadata is broken. The reciprocal
/// records establish eligibility to show an offer, never permission to copy.
pub(super) fn verified(project: &Path) -> Option<Verified> {
    candidate(project).ok().flatten()
}

/// Missing folders and non-Git projects cannot compete. Broken or unreadable
/// metadata in an enrolled project leaves uniqueness unknown.
pub(super) fn candidate(project: &Path) -> Result<Option<Verified>, ()> {
    match project.canonicalize() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(path) if path == project && path.is_dir() => {}
        _ => return Err(()),
    }
    for root in project.ancestors() {
        let dot = root.join(".git");
        match fs::symlink_metadata(&dot) {
            Ok(meta) => return verify_at(project, root, dot, &meta).map(Some).ok_or(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err(()),
        }
    }
    Ok(None)
}

// @see docs/specs/310-project-bindings/spec.md [FR-4]
// @see docs/specs/310-project-bindings/design.md [DES-COPY]
fn verify_at(project: &Path, root: &Path, dot: PathBuf, meta: &fs::Metadata) -> Option<Verified> {
    let (common, admin, worktree) = if meta.is_dir() {
        (dot.clone(), dot, None)
    } else if meta.is_file() {
        let (dir, name) = linked_gitdir(root, &dot)?;
        let name = name?;
        let admin = dir.canonicalize().ok()?;
        let common = pointer(&admin, "commondir")?;
        if common.file_name()? != ".git"
            || !common.is_dir()
            || admin != common.join("worktrees").join(&name)
            || pointer(&admin, "gitdir")? != dot
        {
            return None;
        }
        (common, admin, Some(name))
    } else {
        return None;
    };
    let head = bounded(&admin.join("HEAD"))?;
    let checkout = Checkout {
        worktree,
        head: parse_head(&head)?,
    };
    Some(Verified {
        common,
        admin,
        relative: project.strip_prefix(root).ok()?.to_path_buf(),
        head,
        checkout,
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::time::Instant;

    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().canonicalize().expect("canonical");
        (temp, path)
    }

    fn repository(project: &Path, head: &str) {
        fs::create_dir_all(project.join(".git")).expect("git dir");
        fs::write(project.join(".git/HEAD"), head).expect("head");
    }

    /// A linked worktree the way Git lays it out: a `.git` file in the project and a
    /// directory below the main repository's `.git/worktrees`.
    fn linked(main: &Path, project: &Path, name: &str, head: &str, relative: bool) {
        let admin = main.join(".git/worktrees").join(name);
        fs::create_dir_all(&admin).expect("admin dir");
        fs::write(admin.join("HEAD"), head).expect("head");
        fs::create_dir_all(project).expect("project");
        let target = if relative {
            format!("../main/.git/worktrees/{name}")
        } else {
            admin.display().to_string()
        };
        fs::write(project.join(".git"), format!("gitdir: {target}\n")).expect("git file");
    }

    #[test]
    fn a_main_working_tree_shows_its_branch_and_a_detached_head_its_short_commit() {
        let (_temp, root) = folder();
        repository(&root, "ref: refs/heads/feat/synthetic-branch\n");
        let found = read(&root).expect("a branch");
        assert_eq!(
            found,
            Checkout {
                worktree: None,
                head: Head::Branch("feat/synthetic-branch".into())
            }
        );
        assert_eq!(found.text(), "Main working tree \u{b7} branch feat/synthetic-branch");
        repository(&root, &format!("{HASH}\n"));
        assert_eq!(
            read(&root).map(|found| found.text()),
            Some("Main working tree \u{b7} detached at 0123456".to_owned())
        );
    }

    #[test]
    fn a_linked_worktree_shows_its_name_and_branch_for_an_absolute_and_a_relative_gitdir() {
        for relative in [false, true] {
            let (_temp, root) = folder();
            let (main, project) = (root.join("main"), root.join("feature-tree"));
            fs::create_dir_all(&main).unwrap();
            linked(&main, &project, "feature-tree", "ref: refs/heads/feature-x\n", relative);
            let found = read(&project).unwrap_or_else(|| panic!("relative: {relative}"));
            assert_eq!(found.worktree.as_deref(), Some("feature-tree"));
            assert_eq!(found.text(), "Worktree feature-tree \u{b7} branch feature-x");
        }
    }

    #[test]
    fn a_folder_that_is_not_a_repository_shows_nothing() {
        let (_temp, root) = folder();
        assert_eq!(read(&root), None);
        assert_eq!(read(&root.join("missing")), None);
        // An empty `.git` directory has no head.
        fs::create_dir(root.join(".git")).unwrap();
        assert_eq!(read(&root), None);
    }

    #[test]
    fn malformed_oversized_and_unusual_heads_show_nothing() {
        let (_temp, root) = folder();
        let long = format!("ref: refs/heads/{}\n", "b".repeat(MAX_BRANCH + 1));
        let huge = format!("ref: refs/heads/{}\n", "b".repeat(MAX_FILE as usize));
        for head in [
            "",
            "\n",
            "ref: refs/heads/\n",
            "ref: refs/tags/v1\n",
            "ref: refs/remotes/origin/main\n",
            "ref: refs/heads/a\nref: refs/heads/b\n",
            "ref: refs/heads/a\0b\n",
            "0123456789abcdef\n",
            "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz\n",
            long.as_str(),
            huge.as_str(),
        ] {
            repository(&root, head);
            assert_eq!(read(&root), None, "{head:?}");
        }
        fs::write(root.join(".git/HEAD"), [0xff, 0xfe, b'\n']).unwrap();
        assert_eq!(read(&root), None, "not text");
        // A head exactly at the limit is read, one byte over is not.
        let body = "ref: refs/heads/";
        let fits = format!("{body}{}", "b".repeat(MAX_BRANCH));
        assert!(fits.len() as u64 <= MAX_FILE);
        repository(&root, &fits);
        assert!(read(&root).is_some());
    }

    #[test]
    fn a_hostile_git_file_is_not_followed_out_of_what_finds_the_head() {
        let (_temp, root) = folder();
        let (project, elsewhere) = (root.join("project"), root.join("elsewhere"));
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("HEAD"), "ref: refs/heads/secret-looking\n").unwrap();
        // A directory that is not `worktrees/<name>` or `modules/<name>` is not read.
        for text in [
            format!("gitdir: {}\n", elsewhere.display()),
            "gitdir: ../elsewhere\n".to_owned(),
            "gitdir: /\n".to_owned(),
            "gitdir: \n".to_owned(),
            "gitdir:/nospace/worktrees/x\n".to_owned(),
            "not a pointer\n".to_owned(),
            format!("gitdir: {}\ngitdir: {}\n", elsewhere.display(), elsewhere.display()),
        ] {
            fs::write(project.join(".git"), text).unwrap();
            assert_eq!(read(&project), None);
        }
        // A named admin directory that is a link is not followed either.
        let real = root.join("real/worktrees/x");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("HEAD"), "ref: refs/heads/other\n").unwrap();
        fs::create_dir_all(root.join("linked/worktrees")).unwrap();
        symlink(&real, root.join("linked/worktrees/x")).unwrap();
        fs::write(
            project.join(".git"),
            format!("gitdir: {}\n", root.join("linked/worktrees/x").display()),
        )
        .unwrap();
        assert_eq!(read(&project), None, "a linked admin directory");
        // A `.git` file over the bound is refused before it is parsed.
        fs::write(
            project.join(".git"),
            format!("gitdir: {}/worktrees/{}\n", root.display(), "n".repeat(2000)),
        )
        .unwrap();
        assert_eq!(read(&project), None);
    }

    #[test]
    fn a_link_in_place_of_git_or_of_the_head_is_not_followed() {
        let (_temp, root) = folder();
        let real = root.join("real");
        repository(&real, "ref: refs/heads/main\n");
        let linked_dot = root.join("by-link");
        fs::create_dir(&linked_dot).unwrap();
        symlink(real.join(".git"), linked_dot.join(".git")).unwrap();
        assert_eq!(read(&linked_dot), None, "a linked .git directory");
        let linked_head = root.join("by-head");
        fs::create_dir_all(linked_head.join(".git")).unwrap();
        symlink(real.join(".git/HEAD"), linked_head.join(".git/HEAD")).unwrap();
        assert_eq!(read(&linked_head), None, "a linked HEAD");
        // A pipe in place of the head is refused without waiting on it.
        let piped = root.join("piped");
        fs::create_dir_all(piped.join(".git")).unwrap();
        // The test, not the product, runs `mkfifo` to make the pipe.
        let made = std::process::Command::new("mkfifo")
            .arg(piped.join(".git/HEAD"))
            .status();
        assert!(made.is_ok_and(|status| status.success()), "mkfifo");
        let started = Instant::now();
        assert_eq!(read(&piped), None);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn control_and_invisible_characters_are_escaped_in_the_row() {
        let (_temp, root) = folder();
        repository(&root, "ref: refs/heads/a\u{202e}b\tc\u{200b}d\n");
        let text = read(&root).expect("a branch").text();
        assert!(
            text.contains("\\u{202e}") && text.contains("\\t") && text.contains("\\u{200b}"),
            "{text}"
        );
        assert!(
            text.chars()
                .all(|c| !c.is_control() && c != '\u{202e}' && c != '\u{200b}'),
            "{text}"
        );
        let (main, project) = (root.join("main"), root.join("hostile"));
        fs::create_dir_all(&main).unwrap();
        linked(&main, &project, "w\u{2066}t", "ref: refs/heads/ok\n", false);
        let text = read(&project).expect("a worktree").text();
        assert!(text.contains("\\u{2066}"), "{text}");
    }

    #[test]
    fn a_folder_that_cannot_answer_in_time_shows_nothing_and_does_not_hold_the_caller() {
        let (_temp, root) = folder();
        repository(&root, "ref: refs/heads/main\n");
        assert!(
            read_within(&root, Duration::from_secs(5)).is_some(),
            "an answer in time"
        );
        let started = Instant::now();
        let slow = within(&root, Duration::from_millis(50), |_| {
            std::thread::sleep(Duration::from_secs(3));
            Some(Checkout {
                worktree: None,
                head: Head::Branch("late".into()),
            })
        });
        assert_eq!(slow, None);
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    }

    #[test]
    fn nothing_is_run_and_only_the_head_is_opened() {
        // The read touches `HEAD` and the `.git` file. A hook, a config file and a ref that
        // would run or name something are never opened: they are made unreadable here.
        use std::os::unix::fs::PermissionsExt as _;
        let (_temp, root) = folder();
        repository(&root, "ref: refs/heads/main\n");
        for other in ["config", "hooks", "refs"] {
            let path = root.join(".git").join(other);
            fs::write(&path, "synthetic").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        }
        assert!(read(&root).is_some());
    }
}

#[cfg(test)]
mod worktree_tests {
    use super::*;

    #[test]
    fn reciprocal_links_follow_the_project_and_require_repair_after_a_move() {
        for relative in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let base = temp.path().canonicalize().unwrap();
            let main = base.join("main");
            let other = base.join("other");
            let admin = main.join(".git/worktrees/topic");
            for root in [&main, &other] {
                fs::create_dir_all(root.join("apps/web")).unwrap();
            }
            fs::create_dir_all(&admin).unwrap();
            fs::write(main.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
            fs::write(admin.join("HEAD"), "ref: refs/heads/topic\n").unwrap();
            fs::write(admin.join("commondir"), "../..\n").unwrap();
            let path = if relative {
                PathBuf::from("../main/.git/worktrees/topic")
            } else {
                admin.clone()
            };
            fs::write(other.join(".git"), format!("gitdir: {}\n", path.display())).unwrap();
            assert!(matches!(candidate(&base), Ok(None)));
            assert!(matches!(candidate(&base.join("missing")), Ok(None)));
            let source = verified(&main.join("apps/web")).unwrap();
            assert!(verified(&other).is_none());
            let back = if relative {
                PathBuf::from("../../../../other/.git")
            } else {
                other.join(".git")
            };
            fs::write(admin.join("gitdir"), back.as_os_str().as_encoded_bytes()).unwrap();
            assert!(source.matches(&verified(&other.join("apps/web")).unwrap()));
            assert!(!source.matches(&verified(&other.join("apps")).unwrap()));
            let moved = base.join("moved");
            fs::rename(&other, &moved).unwrap();
            assert!(verified(&moved).is_none());
            fs::write(admin.join("gitdir"), "../../../../moved/.git\n").unwrap();
            assert!(source.matches(&verified(&moved.join("apps/web")).unwrap()));
            fs::write(admin.join("commondir"), "..\n").unwrap();
            assert!(verified(&moved).is_none());
            fs::remove_dir_all(admin).unwrap();
            assert!(verified(&moved).is_none());
        }
    }
}
