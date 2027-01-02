//! Starting the approved program, in one of two ways: replace this process with it, or stay
//! as its parent and filter what it prints.
//!
//! A detached child gets a session of its own, so it has no controlling terminal and none
//! on its standard streams. It is not isolated in any other way. A program that opens a
//! terminal by its device name can still write to it, and a signal that cannot be caught
//! ends this process and not the child. With explicit `--mask` this process is a worker.
//! It watches the launcher so killing the launcher still ends the group.
//!
//! # Whose process a signal reaches
//!
//! The child's number is its own from the start until this process waits for it, also while
//! it has exited and not been waited for. A detached child leads a process group of that
//! number in a session of its own, so until then the group can hold only the child and
//! processes that it started. After the wait the system may give the number to any process.
//!
//! So there is one rule, and [`Control`] keeps it with one lock: a signal is sent to the
//! number or its group only while the lock is held and the child has not been waited for,
//! and the child is waited for only while the lock is held. The exit is seen without
//! waiting, and the wait is the last thing this process does with the child.
//!
//! Every way out of this process after the child has exited goes through that wait: the
//! end of [`Running::wait`], and a signal that ends this process. The wait ends a detached
//! child's group first. A signal that cannot be caught is the one exception, and it leaves
//! the group as it is.
//!
//! # What a detached child leaves behind
//!
//! A detached child holds the released values, and so does every process it started. When
//! the child has exited, by itself or not, the rest of its group is told to end at once and
//! is ended [`END_AFTER`] later, before this process ends. A process that left the group,
//! for a session or a group of its own, is not reached. Nothing of this applies to an
//! attached child, whose group is the caller's.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-MASK]

use std::convert::Infallible;
use std::ffi::CString;
use std::fs::File;
use std::io::{self, ErrorKind, IsTerminal as _, PipeReader, PipeWriter, Read as _, Write as _};
use std::os::fd::{AsFd, AsRawFd as _};
use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::spawn::{PosixSpawnAttr, PosixSpawnFileActions, PosixSpawnFlags, posix_spawn};
use nix::sys::event::{EvFlags, EventFilter, FilterFlag, KEvent, Kqueue};
use nix::sys::signal::{SigSet, SigmaskHow, Signal, kill, killpg, raise};
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::{Pid, execve, getpgrp, tcgetpgrp};
use zeroize::Zeroizing;

use crate::mask::{CHUNK, Filter, Forms};

pub(crate) mod launcher;

/// `POSIX_SPAWN_SETSID` of `spawn.h`: start the child in a new session.
const NEW_SESSION: i32 = 0x0400;
/// `POSIX_SPAWN_CLOEXEC_DEFAULT` of `spawn.h`: close every descriptor that no file action names.
const CLOSE_OTHERS: i32 = 0x4000;
/// Both streams share one deadline measured from observed child exit.
const CUTOFF: Duration = Duration::from_secs(2);
/// How long a child that was told to end may take before it is ended.
const END_AFTER: Duration = Duration::from_secs(2);
/// How often to look again at something that gives no event.
const LOOK: Duration = Duration::from_millis(10);

/// The program with the exact arguments and environment it receives, in either way.
pub(crate) struct Prepared {
    pub(crate) path: CString,
    pub(crate) args: Zeroizing<Vec<CString>>,
    pub(crate) environment: Zeroizing<Vec<CString>>,
}

impl Prepared {
    /// Replace this process. It returns only on failure. Unlike `execvp`, it has no fallback
    /// that passes an unrecognized executable to a shell. The process keeps its working folder.
    pub(crate) fn replace(&self) -> io::Result<Infallible> {
        execve(&self.path, &self.args, &self.environment).map_err(io::Error::from)
    }
}

/// Which streams the parent filters, and whether the child is detached from the terminal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Form {
    /// A new session, no terminal on a standard stream, both streams filtered.
    Detached,
    /// The caller's session. Only the named streams are filtered.
    Attached { stdout: bool, stderr: bool },
}

/// How a started command ended.
#[derive(Debug)]
pub(crate) enum Ended {
    Status(i32),
    Signal(Signal),
    /// Output could not be filtered or written. The child was told to end.
    OutputFailed,
}

