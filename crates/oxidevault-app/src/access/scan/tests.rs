// @see docs/specs/320-approvals/spec.md [FR-6] [NFR-1]
// @see docs/specs/320-approvals/design.md [DES-SCOPE]
// @see docs/specs/410-agent-tools/spec.md [FR-5]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]

use std::fs;
use std::io::{self, Cursor, Write as _};
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;

use super::*;
use crate::access::launch::directory_identity;

const SAMPLE: &str = "synthetic/scan 12345";
static RUNNING: AtomicBool = AtomicBool::new(false);

fn values() -> Vec<(String, Zeroizing<String>)> {
    vec![("sample".into(), Zeroizing::new(SAMPLE.into()))]
}

fn scan(root: &Path, paths: &[&str]) -> Result<(ResultBody, Report), Code> {
    let paths: Vec<_> = paths.iter().map(|p| (*p).to_owned()).collect();
    run(root, directory_identity(root)?, &paths, &values(), &RUNNING)
}

#[test]
fn confined_to_the_approved_directory_even_when_replaced() {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    let root = parent.join("project");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("file"), "original").unwrap();
    let id = directory_identity(&root).unwrap();
    let anchor = open_project(&root, id).unwrap();
    fs::rename(&root, parent.join("moved")).unwrap();
    fs::create_dir(&root).unwrap();
    fs::write(root.join("file"), SAMPLE).unwrap();
    assert!(matches!(
        run(&root, id, &["file".into()], &values(), &RUNNING),
        Err(Code::PlanChanged)
    ));
    let mut source = open_file(&anchor, "file").unwrap();
    let mut text = String::new();
    source.read_to_string(&mut text).unwrap();
    assert_eq!(text, "original");
    symlink(parent.join("moved"), parent.join("link")).unwrap();
    assert!(open_project(&parent.join("link"), id).is_err());
}

#[test]
fn rejects_traversal_and_skips_special_files_and_links() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::create_dir(root.join("dir")).unwrap();
    fs::write(root.join("dir/file"), SAMPLE).unwrap();
    fs::write(root.join("original"), SAMPLE).unwrap();
    fs::hard_link(root.join("original"), root.join("hard")).unwrap();
    symlink("dir", root.join("link")).unwrap();
    symlink("dir/file", root.join("alias")).unwrap();
    nix::unistd::mkfifo(&root.join("pipe"), Mode::S_IRUSR).unwrap();
    let _listener = UnixListener::bind(root.join("socket")).unwrap();
    for invalid in [
        "",
        "/dir/file",
        "dir/",
        "dir//file",
        "./file",
        "../file",
        "dir/../dir/file",
    ] {
        assert!(matches!(scan(&root, &[invalid]), Err(Code::InvalidRequest)));
    }
    let paths = [
        "alias",
        "dir",
        "dir/file",
        "hard",
        "link/file",
        "missing",
        "pipe",
        "socket",
    ];
    let (receipt, report) = scan(&root, &paths).unwrap();
    let ResultBody::Scanned { examined, skipped, .. } = receipt else {
        panic!()
    };
    assert_eq!(examined, 1);
    assert_eq!(skipped.len(), paths.len() - 1);
    for file in &skipped {
        assert_eq!(
            file.reason,
            if file.path == "missing" {
                SkipReason::Unreadable
            } else {
                SkipReason::NotAFile
            }
        );
    }
    assert_eq!(report.hits.len(), 1);
    assert_eq!(report.hits[0].path, "dir/file");
}

