//! Shared harness of the subprocess tests: a scripted desktop on the OS-verified transport,
//! a disposable profile and project, the schema check for `--json` and the golden files.
//! Every value is synthetic.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

use oxidevault_access::credential;
use oxidevault_access::protocol::{
    Bearer, BindingState, Code, Operation, Reply, ResultBody, read_request, write_reply,
};
use oxidevault_access::transport::LocalListener;

#[path = "../../../oxidevault-access/tests/support/scripted_broker.rs"]
pub(crate) mod scripted_broker;

use scripted_broker::{Environment, Script, serve};

pub(crate) const WAITING: &str = "Waiting for approval in OxideVault (60 s)…";
/// Stands for a vault field value and for a literal pasted into a template.
pub(crate) const MARKER: &str = "SYNTHETIC_FIELD_MARKER";
pub(crate) const LITERAL: &str = "SYNTHETIC_LITERAL_MARKER";

pub(crate) struct Done {
    pub(crate) code: Option<i32>,
    /// The signal that ended the client, if one did.
    pub(crate) signal: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl Done {
    // @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
    // @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
    pub(crate) fn assert_no_value(&self) {
        for text in [&self.stdout, &self.stderr] {
            assert!(!text.contains(MARKER) && !text.contains(LITERAL));
        }
    }
}

pub(crate) struct Setup {
    _tmp: tempfile::TempDir,
    pub(crate) root: PathBuf,
    pub(crate) project: PathBuf,
    pub(crate) listener: Option<LocalListener>,
    /// When the last client itself had ended. The end of its output can come seconds later:
    /// a program that another test starts at the same moment may inherit the pipe.
    pub(crate) ended: Cell<Option<SystemTime>>,
}

impl Setup {
    /// A paired profile, a listening endpoint and a project whose default template
    /// declares one literal and the alias `synthetic`.
    pub(crate) fn new() -> io::Result<Self> {
        let tmp = tempfile::tempdir_in("/private/tmp")?;
        let root = tmp.path().join("profile");
        let project = tmp.path().join("project");
        credential::save(&root, &Bearer::new(bearer())?)?;
        fs::create_dir(&project)?;
        fs::write(
            project.join(".env.oxidevault"),
            format!("PORT={LITERAL}\nTEST_VALUE={{{{synthetic}}}}\n"),
        )?;
        let listener = LocalListener::bind(&root.join("ipc"))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            _tmp: tmp,
            root,
            project,
            listener: Some(listener),
            ended: Cell::new(None),
        })
    }

    pub(crate) fn cli(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_oxidevault-cli"));
        cmd.current_dir(&self.project)
            .env("OXIDEVAULT_ACCESS_DIR", &self.root)
            .env("OV_CLI_POLL_MS", "1")
            .env("TZ", "UTC")
            .args(args);
        cmd
    }

    /// One environment of this project, as the scripted broker knows it.
    pub(crate) fn script(
        &self,
        environment: Option<&str>,
        bindings: &[(&str, BindingState)],
        release: Result<(), Code>,
    ) -> Script {
        let known = Environment {
            bindings: bindings
                .iter()
                .map(|(alias, state)| ((*alias).to_owned(), *state))
                .collect(),
            // A release carries every key of the template: the default one also declares PORT.
            release: release.map(|()| {
                let mut values = BTreeMap::from([("TEST_VALUE".to_owned(), MARKER.to_owned())]);
                if environment.is_none() {
                    values.insert("PORT".to_owned(), "8080".to_owned());
                }
                values
            }),
        };
        Script {
            pairing_use: oxidevault_access::protocol::PairingUse::Person,
            bearer: bearer(),
            project: self.project.to_str().expect("UTF-8 temporary path").to_owned(),
            environments: BTreeMap::from([(environment.map(str::to_owned), known)]),
            show: Ok(()),
            release: oxidevault_access::protocol::Release::Approved,
            projects: Ok(Vec::new()),
        }
    }

    /// Run the client to completion. `connection` answers each connection it opens, in order.
    pub(crate) fn drive(
        &self,
        cmd: &mut Command,
        input: &[u8],
        mut connection: impl FnMut(&mut UnixStream) -> io::Result<()>,
    ) -> io::Result<Done> {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // Held open until the client exits: a terminal echoes an end of input.
        let mut stdin = child.stdin.take().expect("piped input");
        stdin.write_all(input)?;
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            match self.listener.as_ref().map(LocalListener::accept) {
                Some(Ok(mut stream)) => {
                    // Darwin refuses socket options once the client has already closed its end.
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                    connection(&mut stream)?;
                }
                Some(Err(err)) if err.kind() != ErrorKind::WouldBlock => return Err(err),
                _ => {
                    if child.try_wait()?.is_some() {
                        self.ended.set(Some(SystemTime::now()));
                        break;
                    }
                    if Instant::now() >= end {
                        child.kill()?;
                        child.wait()?;
                        return Err(io::Error::other("the client did not finish"));
                    }
                    sleep(Duration::from_millis(5));
                }
            }
        }
        drop(stdin);
        let out = child.wait_with_output()?;
        Ok(Done {
            code: out.status.code(),
            signal: std::os::unix::process::ExitStatusExt::signal(&out.status),
            stdout: String::from_utf8(out.stdout).expect("UTF-8 output"),
            stderr: String::from_utf8(out.stderr).expect("UTF-8 diagnostics"),
        })
    }

    /// Run the client against one script. Returns the operations the broker saw.
    pub(crate) fn scripted(&self, args: &[&str], script: &Script) -> io::Result<(Done, Vec<String>)> {
        let mut seen = Vec::new();
        let done = self.drive(&mut self.cli(args), b"", |stream| {
            seen.extend(serve(stream, script)?);
            Ok(())
        })?;
        Ok((done, seen))
    }

    /// Run the client against a broker that accepts the credential and answers every
    /// later request from `reply`. For the states the shared script cannot express.
    pub(crate) fn answered(
        &self,
        cmd: &mut Command,
        input: &[u8],
        mut reply: impl FnMut(&Operation) -> Option<Result<ResultBody, Code>>,
    ) -> io::Result<Done> {
        self.drive(cmd, input, |stream| {
            loop {
                let request = match read_request(stream) {
                    Ok(request) => request,
                    Err(err) if matches!(err.kind(), ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset) => {
                        return Ok(());
                    }
                    Err(err) => return Err(err),
                };
                let answer = match request.operation() {
                    Operation::Authenticate { .. } => Ok(session()),
                    // `None` closes the connection without an answer.
                    operation => match reply(operation) {
                        Some(answer) => answer,
                        None => return Ok(()),
                    },
                };
                let frame = match answer {
                    Ok(body) => Reply::success(request.id(), body)?,
                    Err(code) => Reply::failure(request.id(), code)?,
                };
                write_reply(stream, &frame)?;
            }
        })
    }
}

