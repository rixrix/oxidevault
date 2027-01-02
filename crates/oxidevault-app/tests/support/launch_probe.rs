//! Standalone Rust child for the desktop environment-release integration test.
//!
//! @see docs/specs/400-cli-and-terminal/spec.md [FR-5]
//! @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::process::ExitCode;

// @see docs/specs/400-cli-and-terminal/spec.md [FR-5]
// @see docs/specs/400-cli-and-terminal/design.md [DES-RUN]
fn main() -> ExitCode {
    let Some(value) = std::env::var_os("SAMPLE") else {
        return ExitCode::FAILURE;
    };
    let Some(value) = value.to_str() else {
        return ExitCode::FAILURE;
    };
    let mut digest = DefaultHasher::new();
    value.hash(&mut digest);
    // The fingerprint is the first argument. The terminal's own `CALLER` must not arrive.
    let matches = std::env::args().nth(1).as_deref() == Some(&digest.finish().to_string())
        && std::env::var_os("CALLER").is_none()
        && std::env::args()
            .skip(2)
            .eq(["two words", "literal=argument"].map(String::from));
    if matches && std::fs::write("rust-started", b"ok").is_ok() {
        ExitCode::from(17)
    } else {
        ExitCode::FAILURE
    }
}