#[test]
fn threshold_counts_bytes_and_forms_preserve_the_start_line() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    assert_eq!(SAMPLE.len(), MIN_BYTES);
    let short = &SAMPLE[..MIN_BYTES - 1];
    let unicode = "é".repeat(10);
    let multiline = format!("prefix\n{SAMPLE}");
    let mut bound = values();
    for (alias, value) in [
        ("short", short),
        ("unicode", &unicode),
        ("long", &multiline),
        ("same", SAMPLE),
    ] {
        bound.push((alias.into(), Zeroizing::new(value.into())));
    }
    fs::write(
        root.join("file"),
        format!("{short}\n{unicode}\n{multiline}\nsynthetic%2Fscan%2012345\n"),
    )
    .unwrap();
    let id = directory_identity(&root).unwrap();
    let paths = ["file".into()];
    let (receipt, report) = run(&root, id, &paths, &bound, &RUNNING).unwrap();
    assert!(matches!(
        receipt,
        ResultBody::Scanned {
            examined: 1,
            not_compared: true,
            ..
        }
    ));
    let rows: Vec<_> = report.hits.iter().map(|hit| (hit.line, hit.alias.as_str())).collect();
    assert_eq!(
        rows,
        [
            (2, "unicode"),
            (3, "long"),
            (4, "sample"),
            (4, "same"),
            (5, "sample"),
            (5, "same")
        ]
    );
    let (receipt, report) = run(&root, id, &paths, &bound[1..2], &RUNNING).unwrap();
    assert!(matches!(receipt, ResultBody::Scanned { not_compared: true, .. }));
    assert!(report.hits.is_empty());
}

struct Probe<'a> {
    source: Cursor<Vec<u8>>,
    reads: Vec<usize>,
    cancel: Option<&'a AtomicBool>,
}

impl Read for Probe<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.source.read(buf)?;
        self.reads.push(n);
        if self.reads.len() == 2
            && let Some(cancel) = self.cancel
        {
            cancel.store(true, Ordering::Release);
        }
        Ok(n)
    }
}

#[test]
fn early_late_spanning_many_and_absent_take_the_same_reads() {
    let bound = values();
    let matcher = Matcher::new(&bound, &RUNNING).unwrap();
    let size = CHUNK * 2 + 7;
    for at in [Some(0), Some(CHUNK - 3), Some(size - SAMPLE.len()), None] {
        let mut bytes = vec![b'\n'; size];
        if let Some(i) = at {
            bytes[i..i + SAMPLE.len()].copy_from_slice(SAMPLE.as_bytes());
        }
        let mut probe = Probe {
            source: Cursor::new(bytes),
            reads: vec![],
            cancel: None,
        };
        let mut budget = MAX_SCAN_BYTES;
        let rows = compare(&mut probe, &matcher, &mut budget, &RUNNING).unwrap();
        assert_eq!(
            rows.iter().copied().collect::<Vec<_>>(),
            at.map(|i| (i + 1, 0)).into_iter().collect::<Vec<_>>()
        );
        assert_eq!(probe.reads, [CHUNK, CHUNK, 7, 0]);
    }
    let mut bytes = format!("{SAMPLE}\n").repeat(MAX_HITS + 2).into_bytes();
    bytes.resize(size, 0);
    let mut probe = Probe {
        source: Cursor::new(bytes),
        reads: vec![],
        cancel: None,
    };
    let mut budget = MAX_SCAN_BYTES;
    let rows = compare(&mut probe, &matcher, &mut budget, &RUNNING).unwrap();
    assert_eq!(rows.len(), MAX_HITS + 1);
    assert_eq!(probe.reads, [CHUNK, CHUNK, 7, 0]);
    let cancel = AtomicBool::new(false);
    probe.source.set_position(0);
    probe.reads.clear();
    probe.cancel = Some(&cancel);
    assert!(matches!(
        compare(&mut probe, &matcher, &mut budget, &cancel),
        Err(Code::Cancelled)
    ));
    assert_eq!(probe.reads, [CHUNK, CHUNK]);
}