/// The version 4 answer to `authenticate`.
pub(crate) fn session() -> ResultBody {
    ResultBody::Session {
        build: scripted_broker::SYNTHETIC_BUILD.into(),
    }
}

pub(crate) fn bearer() -> String {
    "91".repeat(32)
}

pub(crate) fn ready(names: &[&str]) -> ResultBody {
    ResultBody::Bindings {
        bindings: names
            .iter()
            .map(|name| ((*name).to_owned(), BindingState::Ready))
            .collect(),
    }
}

/// The frozen schema of `status --json`, owned by the access crate.
pub(crate) fn status_schema() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../../oxidevault-access/tests/fixtures/status.schema.json"
    ))
    .expect("schema fixture")
}

/// A check of a value against the subset of JSON Schema the fixture uses. An unknown
/// keyword fails, so the fixture cannot state a rule that nothing checks.
pub(crate) fn conforms(value: &serde_json::Value, schema: &serde_json::Value, root: &serde_json::Value) -> bool {
    use serde_json::{Value, json};
    let schema = schema.as_object().expect("schema object");
    schema.iter().all(|(keyword, rule)| match keyword.as_str() {
        "$schema" | "title" | "description" | "$defs" => true,
        "additionalProperties" => rule == &json!(false),
        "$ref" => {
            let name = rule
                .as_str()
                .and_then(|path| path.strip_prefix("#/$defs/"))
                .expect("local reference");
            conforms(value, &root["$defs"][name], root)
        }
        "type" => {
            let named = |name: &Value| match name.as_str().expect("type name") {
                "object" => value.is_object(),
                "array" => value.is_array(),
                "string" => value.is_string(),
                "boolean" => value.is_boolean(),
                "null" => value.is_null(),
                other => panic!("unsupported type {other}"),
            };
            rule.as_array()
                .map_or_else(|| named(rule), |names| names.iter().any(named))
        }
        "enum" => rule.as_array().expect("enum list").contains(value),
        "required" => rule
            .as_array()
            .expect("required list")
            .iter()
            .all(|key| value.get(key.as_str().expect("key")).is_some()),
        "properties" => value.as_object().is_none_or(|object| {
            let known = rule.as_object().expect("properties");
            object.iter().all(|(key, member)| match known.get(key) {
                Some(shape) => conforms(member, shape, root),
                None => schema.get("additionalProperties") != Some(&json!(false)),
            })
        }),
        "items" => value
            .as_array()
            .is_none_or(|items| items.iter().all(|item| conforms(item, rule, root))),
        "maxItems" => value
            .as_array()
            .is_none_or(|items| items.len() as u64 <= rule.as_u64().expect("count")),
        "minLength" => value
            .as_str()
            .is_none_or(|text| text.chars().count() as u64 >= rule.as_u64().expect("length")),
        "maxLength" => value
            .as_str()
            .is_none_or(|text| text.chars().count() as u64 <= rule.as_u64().expect("length")),
        other => panic!("unsupported schema keyword {other}"),
    })
}

