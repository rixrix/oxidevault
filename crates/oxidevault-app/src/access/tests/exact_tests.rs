// @see docs/specs/320-approvals/spec.md [FR-6] [NFR-1]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
// @see docs/specs/410-agent-tools/spec.md [FR-5]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]

use super::*;

const MARKER: &str = "synthetic-exact-sample-123";
const FILE: &str = "canary-file.txt";

fn setup(cx: &mut TestAppContext) -> Desk {
    let mut d = desk(cx);
    d.edit(0, |e| e.password = MARKER.to_owned().into(), cx);
    d.template(None, "SAMPLE={{canary_alias}}\n");
    d.bind(None, "canary_alias", 0, "Password", cx);
    d.client(1, Role::Terminal, "Synthetic terminal");
    d
}

fn request(d: &Desk, paths: Vec<String>) -> Operation {
    Operation::ScanExact {
        project: d.project.to_str().unwrap().into(),
        environment: None,
        paths,
    }
}

fn ask(d: &mut Desk, cx: &mut TestAppContext) -> (Sent, ApprovalId) {
    let sent = d.send(1, request(d, vec![FILE.into()]), cx);
    assert!(matches!(sent.result, Ok(None)), "no synchronous receipt");
    let card = d.access.pending(Instant::now()).expect("new card");
    assert!(card.run.is_none());
    assert!(card.details.iter().any(|line| line == "Eligible values: 1"));
    assert!(
        card.details
            .iter()
            .all(|line| !line.contains(MARKER) && !line.contains("canary_alias"))
    );
    (sent, card.id)
}

// @see docs/specs/320-approvals/spec.md [FR-6] [NFR-1]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
#[gpui::test]
fn exact_scan_equal_receipts_and_history_for_zero_one_and_many_matches(cx: &mut TestAppContext) {
    let mut d = setup(cx);
    let blank = "x".repeat(MARKER.len());
    let mut baseline = None;
    for (first, last, count) in [
        (&*blank, &*blank, 0),
        (MARKER, &*blank, 1),
        (&*blank, MARKER, 1),
        (MARKER, MARKER, 2),
    ] {
        fs::write(d.project.join(FILE), format!("{first}\n{last}\n")).unwrap();
        let (sent, id) = ask(&mut d, cx);
        d.decide(id, true, Instant::now(), cx).unwrap();
        complete(&mut d, cx);
        let report = d.access.scan_display().expect("report");
        assert_eq!(report.text.matches("canary_alias").count(), count);
        assert!(!report.text.contains(MARKER));
        let mut bytes = vec![];
        let reply = sent.replies.try_recv().unwrap().1;
        protocol::write_reply(&mut bytes, &reply).unwrap();
        assert!(
            matches!(reply.into_outcome(),Answer::Success(ResultBody::Scanned {examined:1, skipped, not_compared:false}) if skipped.is_empty())
        );
        assert!(baseline.get_or_insert_with(|| bytes.clone()) == &bytes);
        let rows = d.access.history_rows();
        let row = rows.iter().find(|row| row.operation == HistoryOperation::Scan).unwrap();
        let summary = format!("{row:?}");
        for label in [MARKER, FILE, "canary_alias", "hits", "matches"] {
            assert!(!summary.contains(label));
        }
        assert_eq!(d.send(1, request(&d, vec![FILE.into()]), cx).code(), Some(Code::Busy));
        d.access.dismiss_scan(report.generation);
    }
    assert_eq!(d.intents(HistoryOperation::Scan), 4);
    let journal = d.journal();
    assert!(!journal.contains(MARKER) && !journal.contains(FILE));
}

#[gpui::test]
fn exact_scan_checks_scope_before_card_and_again_before_reading(cx: &mut TestAppContext) {
    let mut d = setup(cx);
    for paths in [
        vec!["../outside".into()],
        vec!["a".repeat(32768)],
        (0..513).map(|i| format!("{i:04}")).collect(),
    ] {
        assert_eq!(d.send(1, request(&d, paths), cx).code(), Some(Code::InvalidRequest));
    }
    d.client(2, Role::Browser, "Other client");
    assert_eq!(
        d.send(2, request(&d, vec![FILE.into()]), cx).code(),
        Some(Code::WrongCapability)
    );
    assert_eq!(d.intents(HistoryOperation::Scan), 0);
    assert!(!d.access.has_pending());
    let (sent, id) = ask(&mut d, cx);
    d.session.read_with(cx, |s, _| {
        assert!(d.access.approve_for(id, 900, true, s, Instant::now()).is_err());
    });
    d.template(None, "CHANGED={{canary_alias}}\n");
    assert!(d.decide(id, true, Instant::now(), cx).is_err());
    assert!(matches!(sent.reply(), Answer::Failure(Code::PlanChanged)));
    assert!(!d.access.scanning() && d.access.scan_display().is_none());
    let (sent, id) = ask(&mut d, cx);
    d.decide(id, false, Instant::now(), cx).unwrap();
    assert!(matches!(sent.reply(), Answer::Failure(Code::Denied)));
}

