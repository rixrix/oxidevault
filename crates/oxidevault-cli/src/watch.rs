//! Only launch the companion installed beside this executable.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-7] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
use super::{Failure, guide::Guidance};
use std::io::{self, IsTerminal as _};
use std::process::Command;

// @see docs/specs/400-cli-and-terminal/spec.md [FR-7] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
pub(super) fn launch() -> Result<(), Failure> {
    if !io::stdin().is_terminal()
        || !io::stdout().is_terminal()
        || std::env::var_os("TERM").is_some_and(|v| v == "dumb")
    {
        return Err(Failure::input("watch requires an interactive terminal")
            .with_next(Guidance::new("run oxidevault-cli watch in a terminal without pipes.")));
    }
    let missing = || {
        Failure::input("cannot start the full-screen view")
            .with_next(Guidance::new("install oxidevault-tui beside oxidevault-cli."))
    };
    let path = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|_| missing())?
        .with_file_name(format!("oxidevault-tui{}", std::env::consts::EXE_SUFFIX));
    let mut view = Command::new(path);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        let _ = view.exec();
        Err(missing())
    }
    #[cfg(not(unix))]
    if view.status().map_err(|_| missing())?.success() {
        Ok(())
    } else {
        Err(missing())
    }
}
