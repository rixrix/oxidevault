//! `describe` against a scripted desktop. Every value is synthetic.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]

#![cfg(target_os = "macos")]

use std::fs;
use std::io;

use oxidevault_access::protocol::{BindingState, Code, DescribedKey, KeyKind, Operation, ResultBody};

#[path = "fixtures/harness.rs"]
#[allow(dead_code, reason = "each test file uses part of the shared harness")]
mod harness;

use harness::{Done, LITERAL, Setup, golden};

fn key(name: &str, alias: Option<&str>, purpose: Option<&str>, state: BindingState) -> DescribedKey {
    DescribedKey {
        name: name.into(),
        kind: if alias.is_some() {
            KeyKind::Vault
        } else {
            KeyKind::Literal
        },
        alias: alias.map(Into::into),
        purpose: purpose.map(Into::into),
        state,
    }
}

fn run(setup: &Setup, args: &[&str], answer: &Result<Vec<DescribedKey>, Code>) -> io::Result<Done> {
    let done = setup.answered(&mut setup.cli(args), b"", |op| match op {
        Operation::Describe { .. } => Some(answer.clone().map(|keys| ResultBody::Described { keys })),
        _ => None,
    })?;
    done.assert_no_value();
    Ok(done)
}

fn document(done: &Done) -> serde_json::Value {
    serde_json::from_str(done.stdout.trim_end()).expect("stdout is one JSON document")
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
#[test]
fn the_keys_are_listed_with_kind_alias_purpose_and_state() -> io::Result<()> {
    let setup = Setup::new()?;
    let keys = Ok(vec![
        key(
            "API_TOKEN",
            Some("api"),
            Some("Token for the example API"),
            BindingState::Ready,
        ),
        key("DB_PASSWORD", Some("db"), None, BindingState::Missing),
        key("PORT", None, Some("Where the server listens"), BindingState::Ready),
    ]);
    let text = run(&setup, &["describe"], &keys)?;
    assert_eq!(text.code, Some(0));
    golden("describe.stdout", &text.stdout);
    golden("describe.stderr", &text.stderr);
    let json = run(&setup, &["describe", "--json"], &keys)?;
    let value = document(&json);
    assert_eq!(json.code, Some(0));
    assert_eq!(value["project"], setup.project.to_str().unwrap());
    assert_eq!(
        value["keys"][0],
        serde_json::json!({
            "name": "API_TOKEN", "kind": "vault", "alias": "api",
            "purpose": "Token for the example API", "state": "ready"
        })
    );
    assert_eq!(value["keys"][2]["kind"], "literal");
    Ok(())
}

#[test]
fn a_folder_that_is_not_added_lists_the_same_keys_as_not_ready() -> io::Result<()> {
    let setup = Setup::new()?;
    fs::write(
        setup.project.join(".env.oxidevault"),
        format!("# Where it listens\nPORT={LITERAL}\n# API_TOKEN={LITERAL}\nTEST_VALUE={{{{synthetic}}}}\n"),
    )?;
    let done = run(&setup, &["describe", "--json"], &Err(Code::MissingBinding))?;
    assert_eq!(done.code, Some(0));
    assert_eq!(
        document(&done)["keys"],
        serde_json::json!([
            {"name": "PORT", "kind": "literal", "purpose": "Where it listens", "state": "ready"},
            {"name": "TEST_VALUE", "kind": "vault", "alias": "synthetic", "state": "missing"},
        ])
    );
    Ok(())
}

#[test]
fn a_commented_out_assignment_reaches_no_output() -> io::Result<()> {
    let setup = Setup::new()?;
    fs::write(
        setup.project.join(".env.oxidevault"),
        format!(
            "# export\tAPI_TOKEN={LITERAL}\nA={{{{demo}}}}\n# # API_TOKEN={LITERAL}\nB=demo\n# Set MODE=test\nC=1\n"
        ),
    )?;
    for args in [&["describe"][..], &["describe", "--json"]] {
        // `run` checks that no marker is in either stream.
        let done = run(&setup, args, &Err(Code::MissingBinding))?;
        assert_eq!(done.code, Some(0));
        assert!(done.stdout.contains("Set MODE=test"));
    }
    Ok(())
}

/// The protocol lists names of up to 128 bytes. A longer one is legal in a template, so both
/// a folder that is added and one that is not must say the same about it.
#[test]
fn a_name_too_long_to_list_is_named_before_the_desktop_is_asked() -> io::Result<()> {
    let setup = Setup::new()?;
    let file = setup.project.join(".env.oxidevault");
    let (fits, long) = ("K".repeat(128), "K".repeat(129));
    let missing = Err(Code::MissingBinding);
    for template in [format!("{fits}=1\n"), format!("A={{{{{fits}}}}}\n")] {
        fs::write(&file, template)?;
        assert_eq!(run(&setup, &["describe"], &missing)?.code, Some(0));
    }
    for template in [format!("{long}=1\n"), format!("A={{{{{long}}}}}\n")] {
        fs::write(&file, template)?;
        for answer in [missing.clone(), Err(Code::InvalidRequest)] {
            let done = run(&setup, &["describe", "--json"], &answer)?;
            assert_eq!(
                (done.code, &document(&done)["error"]),
                (Some(2), &"invalid_template".into())
            );
            assert_eq!(
                document(&done)["next_step"],
                "Shorten that name in .env.oxidevault to 128 bytes or less."
            );
            assert!(done.stderr.contains("longer than 128 bytes"));
        }
        // Other commands still take the template.
        let checked = setup.drive(&mut setup.cli(&["check", "--offline"]), b"", |_| Ok(()))?;
        assert_eq!(checked.code, Some(0), "{}", checked.stderr);
    }
    Ok(())
}

#[test]
fn a_refusal_and_a_missing_template_print_one_document() -> io::Result<()> {
    let setup = Setup::new()?;
    let args = ["describe", "--json"];
    let done = run(&setup, &args, &Err(Code::Locked))?;
    assert_eq!((done.code, &document(&done)["error"]), (Some(3), &"locked".into()));
    let named = run(&setup, &["describe", "--env", "staging", "--json"], &Err(Code::Locked))?;
    assert_eq!(
        (named.code, &document(&named)["error"]),
        (Some(2), &"no_template".into())
    );
    assert_eq!(document(&named)["keys"], serde_json::json!([]));
    let invalid = setup.drive(setup.cli(&args).env("OXIDEVAULT_CLIENT", "Not valid"), b"", |_| Ok(()))?;
    assert_eq!(invalid.code, Some(2));
    assert!(document(&invalid)["error"].is_string());
    Ok(())
}