#[test]
fn growth_after_open_uses_actual_bytes_and_rejects_a_partial_result() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = root.join("file");
    fs::write(&path, SAMPLE).unwrap();
    let matcher = Matcher::new(&values(), &RUNNING).unwrap();
    let mut file = File::open(&path).unwrap();
    let mut budget = file.metadata().unwrap().len();
    fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"x")
        .unwrap();
    assert!(matches!(
        read_file(&mut file, &matcher, &mut budget, &RUNNING),
        Err(Code::ResultTooLarge)
    ));
    assert_eq!(budget, 0);
    let mut budget = SAMPLE.len() as u64 + 1;
    let mut file = File::open(&path).unwrap();
    assert_eq!(read_file(&mut file, &matcher, &mut budget, &RUNNING).unwrap().len(), 1);
    assert_eq!(budget, 0);
    let mut file = File::open(&path).unwrap();
    assert!(matches!(
        read_file(&mut file, &matcher, &mut budget, &RUNNING),
        Err(Code::ResultTooLarge)
    ));
}

#[test]
fn capped_report_and_empty_report_have_the_same_receipt() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = root.join("file");
    let bytes = format!("{SAMPLE}\n").repeat(MAX_HITS + 1);
    fs::write(&path, &bytes).unwrap();
    let (hit, report) = scan(&root, &["file"]).unwrap();
    assert_eq!(report.hits.len(), MAX_HITS);
    assert!(report.truncated);
    fs::write(path, vec![b'x'; bytes.len()]).unwrap();
    let (miss, report) = scan(&root, &["file"]).unwrap();
    assert!(report.hits.is_empty());
    assert!(!report.truncated);
    assert_eq!(serde_json::to_vec(&hit).unwrap(), serde_json::to_vec(&miss).unwrap());
}

#[test]
fn retry_interrupted_reads_and_discard_a_file_that_fails_after_a_match() {
    struct Fault(u8);
    impl Read for Fault {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0 += 1;
            match self.0 {
                1 => Err(ErrorKind::Interrupted.into()),
                2 => SAMPLE.as_bytes().read(buf),
                _ => Err(ErrorKind::PermissionDenied.into()),
            }
        }
    }
    let matcher = Matcher::new(&values(), &RUNNING).unwrap();
    let mut budget = MAX_SCAN_BYTES;
    assert!(matches!(
        compare(&mut Fault(0), &matcher, &mut budget, &RUNNING),
        Err(Code::Incomplete)
    ));
    assert_eq!(MAX_SCAN_BYTES - budget, SAMPLE.len() as u64);
}

#[test]
fn encoded_forms_can_overlap_reads_without_crossing_files() {
    let mut bound = values();
    let matcher = Matcher::new(&bound, &RUNNING).unwrap();
    let mut budget = MAX_SCAN_BYTES;
    for encoded in [
        data_encoding::BASE64.encode(SAMPLE.as_bytes()),
        data_encoding::HEXLOWER.encode(SAMPLE.as_bytes()),
    ] {
        let mut bytes = vec![0; CHUNK - 2];
        bytes.extend_from_slice(encoded.as_bytes());
        let rows = compare(&mut bytes.as_slice(), &matcher, &mut budget, &RUNNING).unwrap();
        assert_eq!(rows, BTreeSet::from([(1, 0)]));
    }
    let (first, last) = SAMPLE.as_bytes().split_at(10);
    for mut part in [first, last] {
        assert!(compare(&mut part, &matcher, &mut budget, &RUNNING).unwrap().is_empty());
    }
    bound.push(("extra".into(), Zeroizing::new("z".repeat(MAX_VALUE_BYTES))));
    assert!(matches!(Matcher::new(&bound, &RUNNING), Err(Code::ResultTooLarge)));
}

#[test]
fn exact_scan_never_copies_a_bound_value_from_a_filename_or_alias() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let alias = "synthetic_canary_alias";
    let file = "synthetic%2Fscan%2012345.txt";
    fs::write(root.join(file), SAMPLE).unwrap();
    let values = [
        (alias.into(), Zeroizing::new(SAMPLE.into())),
        ("another".into(), Zeroizing::new(alias.into())),
    ];
    let (_, report) = run(
        &root,
        directory_identity(&root).unwrap(),
        &[file.into()],
        &values,
        &RUNNING,
    )
    .unwrap();
    assert_eq!(report.hits.len(), 1);
    assert!(report.hits[0].path == "[redacted]" && report.hits[0].alias == "[redacted]");
}