/// Where the child is in its life.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Life {
    Running,
    /// It has exited and was not waited for, so its number is still its own.
    Exited,
    /// It was waited for. Its number may be another process's by now.
    Waited,
}

struct Held {
    life: Life,
    /// When output failed and the child was told to end. This one value is both the
    /// record of the failure and the forced end that it owes, and it changes only under
    /// the lock, so whoever holds the lock sees both or neither.
    asked: Option<Instant>,
    /// When a detached child was seen to have exited and the rest of its group was told to
    /// end. Like `asked` it owes the forced end of the group, and it records no failure.
    left: Option<Instant>,
    /// What the wait for the child gave. Two threads may ask for it.
    status: Option<Result<WaitStatus, Errno>>,
}

impl Held {
    /// Since when the child's group has been told to end, if it has.
    fn told(&self) -> Option<Instant> {
        match (self.asked, self.left) {
            (Some(asked), Some(left)) => Some(asked.min(left)),
            (asked, left) => asked.or(left),
        }
    }
}

/// The one place that signals the child and waits for it. See the rule at the top.
struct Control {
    held: Mutex<Held>,
    child: Pid,
    detached: bool,
}

impl Control {
    fn new(child: Pid, detached: bool) -> Self {
        Self {
            held: Mutex::new(Held {
                life: Life::Running,
                asked: None,
                left: None,
                status: None,
            }),
            child,
            detached,
        }
    }

    fn hold(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Send to the child, or to its whole group when it has one of its own. Nothing is
    /// sent once the child has been waited for. The caller holds the lock, which `held`
    /// shows.
    fn send(&self, held: &MutexGuard<'_, Held>, signal: Signal) -> bool {
        if held.life == Life::Waited {
            return false;
        }
        let _ = if self.detached {
            killpg(self.child, signal)
        } else {
            kill(self.child, signal)
        };
        true
    }

    /// Output cannot be filtered or written: tell the child to end, and end it when it has
    /// not done so after [`END_AFTER`].
    fn fail(this: &Arc<Self>) {
        {
            let mut held = this.hold();
            if held.asked.is_some() {
                return;
            }
            held.asked = Some(Instant::now());
            this.send(&held, Signal::SIGTERM);
        }
        let later = Arc::clone(this);
        let waiting = thread::Builder::new().spawn(move || {
            thread::sleep(END_AFTER);
            later.end();
        });
        if waiting.is_err() {
            this.end();
        }
    }

    /// End the child, and with a detached one every process of its group. A process that
    /// left that group, and any that an attached child started, is not reached.
    fn end(&self) {
        self.send(&self.hold(), Signal::SIGKILL);
    }

    /// The exit cannot be seen without waiting, so the rule cannot be kept for longer:
    /// end the child and its group now, while the number is certainly its own.
    fn end_now(&self) {
        let mut held = self.hold();
        held.asked.get_or_insert_with(Instant::now);
        self.send(&held, Signal::SIGKILL);
    }

    /// Whether output failed.
    fn failed(&self) -> bool {
        Self::failed_in(&self.hold())
    }

    /// Whether a failure of output is on record, as a holder of the lock sees it.
    fn failed_in(held: &MutexGuard<'_, Held>) -> bool {
        held.asked.is_some()
    }

    /// The child was seen to have exited. What a detached child left in its group is told
    /// to end, and [`Control::wait`] ends it.
    fn exited(&self) {
        let mut held = self.hold();
        if held.life == Life::Running {
            held.life = Life::Exited;
            if self.detached {
                held.left = Some(Instant::now());
                self.send(&held, Signal::SIGTERM);
            }
        }
    }

    /// The time of what a detached child left in its group is over: end it now, also while
    /// output is still being written. The child is not waited for here, so its number and
    /// its group stay its own.
    fn end_left(&self) {
        let held = self.hold();
        if held.left.is_some() {
            self.send(&held, Signal::SIGKILL);
        }
    }

    /// One signal that this process received. Interrupt and quit are not sent on to an
    /// attached child when the terminal may have sent them to both. After the child has
    /// ended the signal ends this process, and not before it has done what it owes: when
    /// the child's group was told to end, it is ended now, with no time left to do so by
    /// itself, and the child is waited for.
    fn pass_on(&self, signal: Signal) {
        let held = self.hold();
        let over = held.life != Life::Running;
        let to_both = || matches!(signal, Signal::SIGINT | Signal::SIGQUIT) && in_foreground();
        if self.detached || !(over || to_both()) {
            self.send(&held, signal);
        }
        if !over {
            return;
        }
        if held.told().is_some() {
            self.send(&held, Signal::SIGKILL);
        }
        drop(held);
        let _ = self.wait();
        end_by(signal);
    }

    /// Wait for the child, which gives up its number. When a detached child's group was told
    /// to end, because output failed or because the child exited, it is ended first: it gets
    /// what is left of [`END_AFTER`] while a process of it is alive, and then no choice.
    /// The child is waited for once, and every later call gives the same status.
    fn wait(&self) -> Result<WaitStatus, Errno> {
        loop {
            let mut held = self.hold();
            if let Some(status) = held.status {
                return status;
            }
            if self.detached
                && held.life == Life::Exited
                && let Some(asked) = held.told()
                // Fails once no process of the group is alive.
                && killpg(self.child, None).is_ok()
            {
                if asked.elapsed() < END_AFTER {
                    drop(held);
                    thread::sleep(LOOK);
                    continue;
                }
                self.send(&held, Signal::SIGKILL);
            }
            match waitpid(self.child, Some(WaitPidFlag::WNOHANG)) {
                Ok(WaitStatus::StillAlive) | Err(Errno::EINTR) => {
                    drop(held);
                    thread::sleep(LOOK);
                }
                other => {
                    held.life = Life::Waited;
                    held.status = Some(other);
                    return other;
                }
            }
        }
    }
}

/// Sees the child exit without waiting for it.
struct Watch(Kqueue);

impl Watch {
    fn new() -> io::Result<Self> {
        Ok(Self(Kqueue::new()?))
    }

