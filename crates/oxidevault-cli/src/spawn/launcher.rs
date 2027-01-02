//! Keep a fully masked command under supervision when its caller kills the launcher.
//!
//! The launcher re-executes the same CLI in a separate group before authentication.
//! Only the worker makes a request or handles released values. Its parent owns no
//! copy of them. The worker still performs every normal check and masks both streams.
//! An uncatchable signal to the worker itself remains outside this guarantee.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-MASK]

use std::env;
use std::io;
use std::os::unix::process::CommandExt as _;
use std::process::{self, Command};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use nix::sys::signal::{SigSet, SigmaskHow};
use nix::sys::wait::WaitStatus;
use nix::unistd::{Pid, getppid, setsid};

use super::{Control, Watch, end_by, forwarded};

const WORKER: &str = "oxidevault-cli-mask-worker-";

/// The worker holds this across spawn and registration so loss of the launcher
/// cannot end the worker between creating a group and taking responsibility for it.
pub(crate) struct Launcher {
    parent: Pid,
    group: Mutex<Option<Arc<Control>>>,
}

impl Launcher {
    fn lock(&self) -> MutexGuard<'_, Option<Arc<Control>>> {
        self.group.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn before_start(&self) -> io::Result<MutexGuard<'_, Option<Arc<Control>>>> {
        let held = self.lock();
        if getppid() != self.parent {
            return Err(io::ErrorKind::Interrupted.into());
        }
        Ok(held)
    }

    fn observe(&self) {
        while getppid() == self.parent {
            thread::sleep(Duration::from_millis(50));
        }
        if let Some(control) = self.lock().as_ref() {
            control.end_now();
            let _ = control.wait();
        }
        process::exit(5);
    }
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-MASK]
/// Called only for explicit full masking. The name is a recursion marker, never
/// authorization. A caller choosing its own `argv[0]` cannot change the masking level.
pub(crate) fn supervise() -> io::Result<Arc<Launcher>> {
    let mut args = env::args_os();
    let name = args.next().ok_or(io::ErrorKind::InvalidInput)?;
    if let Some(marker) = name.to_str().and_then(|s| s.strip_prefix(WORKER)) {
        let (id, bits) = marker.split_once('-').ok_or(io::ErrorKind::InvalidInput)?;
        let restore = bits.parse::<u32>().map_err(|_| io::ErrorKind::InvalidInput)?;
        let parent = getppid();
        if parent.as_raw() <= 1 || id.parse::<i32>().ok() != Some(parent.as_raw()) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        // Leave the caller's session before opening the broker. A worker in a
        // background group of that session could stop on a diagnostic write
        // under TOSTOP. Until setsid we have no command to clean up.
        setsid()?;
        // Restore only the signals the launcher blocked itself. The command
        // must see the caller's original mask, even if it deliberately blocked INT.
        let unblock: SigSet = forwarded().iter().filter(|s| restore & (1 << *s as u32) != 0).collect();
        unblock.thread_unblock()?;
        let launcher = Arc::new(Launcher {
            parent,
            group: Mutex::new(None),
        });
        let observer = Arc::clone(&launcher);
        let (ready, started) = std::sync::mpsc::sync_channel(0);
        thread::Builder::new().spawn(move || {
            // Only the existing forwarding thread should receive these signals.
            if forwarded().thread_block().is_ok() && ready.send(()).is_ok() {
                observer.observe();
            }
        })?;
        started.recv().map_err(|_| io::ErrorKind::Interrupted)?;
        return Ok(launcher);
    }

    // A signal arriving during spawn stays pending until the forwarder is ready.
    let previous = forwarded().thread_swap_mask(SigmaskHow::SIG_BLOCK)?;
    let restore = forwarded()
        .iter()
        .filter(|s| !previous.contains(*s))
        .fold(0_u32, |bits, s| bits | (1 << s as u32));
    let worker = Command::new(env::current_exe()?)
        .arg0(format!("{WORKER}{}-{restore}", process::id()))
        .args(args)
        .spawn()?;
    let pid = Pid::from_raw(i32::try_from(worker.id()).map_err(|_| io::ErrorKind::InvalidData)?);
    let control = Arc::new(Control::new(pid, false));
    let receiver = Arc::clone(&control);
    thread::Builder::new().spawn(move || {
        while let Ok(signal) = forwarded().wait() {
            // The worker is outside the terminal's foreground group. Forward
            // even a terminal interrupt, and serialize against reaping its PID.
            if !receiver.send(&receiver.hold(), signal) {
                break;
            }
        }
    })?;
    // Block in the kernel instead of polling throughout long-running commands.
    // If observation fails, waitpid remains the authoritative wait.
    if let Ok(watch) = Watch::new() {
        let _ = watch.exit(pid);
    }
    match control.wait()? {
        WaitStatus::Exited(_, code) => process::exit(code),
        WaitStatus::Signaled(_, signal, _) => end_by(signal),
        _ => Err(io::ErrorKind::Other.into()),
    }
}