/// The one JSON document on stdout. Parsed, never compared by key order. It must match
/// the schema fixture and the typed document, and hold no value.
pub(crate) fn status_json(done: &Done) -> serde_json::Value {
    let schema = status_schema();
    let text = done.stdout.trim_end_matches(['\r', '\n']);
    let value: serde_json::Value = serde_json::from_str(text).expect("stdout is exactly one JSON document");
    assert!(
        conforms(&value, &schema, &schema),
        "stdout does not match the schema fixture"
    );
    let typed: oxidevault_access::status::StatusDocument =
        serde_json::from_value(value.clone()).expect("the typed status document reads it");
    assert!(typed.consistent(), "the document contradicts itself");
    done.assert_no_value();
    value
}

/// Compare `actual` with `tests/fixtures/golden/<name>`. Every line is at most 80 columns.
/// With `OXIDEVAULT_UPDATE_GOLDEN` set the file is written instead, and the diff is reviewed.
pub(crate) fn golden(name: &str, actual: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/golden")
        .join(name);
    for line in actual.lines() {
        assert!(line.chars().count() <= 80, "{name}: a line is wider than 80 columns");
    }
    if std::env::var_os("OXIDEVAULT_UPDATE_GOLDEN").is_some() {
        fs::write(&path, actual).expect("write golden file");
    }
    let expected = fs::read_to_string(&path).unwrap_or_else(|_| panic!("golden file {name} is missing"));
    assert_eq!(actual, expected, "{name} differs from its golden file");
}

impl Setup {
    /// Text with this setup's folders replaced by fixed names, so a golden file is stable.
    pub(crate) fn normalized(&self, text: &str) -> String {
        text.replace(self.project.to_str().expect("UTF-8 path"), "/synthetic/project")
            .replace(self.root.to_str().expect("UTF-8 path"), "/synthetic/profile")
    }
}

impl Setup {
    /// Run the client against a broker that accepts the credential and answers every later
    /// request with the frame `frame` builds from the request ID. The shared script cannot
    /// build a refusal that states a wait, and a test needs frames the encoder never writes,
    /// such as a wait outside the bounds. Each frame is written as the transport frames it:
    /// four bytes of little-endian length, then the JSON.
    pub(crate) fn refused(&self, cmd: &mut Command, frame: impl Fn(&str) -> serde_json::Value) -> io::Result<Done> {
        self.drive(cmd, b"", |stream| {
            loop {
                let request = match read_request(stream) {
                    Ok(request) => request,
                    Err(err) if matches!(err.kind(), ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset) => {
                        return Ok(());
                    }
                    Err(err) => return Err(err),
                };
                if matches!(request.operation(), Operation::Authenticate { .. }) {
                    write_reply(stream, &Reply::success(request.id(), session())?)?;
                    continue;
                }
                let body = serde_json::to_vec(&frame(request.id())).map_err(io::Error::other)?;
                let length = u32::try_from(body.len()).map_err(io::Error::other)?;
                stream.write_all(&length.to_le_bytes())?;
                stream.write_all(&body)?;
            }
        })
    }
}

/// A refusal frame as the encoder writes it, at this protocol version.
pub(crate) fn refusal(id: &str, code: &str, extra: &serde_json::Value) -> serde_json::Value {
    let mut frame = serde_json::json!({"v": oxidevault_access::protocol::VERSION, "id": id, "ok": false, "code": code});
    if let (Some(frame), Some(extra)) = (frame.as_object_mut(), extra.as_object()) {
        frame.extend(extra.clone());
    }
    frame
}