#[gpui::test]
fn exact_scan_cancellation_discards_even_a_finished_worker_and_requires_new_consent(cx: &mut TestAppContext) {
    let mut d = setup(cx);
    fs::write(d.project.join(FILE), MARKER).unwrap();
    for lock in [false, true] {
        let (sent, id) = ask(&mut d, cx);
        d.decide(id, true, Instant::now(), cx).unwrap();
        assert!(d.access.scanning());
        if lock {
            d.access.vault_left(false).unwrap();
        } else {
            d.access.cancel_scan();
        }
        assert!(matches!(sent.reply(), Answer::Failure(Code::Cancelled)));
        complete(&mut d, cx);
        assert!(!d.access.scanning() && d.access.scan_display().is_none());
    }
}

// The model uses an in-memory route. Poll only this job so the real server
// does not reap the synthetic connection as an exited socket worker.
fn complete(d: &mut Desk, cx: &mut TestAppContext) {
    let until = Instant::now() + Duration::from_secs(5);
    while d.access.scanning() && Instant::now() < until {
        d.session
            .read_with(cx, |s, _| d.access.poll_scan(Some(s), Instant::now()));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!d.access.scanning());
}

#[gpui::test]
fn exact_scan_late_scope_change_and_disconnect_discard_the_worker_result(cx: &mut TestAppContext) {
    let mut d = setup(cx);
    fs::write(d.project.join(FILE), MARKER).unwrap();
    let (sent, id) = ask(&mut d, cx);
    d.decide(id, true, Instant::now(), cx).unwrap();
    d.template(None, "OTHER={{canary_alias}}\n");
    complete(&mut d, cx);
    assert!(matches!(sent.reply(), Answer::Failure(Code::PlanChanged)));
    assert!(d.access.scan_display().is_none());

    let (sent, id) = ask(&mut d, cx);
    d.decide(id, true, Instant::now(), cx).unwrap();
    drop(sent);
    complete(&mut d, cx);
    assert!(d.access.scan_display().is_none());
    let (sent, id) = ask(&mut d, cx);
    d.decide(id, true, Instant::now(), cx).unwrap();
    d.access.pause_project(&d.key(None), Instant::now());
    assert!(matches!(sent.reply(), Answer::Failure(Code::Cancelled)));
    assert!(d.access.scan_display().is_none());
}

#[gpui::test]
fn exact_scan_distinguishes_all_skipped_from_no_matches(cx: &mut TestAppContext) {
    let mut d = setup(cx);
    let (sent, id) = ask(&mut d, cx);
    d.decide(id, true, Instant::now(), cx).unwrap();
    complete(&mut d, cx);
    let report = d.access.scan_display().unwrap();
    assert!(report.text.contains("No files could be examined.") && !report.text.contains("No matches"));
    assert!(matches!(sent.reply(),Answer::Success(ResultBody::Scanned{examined:0,skipped,..}) if skipped.len()==1));
}

#[gpui::test]
fn exact_scan_consent_distinguishes_named_default_and_shows_unambiguous_paths(cx: &mut TestAppContext) {
    let mut d = setup(cx);
    d.template(Some("default"), "SAMPLE={{canary_alias}}\n");
    d.bind(Some("default"), "canary_alias", 0, "Password", cx);
    d.attach(1, &d.access.clients()[0].id, Role::Terminal);
    let file = "a\u{200b}b.txt";
    fs::write(d.project.join(file), MARKER).unwrap();
    for (environment, expected) in [
        (None, "Environment: default (.env.oxidevault)"),
        (Some("default"), "Environment: named default (.env.oxidevault.default)"),
    ] {
        let sent = d.send(
            1,
            Operation::ScanExact {
                project: d.project.to_str().unwrap().into(),
                environment: environment.map(str::to_owned),
                paths: vec![file.into()],
            },
            cx,
        );
        let card = d.access.pending(Instant::now()).expect("comparison");
        assert!(card.details.iter().any(|detail| detail == expected));
        d.decide(card.id, true, Instant::now(), cx).unwrap();
        complete(&mut d, cx);
        assert!(matches!(
            sent.reply(),
            Answer::Success(ResultBody::Scanned { examined: 1, .. })
        ));
        let report = d.access.scan_display().unwrap();
        assert!(report.text.contains("a\\u{200b}b.txt:1 — canary_alias"));
        assert!(!report.text.contains(file));
        d.access.dismiss_scan(report.generation);
    }
}
