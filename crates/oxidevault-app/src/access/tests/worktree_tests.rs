//! Exercise the same two project cards a paired setup client sees.
// @see docs/specs/310-project-bindings/spec.md [FR-4]
// @see docs/specs/310-project-bindings/design.md [DES-COPY]

use super::*;

pub(super) fn linked(d: &Desk, name: &str) -> PathBuf {
    let project = d.temp.path().join(name);
    let admin = d.project.join(".git/worktrees").join(name);
    fs::create_dir_all(&admin).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::write(d.project.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(admin.join("HEAD"), format!("ref: refs/heads/{name}\n")).unwrap();
    fs::write(admin.join("commondir"), "../..\n").unwrap();
    fs::write(admin.join("gitdir"), format!("../../../../{name}/.git\n")).unwrap();
    fs::write(
        project.join(".git"),
        format!("gitdir: ../project/.git/worktrees/{name}\n"),
    )
    .unwrap();
    fs::copy(d.project.join(template::FILE_NAME), project.join(template::FILE_NAME)).unwrap();
    project
}

pub(super) fn confirm(d: &mut Desk, id: u64, cx: &mut TestAppContext) -> Result<ProjectKey, String> {
    let access = &mut d.access;
    d.session
        .read_with(cx, |s, _| access.confirm_project(s, id, Instant::now()))
}

pub(super) fn add(d: &mut Desk, target: &Path, env: Option<&str>, cx: &mut TestAppContext) -> ProjectKey {
    assert!(d.show(2, target, env, cx).shown());
    let first = d.access.project_requests(Instant::now()).remove(0);
    assert!(first.offer.is_none());
    let key = confirm(d, first.id, cx).unwrap();
    assert!(confirm(d, first.id, cx).is_err());
    key
}

fn reopen(d: &mut Desk, cx: &mut TestAppContext) {
    d.access.disable().unwrap();
    let access = &mut d.access;
    d.session.read_with(cx, |s, _| access.enable(s)).unwrap();
}

#[gpui::test]
fn worktree_copy_is_a_separate_decision_and_ambiguous_sources_stay_manual(cx: &mut TestAppContext) {
    let (mut d, pair) = Desk::ready(cx);
    let target = linked(&d, "topic");
    let key = add(&mut d, &target, None, cx);
    let card = d.access.project_requests(Instant::now()).remove(0);
    assert_eq!(card.offer.unwrap().rows[0].alias, "sample");
    assert!(d.access.project_bindings(&target, None).is_empty());
    assert_eq!(
        d.show(1, &d.temp.path().join("other"), None, cx).code(),
        Some(Code::Busy)
    );
    confirm(&mut d, card.id, cx).unwrap();
    assert!(confirm(&mut d, card.id, cx).is_err());
    assert!(
        d.access
            .history_rows()
            .iter()
            .any(|r| r.operation == HistoryOperation::Worktree && r.outcome == HistoryOutcome::Approved)
    );
    reopen(&mut d, cx);
    let original = d.access.project_bindings(&d.project, None)[0];
    let copy = d.access.project_bindings(&target, None)[0];
    assert_ne!(original.id, copy.id);
    assert_eq!(original.entry, copy.entry);
    d.attach(2, &pair, Role::Terminal);
    let third = linked(&d, "third");
    add(&mut d, &third, None, cx);
    assert!(!d.access.has_pending());
    fs::remove_dir_all(&target).unwrap();
    d.access.remove_project(&key).unwrap();
    reopen(&mut d, cx);
    assert!(!d.access.known(&target, None));
    assert_eq!(d.access.project_bindings(&d.project, None).len(), 1);
    assert!(d.access.known(&third, None));
}

#[gpui::test]
fn worktree_copy_never_falls_back_from_named_default(cx: &mut TestAppContext) {
    let (mut d, pair) = Desk::ready(cx);
    let target = linked(&d, "topic");
    let name = template::file_name(Some("default")).unwrap();
    fs::copy(target.join(template::FILE_NAME), target.join(&name)).unwrap();
    add(&mut d, &target, Some("default"), cx);
    assert!(!d.access.has_pending());
    d.template(Some("default"), "SAMPLE={{sample}}\n");
    d.bind(Some("default"), "sample", 1, "Password", cx);
    d.attach(2, &pair, Role::Terminal);
    let next = linked(&d, "second");
    fs::copy(target.join(&name), next.join(&name)).unwrap();
    add(&mut d, &next, Some("default"), cx);
    let card = d.access.project_requests(Instant::now()).remove(0);
    assert_eq!(card.offer.unwrap().source, d.key(Some("default")));
    confirm(&mut d, card.id, cx).unwrap();
    assert!(d.access.project_bindings(&next, None).is_empty());
    assert_eq!(
        d.access.project_bindings(&next, Some("default"))[0].entry,
        d.entries[1].uuid().to_string()
    );
}

// @see docs/specs/310-project-bindings/spec.md [FR-4]
// @see docs/specs/310-project-bindings/design.md [DES-COPY]
#[gpui::test]
fn worktree_copy_refusal_changes_and_failed_append_preserve_the_added_folder(cx: &mut TestAppContext) {
    let (mut d, pair) = Desk::ready(cx);
    d.template(None, "SAMPLE={{sample}}\nEXTRA={{extra}}\n");
    d.bind(None, "extra", 1, "Password", cx);
    for case in ["decline", "changed", "branch", "disconnect", "pause", "lock", "save"] {
        d.attach(2, &pair, Role::Terminal);
        let target = linked(&d, case);
        add(&mut d, &target, None, cx);
        let card = d.access.project_requests(Instant::now()).remove(0);
        assert_eq!(card.offer.unwrap().rows.len(), 2);
        match case {
            "decline" => d.access.decline_project(card.id, Instant::now()).unwrap(),
            "changed" => fs::write(target.join(template::FILE_NAME), "SAMPLE={{sample}}\n").unwrap(),
            "branch" => fs::write(d.project.join(".git/worktrees/branch/HEAD"), "ref: refs/heads/other\n").unwrap(),
            "disconnect" => d.setup_connections.clear(),
            "pause" => {
                let key = d.key(None);
                d.access.pause_project(&key, Instant::now());
                d.access.resume_project(&key);
                assert!(!d.access.has_pending());
            }
            "lock" => d.access.vault_left(false).unwrap(),
            _ => d.access.store.as_mut().unwrap().interrupt = Some(store::WriteStage::Appended),
        }
        let error = confirm(&mut d, card.id, cx).unwrap_err();
        if case == "save" {
            assert_eq!(error, "Could not save the worktree bindings.");
            assert!(!d.access.store.as_ref().unwrap().writable());
            // The interrupted store refuses further writes, including shutdown history.
            assert!(d.access.disable().unwrap_err().contains("could not be recorded"));
            assert!(d.access.store.is_none());
            let access = &mut d.access;
            d.session.read_with(cx, |s, _| access.enable(s)).unwrap();
        } else {
            reopen(&mut d, cx);
        }
        assert!(d.access.known(&target, None));
        assert!(d.access.project_bindings(&target, None).is_empty());
        assert_eq!(d.access.project_bindings(&d.project, None).len(), 2);
    }
}

#[gpui::test]
fn worktree_copy_rechecks_uniqueness_and_does_not_overwrite_a_manual_binding(cx: &mut TestAppContext) {
    let (mut d, pair) = Desk::ready(cx);
    let other = linked(&d, "other");
    let target = linked(&d, "topic");
    // An initially different template becomes a second valid source while the card waits.
    let main = std::mem::replace(&mut d.project, other.clone());
    d.template(None, "SAMPLE={{sample}}\nMODE=other\n");
    d.bind(None, "sample", 1, "Password", cx);
    d.project = main;
    d.attach(2, &pair, Role::Terminal);
    let key = add(&mut d, &target, None, cx);
    let id = d.access.project_requests(Instant::now())[0].id;
    fs::copy(d.project.join(template::FILE_NAME), other.join(template::FILE_NAME)).unwrap();
    assert!(confirm(&mut d, id, cx).is_err());
    assert!(d.access.project_bindings(&target, None).is_empty());
    d.access.remove_project(&key).unwrap();
    fs::remove_dir_all(other).unwrap();
    d.attach(2, &pair, Role::Terminal);
    add(&mut d, &target, None, cx);
    let id = d.access.project_requests(Instant::now())[0].id;
    d.project = target.clone();
    d.bind(None, "sample", 1, "Password", cx);
    assert!(confirm(&mut d, id, cx).is_err());
    reopen(&mut d, cx);
    assert_eq!(
        d.access.project_bindings(&target, None)[0].entry,
        d.entries[1].uuid().to_string()
    );
}

#[gpui::test]
fn worktree_expiry_and_later_edits_leave_other_projects_alone(cx: &mut TestAppContext) {
    let (mut d, pair) = Desk::ready(cx);
    let expired = linked(&d, "expired");
    add(&mut d, &expired, None, cx);
    let card = d.access.project_requests(Instant::now()).remove(0);
    assert!(card.offer.is_some());
    assert!(d.tick(Instant::now() + policy::TIMEOUT + Duration::from_secs(1), cx));
    assert!(confirm(&mut d, card.id, cx).is_err());
    reopen(&mut d, cx);
    assert!(d.access.known(&expired, None));
    assert!(d.access.project_bindings(&expired, None).is_empty());
    assert!(
        d.access
            .history_rows()
            .iter()
            .any(|r| r.operation == HistoryOperation::Worktree && r.outcome == HistoryOutcome::Expired)
    );

    d.attach(2, &pair, Role::Terminal);
    let target = linked(&d, "topic");
    add(&mut d, &target, None, cx);
    let id = d.access.project_requests(Instant::now())[0].id;
    confirm(&mut d, id, cx).unwrap();
    let source = d.project.clone();
    d.bind(None, "sample", 1, "Password", cx);
    reopen(&mut d, cx);
    assert_eq!(
        d.access.project_bindings(&target, None)[0].entry,
        d.entries[0].uuid().to_string()
    );
    d.project = target.clone();
    d.bind(None, "sample", 0, "UserName", cx);
    reopen(&mut d, cx);
    let original = d.access.project_bindings(&source, None)[0];
    assert_eq!(original.entry, d.entries[1].uuid().to_string());
    assert_eq!(original.field, "Password");
    assert_eq!(d.access.project_bindings(&target, None)[0].field, "UserName");
}

#[gpui::test]
fn worktree_uncertain_source_keeps_setup_manual_until_repaired(cx: &mut TestAppContext) {
    let (mut d, pair) = Desk::ready(cx);
    let other = linked(&d, "other");
    let main = std::mem::replace(&mut d.project, other.clone());
    d.bind(None, "sample", 1, "Password", cx);
    let other_key = d.key(None);
    d.project = main;
    let target = linked(&d, "topic");
    let file = other.join(template::FILE_NAME);
    fs::write(&file, [0xff]).unwrap();
    // Editing a binding invalidates authenticated connections.
    d.attach(2, &pair, Role::Terminal);
    let key = add(&mut d, &target, None, cx);
    assert!(!d.access.has_pending());
    assert!(d.access.project_bindings(&target, None).is_empty());
    d.access.remove_project(&key).unwrap();

    fs::write(file, "SAMPLE={{sample}}\nMODE=other\n").unwrap();
    d.attach(2, &pair, Role::Terminal);
    add(&mut d, &target, None, cx);
    let id = d.access.project_requests(Instant::now())[0].id;
    d.access.pause_project(&other_key, Instant::now());
    assert!(confirm(&mut d, id, cx).is_err());
    assert!(d.access.project_bindings(&target, None).is_empty());
}

#[gpui::test]
fn worktree_broken_competing_checkout_keeps_setup_manual(cx: &mut TestAppContext) {
    let (mut d, pair) = Desk::ready(cx);
    let other = linked(&d, "other");
    let main = std::mem::replace(&mut d.project, other);
    d.bind(None, "sample", 1, "Password", cx);
    d.project = main;
    let target = linked(&d, "topic");
    let back = d.project.join(".git/worktrees/other/gitdir");
    fs::write(back, "../../../../missing/.git\n").unwrap();
    d.attach(2, &pair, Role::Terminal);
    add(&mut d, &target, None, cx);
    assert!(!d.access.has_pending());
    assert!(d.access.project_bindings(&target, None).is_empty());
}
