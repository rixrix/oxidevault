// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
mod common;

use oxidevault_core::{Preservation, Vault};

use common::{FIXTURE_PASSWORD, fixture, password};

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
#[ignore = "diagnostic: prints the preservation report for each fixture"]
fn print_preservation_reports() {
    for name in ["interop-sample.kdbx", "kdbx31-minimal.kdbx"] {
        let vault = Vault::unlock(fixture(name), password(FIXTURE_PASSWORD)).expect("unlock");
        match vault.preservation() {
            Preservation::Writable { added } => {
                eprintln!("{name}: WRITABLE ({} added)", added.len());
                for i in added {
                    eprintln!("  + {i}");
                }
            }
            Preservation::ReadOnly { issues } => {
                eprintln!("{name}: READ-ONLY ({} issues)", issues.len());
                for i in issues {
                    eprintln!("  ! {i}");
                }
            }
        }
    }
}