    /// Block until `child` has exited. Only its parent may ask, and only before it has
    /// waited for the child: until then no other process has the number.
    fn exit(&self, child: Pid) -> Result<(), Errno> {
        let number = usize::try_from(child.as_raw()).map_err(|_| Errno::EINVAL)?;
        let ask = [KEvent::new(
            number,
            EventFilter::EVFILT_PROC,
            EvFlags::EV_ADD,
            FilterFlag::NOTE_EXIT,
            0,
            0,
        )];
        let mut told = ask;
        loop {
            match self.0.kevent(&ask, &mut told, None) {
                Ok(0) | Err(Errno::EINTR) => {}
                Err(err) => return Err(err),
                Ok(_) => {
                    let event = told[0];
                    if !event.flags().contains(EvFlags::EV_ERROR) {
                        return Ok(());
                    }
                    // The system finds no running process of this number: it has exited.
                    return match i32::try_from(event.data()).map(Errno::from_raw) {
                        Ok(Errno::ESRCH) => Ok(()),
                        Ok(err) => Err(err),
                        Err(_) => Err(Errno::EINVAL),
                    };
                }
            }
        }
    }
}

/// Fails the command unless the stream was copied to its end, so a panic counts as a failure.
struct Guard {
    control: Arc<Control>,
    done: bool,
}

impl Guard {
    /// Takes the whole guard, so a closure that calls it holds the guard and not a copy of
    /// its flag.
    fn finish(mut self, result: &io::Result<()>) {
        self.done = result.is_ok();
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if !self.done {
            Control::fail(&self.control);
        }
    }
}

/// Whether a key press at the terminal reaches this process: it has a controlling terminal
/// and is in its foreground group. An attached child is in the same group, so the terminal
/// sends interrupt and quit to both. A signal sent to this process alone while it is in the
/// foreground cannot be told from a key press, and is not passed on.
///
/// The system does not say whether a signal was sent to this process or to its whole
/// group. Away from the foreground it may be either. One sent to the group has reached an
/// attached child already and is passed on all the same, because one sent to this process
/// alone has to be. A detached child is in no group of the caller's, so it gets each
/// signal once.
fn in_foreground() -> bool {
    File::open("/dev/tty")
        .ok()
        .and_then(|terminal| tcgetpgrp(&terminal).ok())
        .is_some_and(|group| group == getpgrp())
}

/// How far the copying of one stream is.
#[derive(Default)]
struct Progress {
    done: AtomicBool,
    // A blocked write may return while the other stream is draining. Once abandoned,
    // this copier must never read another chunk or flush its filter tail.
    abandoned: AtomicBool,
}

/// One stream that is being copied, as the waiting thread sees it.
struct Copying {
    progress: Arc<Progress>,
    /// The end that the copying thread reads, to ask about and never to read.
    source: PipeReader,
    /// Closing this end wakes the poll of an abandoned stream without changing the other.
    cancel: PipeWriter,
}

impl Copying {
    /// Whether its thread is done, with the whole stream or not.
    fn is_done(&self) -> bool {
        self.progress.done.load(Ordering::SeqCst)
    }

