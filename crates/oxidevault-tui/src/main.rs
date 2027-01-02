// OxideVault · rixrix/oxidevault · OVLT-4F564C54
//! Read-only local access monitor. Only the desktop can decide a request.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-7] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
mod terminal;
mod view;

use crossterm::event;
use oxidevault_access::protocol::{Code, ResultBody};
use ratatui::{Terminal, backend::CrosstermBackend};
use std::io::Write as _;
use std::{
    io,
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use view::{Action, Model};

// @see docs/specs/400-cli-and-terminal/spec.md [FR-7] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
#[cfg(target_os = "macos")]
fn poll(label: Option<&str>) -> Result<ResultBody, Code> {
    use oxidevault_access::{
        protocol::Operation,
        terminal_client::{Client, Failure},
        view::access_root,
    };
    let map = |e| match e {
        Failure::Unpaired | Failure::PairingUnreadable => Code::Unpaired,
        Failure::Refused(code, ..) => code,
        _ => Code::Unavailable,
    };
    let root = access_root().ok_or(Code::Unavailable)?;
    let folder = label.map_or_else(|| root.clone(), |name| root.join("clients").join(name));
    let mut connection = Client::open(&root, Duration::from_secs(1)).map_err(map)?;
    connection.authenticate(&folder).map_err(map)?;
    let (_, body) = connection.request(Operation::ClientOverview {}).map_err(map)?;
    match body {
        ResultBody::Overview { .. } => Ok(body),
        _ => Err(Code::Unavailable),
    }
}
// @see docs/specs/400-cli-and-terminal/spec.md [FR-7] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-WATCH]
#[cfg(not(target_os = "macos"))]
fn poll(_: Option<&str>) -> Result<ResultBody, Code> {
    Err(Code::Unavailable)
}

const TICK: Duration = Duration::from_millis(80);
fn screen(signals: &terminal::Signals, label: Option<String>) -> io::Result<Action> {
    let _guard = terminal::Screen::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let mut model = Model::new(
        label.as_deref().unwrap_or("default"),
        std::env::var_os("NO_COLOR").is_none(),
    );
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        loop {
            let started = Instant::now();
            if tx.send((started, poll(label.as_deref()))).is_err() {
                break;
            }
            thread::sleep(Duration::from_secs(1).saturating_sub(started.elapsed()));
        }
    });
    let (keys, input) = mpsc::sync_channel(32);
    let stopped = Arc::new(AtomicBool::new(false));
    let stop = stopped.clone();
    let reader = thread::spawn(move || -> io::Result<()> {
        while !stop.load(Ordering::Relaxed) {
            if event::poll(TICK)? && keys.send(event::read()?).is_err() {
                break;
            }
        }
        Ok(())
    });
    let result = (|| {
        loop {
            if signals.stopping() {
                return Ok(Action::Quit);
            }
            if signals.pause() {
                return Ok(Action::Suspend);
            }
            if let Ok((time, data)) = rx.try_recv() {
                model.replace(time, data);
            }
            model.expire(Instant::now());
            terminal.draw(|f| model.draw(f))?;
            match input.recv_timeout(TICK) {
                Ok(event) => match model.update(&event) {
                    Action::Continue => {}
                    other => return Ok(other),
                },
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(io::Error::other("terminal input ended")),
            }
        }
    })();
    stopped.store(true, Ordering::Relaxed);
    drop(input);
    reader.join().map_err(|_| io::Error::other("input failed"))??;
    result
}

fn run(label: Option<&str>) -> io::Result<()> {
    let signals = terminal::Signals::listen()?;
    terminal::install_panic_hook();
    while screen(&signals, label.map(str::to_owned))? == Action::Suspend {
        #[cfg(unix)]
        signal_hook::low_level::raise(signal_hook::consts::SIGSTOP)?;
    }
    Ok(())
}

fn main() -> ExitCode {
    if !terminal::interactive() {
        let _ = writeln!(
            io::stderr(),
            "Watch requires an interactive terminal.\nNext: run oxidevault-cli watch in a terminal without pipes."
        );
        return ExitCode::from(2);
    }
    let label = match std::env::var("OXIDEVAULT_CLIENT") {
        Err(std::env::VarError::NotPresent) => None,
        Ok(name) if oxidevault_access::template::valid_client_label(&name) => Some(name),
        _ => {
            let _ = writeln!(io::stderr(), "Invalid client label.\nNext: check OXIDEVAULT_CLIENT.");
            return ExitCode::from(2);
        }
    };
    if run(label.as_deref()).is_err() {
        let _ = writeln!(
            io::stderr(),
            "Cannot use this terminal.\nNext: reopen the terminal and retry watch."
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
