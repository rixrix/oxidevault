// @see docs/specs/400-cli-and-terminal/spec.md [FR-7] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
#[test]
fn redirected_view_has_no_screen_or_control_sequences() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_oxidevault-tui"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Next:"));
    assert!(!output.stderr.contains(&27));
}