    /// Whether another process can still write to the stream. A stream that nobody can
    /// write to holds a known rest, and waiting for it to be written is waiting for the
    /// reader of this process's output. When the system does not say, the answer is yes,
    /// which keeps the wait short.
    fn has_writer(&self) -> bool {
        let mut asked = [PollFd::new(self.source.as_fd(), PollFlags::POLLIN)];
        match poll(&mut asked, PollTimeout::ZERO) {
            Ok(_) => !asked[0]
                .revents()
                .is_some_and(|flags| flags.contains(PollFlags::POLLHUP)),
            Err(_) => true,
        }
    }
}

/// Says that a copying thread is done, also when it panicked.
struct Done {
    progress: Arc<Progress>,
    tell: mpsc::Sender<()>,
}

impl Drop for Done {
    fn drop(&mut self) {
        self.progress.done.store(true, Ordering::SeqCst);
        let _ = self.tell.send(());
    }
}

/// Readiness is only a hint. Another writer can fill the pipe before our write.
/// Use a separate descriptor without the global stderr lock or changing the shell's
/// file status flags. The client exits even if the best-effort write never returns.
fn say_dropped() {
    let Ok(stderr) = duplicate(io::stderr()) else {
        return;
    };
    let mut ready = [PollFd::new(stderr.as_fd(), PollFlags::POLLOUT)];
    if !matches!(poll(&mut ready, PollTimeout::ZERO), Ok(1))
        || !ready[0]
            .revents()
            .is_some_and(|flags| flags.contains(PollFlags::POLLOUT))
    {
        return;
    }
    write_notice(stderr);
}

fn write_notice(mut stderr: impl io::Write + Send + 'static) {
    let (sent, done) = mpsc::channel();
    if thread::Builder::new()
        .spawn(move || {
            let _ = stderr.write_all(
                b"oxidevault-cli: the command ended and a process it left behind kept its output open.\n\
              Output that was still unread 2 seconds later was dropped.\n",
            );
            let _ = sent.send(());
        })
        .is_ok()
    {
        let _ = done.recv_timeout(Duration::from_millis(50));
    }
}

fn forwarded() -> SigSet {
    [Signal::SIGINT, Signal::SIGQUIT, Signal::SIGTERM, Signal::SIGHUP]
        .into_iter()
        .collect()
}

/// End this process as the child ended. A signal that the caller ignores has no effect, and
/// then the status says it, as a shell does.
pub(crate) fn end_by(signal: Signal) -> ! {
    // Any other signal would leave a crash report of this process beside the child's own.
    if matches!(signal, Signal::SIGINT | Signal::SIGTERM | Signal::SIGHUP) {
        let one: SigSet = [signal].into_iter().collect();
        let _ = one.thread_unblock();
        let _ = raise(signal);
    }
    process::exit(128 + signal as i32)
}

/// Whether both of the caller's streams are one file. A socket has no number that tells it
/// from another one, so two sockets always count as two.
fn same_file(first: &File, second: &File) -> bool {
    match (first.metadata(), second.metadata()) {
        (Ok(first), Ok(second)) => {
            !first.file_type().is_socket()
                && first.ino() != 0
                && (first.dev(), first.ino(), first.rdev()) == (second.dev(), second.ino(), second.rdev())
        }
        _ => false,
    }
}

fn duplicate(stream: impl AsFd) -> io::Result<File> {
    stream.as_fd().try_clone_to_owned().map(File::from)
}

/// The owner can abandon a stream at any time. Wake a blocked poll as well as
/// checking between writes. A blocking write already in the kernel may finish.
fn ready(fd: &impl AsFd, event: PollFlags, cancel: &PipeReader) -> io::Result<bool> {
    let mut waiting = [
        PollFd::new(fd.as_fd(), event),
        PollFd::new(cancel.as_fd(), PollFlags::POLLIN),
    ];
    loop {
        match poll(&mut waiting, PollTimeout::NONE) {
            Ok(_) => return Ok(!waiting[1].any().unwrap_or(true)),
            Err(Errno::EINTR) => {}
            Err(err) => return Err(err.into()),
        }
    }
}

fn write_all(to: &mut File, mut bytes: &[u8], cancel: &PipeReader, progress: &Progress) -> io::Result<()> {
    while !bytes.is_empty() && !progress.abandoned.load(Ordering::SeqCst) {
        match to.write(bytes) {
            Err(_) if progress.abandoned.load(Ordering::SeqCst) => return Ok(()),
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(written) => bytes = &bytes[written..],
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                if !ready(to, PollFlags::POLLOUT, cancel)? {
                    return Ok(());
                }
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// Only natural EOF resolves a pending match. Cancellation discards any held
/// prefix, even if a late writer closes the pipe while the sink is blocked.
fn copy(
    mut from: PipeReader,
    cancel: &PipeReader,
    mut to: File,
    forms: Arc<Forms>,
    progress: &Progress,
) -> io::Result<()> {
    let mut filter = Filter::new(forms);
    let mut buffer = Zeroizing::new(vec![0; CHUNK]);
    let mut out = Zeroizing::new(Vec::with_capacity(CHUNK));
    while !progress.abandoned.load(Ordering::SeqCst) && ready(&from, PollFlags::POLLIN, cancel)? {
        let count = match from.read(&mut buffer[..]) {
            Ok(count) => count,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        out.clear();
        if count == 0 {
            filter.finish(&mut out);
            return write_all(&mut to, &out, cancel, progress);
        }
        filter.push(&buffer[..count], &mut out);
        write_all(&mut to, &out, cancel, progress)?;
    }
    Ok(())
}

/// One filtered stream: the end the child writes to, the end that is read, and the target.
struct Stream {
    from: PipeReader,
    to: File,
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-6] [NFR-2]
// @see docs/specs/400-cli-and-terminal/design.md [DES-MASK]
/// Start `program` as a child of this process. On an error nothing was started and the
/// caller may still report it. The returned value must be waited for.
pub(crate) fn start(
    program: &Prepared,
    form: Form,
    forms: Forms,
    launcher: Option<&launcher::Launcher>,
) -> io::Result<Running> {
    let detached = form == Form::Detached;
    let (take_out, take_err) = match form {
        Form::Detached => (true, true),
        Form::Attached { stdout, stderr } => (stdout, stderr),
    };
    let mut actions = PosixSpawnFileActions::init()?;
    let null;
    if detached {
        if io::stdin().is_terminal() {
            null = File::open("/dev/null")?;
            actions.add_dup2(null.as_raw_fd(), 0)?;
        } else {
            // Named here, so it stays open when the others close.
            actions.add_dup2(0, 0)?;
        }
    }
    let (out, err) = (duplicate(io::stdout())?, duplicate(io::stderr())?);
    let together = take_out && take_err && same_file(&out, &err);
    let mut streams = Vec::with_capacity(2);
    // The write ends close in this process as soon as the child holds its own.
    let mut write_ends: Vec<PipeWriter> = Vec::with_capacity(2);
    let mut pipe = |to: File, targets: &[i32]| -> io::Result<()> {
        let (from, end) = io::pipe()?;
        for target in targets {
            actions.add_dup2(end.as_raw_fd(), *target)?;
        }
        streams.push(Stream { from, to });
        write_ends.push(end);
        Ok(())
    };
    if together {
        pipe(out, &[1, 2])?;
    } else {
        if take_out {
            pipe(out, &[1])?;
        }
        if take_err {
            pipe(err, &[2])?;
        }
    }
    let mut waits = Vec::with_capacity(streams.len());
    for stream in &streams {
        waits.push((io::pipe()?, stream.from.try_clone()?));
    }
    // Made before the start, so a failure here starts nothing.
    let watch = Watch::new()?;

    let mut flags = PosixSpawnFlags::POSIX_SPAWN_SETSIGDEF | PosixSpawnFlags::POSIX_SPAWN_SETSIGMASK;
    if detached {
        flags |= PosixSpawnFlags::from_bits_retain(NEW_SESSION | CLOSE_OTHERS);
    }
    let mut attributes = PosixSpawnAttr::init()?;
    attributes.set_flags(flags)?;
    // The Rust runtime ignores a broken pipe, and a child inherits that. Only this one is
    // reset: a caller may ignore another one on purpose, as `nohup` does.
    attributes.set_sigdefault(&[Signal::SIGPIPE].into_iter().collect())?;
    // From here a signal waits for the thread that forwards it. Until here it ended this process.
    let registration = launcher.map(launcher::Launcher::before_start).transpose()?;
    let before = forwarded().thread_swap_mask(SigmaskHow::SIG_BLOCK)?;
    let started = attributes.set_sigmask(&before).and_then(|()| {
        posix_spawn(
            program.path.as_c_str(),
            &actions,
            &attributes,
            &program.args,
            &program.environment,
        )
    });
    let child = match started {
        Ok(child) => child,
        Err(err) => {
            let _ = before.thread_set_mask();
            return Err(err.into());
        }
    };
    drop(write_ends);

    let control = Arc::new(Control::new(child, detached));
    if let Some(mut held) = registration {
        *held = Some(Arc::clone(&control));
    }
    let forms = Arc::new(forms);
    let mut copies = Vec::with_capacity(streams.len());
    let (tell, done) = mpsc::channel();
    for (Stream { from, to }, ((stop, cancel), source)) in streams.into_iter().zip(waits) {
        let forms = Arc::clone(&forms);
        let progress = Arc::new(Progress::default());
        let finished = Done {
            progress: Arc::clone(&progress),
            tell: tell.clone(),
        };
        // Dropped with the closure when no thread can start, which counts as a failure.
        let guard = Guard {
            control: Arc::clone(&control),
            done: false,
        };
        let copying = thread::Builder::new().spawn(move || {
            guard.finish(&copy(from, &stop, to, forms, &finished.progress));
            drop(finished);
        });
        if copying.is_ok() {
            copies.push(Copying {
                progress,
                source,
                cancel,
            });
        }
    }
    drop(tell);
    let waiting = Arc::clone(&control);
    let forwarding = thread::Builder::new().spawn(move || {
        while let Ok(signal) = forwarded().wait() {
            waiting.pass_on(signal);
        }
    });
    if forwarding.is_err() {
        Control::fail(&control);
    }
    Ok(Running {
        control,
        watch,
        copies,
        done,
    })
}

/// A started command.
pub(crate) struct Running {
    control: Arc<Control>,
    watch: Watch,
    copies: Vec<Copying>,
    /// One message for each copying thread that is done.
    done: mpsc::Receiver<()>,
}

impl Running {
    /// See the child exit, write what is left of its output, and only then wait for it.
    ///
    /// Each stream is judged by itself, once, [`CUTOFF`] after the child. One that no process
    /// can write to any more is written out however slowly it is read, so a slow reader loses
    /// nothing of it. One that another process still holds is given up, also when its last
    /// output could not be written by then, and it costs the other stream nothing.
    ///
    /// Only the output may wait for its reader. What a detached child left in its group is
    /// ended at [`CUTOFF`] in either case, before the wait for the reader goes on.
    pub(crate) fn wait(self) -> Ended {
        if self.watch.exit(self.control.child).is_err() {
            self.control.end_now();
            let _ = self.control.wait();
            return Ended::OutputFailed;
        }
        let exited = Instant::now();
        self.control.exited();
        let mut dropped = false;
        // A thread sets its flag before it sends, so a message that is still to come follows
        // every flag that is not set here.
        while !self.copies.iter().all(Copying::is_done) {
            match self.done.recv_timeout(CUTOFF.saturating_sub(exited.elapsed())) {
                Ok(()) => {}
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    // Asked before the group is ended: after that no stream has a writer there.
                    let mut owed = Vec::new();
                    for copy in self.copies.into_iter().filter(|copy| !copy.is_done()) {
                        if copy.has_writer() {
                            copy.progress.abandoned.store(true, Ordering::SeqCst);
                            drop(copy.cancel);
                            dropped = true;
                        } else {
                            owed.push(copy);
                        }
                    }
                    if !owed.is_empty() {
                        // The wait below lasts for as long as the reader likes.
                        self.control.end_left();
                    }
                    while !owed.iter().all(Copying::is_done) {
                        if self.done.recv().is_err() {
                            break;
                        }
                    }
                    break;
                }
            }
        }
        let status = self.control.wait();
        // A panic has already failed the command through its guard.
        if self.control.failed() {
            return Ended::OutputFailed;
        }
        if dropped {
            say_dropped();
        }
        match status {
            Ok(WaitStatus::Exited(_, code)) => Ended::Status(code),
            Ok(WaitStatus::Signaled(_, signal, _)) => Ended::Signal(signal),
            _ => Ended::OutputFailed,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
    use std::process::Command;

    use super::*;

    fn control(of: &process::Child, detached: bool, life: Life) -> Arc<Control> {
        let control = Control::new(Pid::from_raw(i32::try_from(of.id()).expect("a number")), detached);
        control.hold().life = life;
        Arc::new(control)
    }

    /// Simulate a write that blocks just after a successful readiness probe.
    /// Hold the sink until the bounded caller returns, then let the worker finish.
    #[test]
    fn a_stalled_notice_write_has_a_bounded_wait() {
        struct Stalled {
            started: mpsc::Sender<()>,
            resume: mpsc::Receiver<()>,
        }
        impl io::Write for Stalled {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.started.send(()).expect("announce write");
                self.resume.recv().expect("release sink");
                Ok(bytes.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (started, writing) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let (sent, returned) = mpsc::channel();
        let caller = thread::spawn(move || {
            write_notice(Stalled { started, resume });
            let _ = sent.send(());
        });
        writing.recv_timeout(Duration::from_secs(2)).expect("write started");
        let result = returned.recv_timeout(Duration::from_secs(1));
        release.send(()).expect("writer still blocked");
        caller.join().expect("notice caller");
        result.expect("notice waited for the stalled write");
    }

    /// Another thread may already be blocked writing to stderr. Even with a writable
    /// descriptor, waiting for its Rust lock must not stall command cleanup.
    #[test]
    fn the_dropped_output_notice_does_not_wait_for_the_stderr_lock() {
        let (sent, received) = mpsc::channel();
        let stderr = io::stderr().lock();
        let worker = thread::spawn(move || {
            say_dropped();
            let _ = sent.send(());
        });
        let result = received.recv_timeout(Duration::from_secs(1));
        drop(stderr);
        worker.join().expect("notice thread");
        result.expect("notice waited for stderr");
    }

    /// A process of this test stands for whatever was given the child's number after the
    /// wait. It leads a group of that number, so a signal to the number or to the group
    /// would end it. No number is reused here.
    #[test]
    fn nothing_is_signalled_once_the_child_has_been_waited_for() -> io::Result<()> {
        let mut other = Command::new("/bin/sleep").arg("30").process_group(0).spawn()?;
        for detached in [false, true] {
            let control = control(&other, detached, Life::Waited);
            Control::fail(&control);
            control.end();
            control.end_now();
            for signal in [Signal::SIGTERM, Signal::SIGKILL, Signal::SIGINT] {
                assert!(!control.send(&control.hold(), signal));
            }
        }
        // Past the time at which a child that was told to end is ended.
        thread::sleep(END_AFTER + Duration::from_millis(300));
        assert!(other.try_wait()?.is_none(), "a signal reached the other process");

        // The same calls do end a child that was not waited for, in either form.
        for (detached, life) in [(false, Life::Running), (true, Life::Running), (true, Life::Exited)] {
            let mut own = Command::new("/bin/sleep").arg("30").process_group(0).spawn()?;
            control(&own, detached, life).end();
            assert_eq!(own.wait()?.signal(), Some(Signal::SIGKILL as i32));
        }
        other.kill()?;
        other.wait()?;
        Ok(())
    }

    /// Whoever holds the lock sees a failure of output and the forced end it owes together,
    /// or neither. The test holds the lock, as the thread that handles signals does, while
    /// another thread reports the failure.
    #[test]
    fn a_recorded_failure_is_never_seen_without_the_forced_end_it_owes() -> io::Result<()> {
        let child = Command::new("/bin/sleep").arg("30").spawn()?;
        let own = control(&child, false, Life::Running);
        let held = own.hold();
        let other = Arc::clone(&own);
        let failing = thread::spawn(move || Control::fail(&other));
        let until = Instant::now() + Duration::from_millis(300);
        while Instant::now() < until {
            assert_eq!(Control::failed_in(&held), held.asked.is_some());
            thread::sleep(Duration::from_millis(1));
        }
        assert!(!failing.is_finished(), "the failure waits for the lock");
        drop(held);
        failing.join().expect("the failure is recorded");
        let held = own.hold();
        assert!(Control::failed_in(&held) && held.asked.is_some());
        drop(held);
        // The test's own thread for the forced end is still to run. The child is waited for
        // through the control, so that thread finds it waited for and sends nothing.
        assert!(matches!(own.wait(), Ok(WaitStatus::Signaled(_, Signal::SIGTERM, _))));
        assert_eq!(own.hold().life, Life::Waited);
        assert!(!own.send(&own.hold(), Signal::SIGKILL));
        Ok(())
    }

    /// The thread that handles signals and the one that waits for the command may both wait
    /// for the child. Whichever is second learns the same status, and not that there is
    /// nothing to wait for, which would read as output that failed.
    #[test]
    fn both_who_wait_for_the_child_learn_its_status() -> io::Result<()> {
        let child = Command::new("/bin/sh").args(["-c", "exit 3"]).spawn()?;
        let own = control(&child, false, Life::Running);
        for _ in 0..2 {
            assert!(matches!(own.wait(), Ok(WaitStatus::Exited(_, 3))));
        }
        Ok(())
    }

    /// The exit is not seen while the child still runs. The system may tell of it a moment
    /// before the child can be waited for, and [`Control::wait`] looks again until it can.
    #[test]
    fn the_exit_is_not_seen_while_the_child_runs() -> io::Result<()> {
        let watch = Watch::new()?;
        for round in 0..40 {
            let begun = Instant::now();
            let child = Command::new("/bin/sleep").arg("0.2").spawn()?;
            let own = control(&child, false, Life::Running);
            watch.exit(own.child).expect("the exit is seen");
            assert!(
                begun.elapsed() >= Duration::from_millis(195),
                "round {round}: {:?}",
                begun.elapsed()
            );
            own.exited();
            assert!(matches!(own.wait(), Ok(WaitStatus::Exited(_, 0))), "round {round}");
        }
        Ok(())
    }

    /// The exit is seen while the child can still be waited for, also when it had exited
    /// before anyone looked.
    #[test]
    fn the_exit_is_seen_without_waiting_for_the_child() -> io::Result<()> {
        for script in ["exit 3", "/bin/sleep 0.3; exit 3"] {
            let mut child = Command::new("/bin/sh").args(["-c", script]).spawn()?;
            if script == "exit 3" {
                thread::sleep(Duration::from_millis(300));
            }
            let own = control(&child, false, Life::Running);
            Watch::new()?.exit(own.child).expect("the exit is seen");
            // It has exited, and its status is still there to collect.
            own.exited();
            assert!(matches!(own.wait(), Ok(WaitStatus::Exited(_, 3))));
            assert_eq!(own.hold().life, Life::Waited);
            // The standard library finds nothing left to wait for.
            assert!(child.try_wait().is_err());
        }
        Ok(())
    }
}
