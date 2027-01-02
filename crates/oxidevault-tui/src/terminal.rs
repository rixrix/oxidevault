//! Guard all terminal state, including partial setup and unwinding.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-7] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
use crossterm::{
    cursor::Show,
    event::{DisableBracketedPaste, EnableBracketedPaste},
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use std::{
    io::{self, IsTerminal},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) fn interactive() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal() && !std::env::var_os("TERM").is_some_and(|v| v == "dumb")
}

// The panic hook runs before unwinding drops the guard. Leave the screen once.
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(super) struct Screen;
impl Screen {
    pub(super) fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        ACTIVE.store(true, Ordering::Release);
        let guard = Self;
        execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
        Ok(guard)
    }
}
// @see docs/specs/400-cli-and-terminal/spec.md [FR-7] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
fn restore() {
    if !ACTIVE.swap(false, Ordering::AcqRel) {
        return;
    }
    let _ = terminal::disable_raw_mode();
    let _ = execute!(io::stdout(), DisableBracketedPaste, Show, LeaveAlternateScreen);
}
impl Drop for Screen {
    fn drop(&mut self) {
        restore();
    }
}

#[derive(Default)]
pub(super) struct Signals {
    pub(super) quit: Arc<AtomicBool>,
    pub(super) suspend: Arc<AtomicBool>,
}
impl Signals {
    pub(super) fn listen() -> io::Result<Self> {
        let flags = Self::default();
        #[cfg(unix)]
        {
            use signal_hook::{
                consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM, SIGTSTP},
                flag,
            };
            for sig in [SIGINT, SIGTERM, SIGHUP, SIGQUIT] {
                flag::register(sig, flags.quit.clone())?;
            }
            flag::register(SIGTSTP, flags.suspend.clone())?;
        }
        Ok(flags)
    }
    pub(super) fn stopping(&self) -> bool {
        self.quit.load(Ordering::Relaxed)
    }
    pub(super) fn pause(&self) -> bool {
        self.suspend.swap(false, Ordering::Relaxed)
    }
}

pub(super) fn install_panic_hook() {
    use std::io::Write as _;
    std::panic::set_hook(Box::new(|_| {
        restore();
        let _ = writeln!(io::stderr(), "OxideVault watch stopped unexpectedly.");
    }));
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "Run in a disposable pseudo-terminal and verify terminal modes from the parent"]
    fn panic_restores() {
        assert!(super::interactive());
        super::install_panic_hook();
        let result = std::panic::catch_unwind(|| {
            let _screen = super::Screen::enter().unwrap();
            panic!("synthetic panic");
        });
        assert!(result.is_err());
        assert!(!crossterm::terminal::is_raw_mode_enabled().unwrap());
    }
}
