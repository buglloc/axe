//! Signal delivery for the shell that owns a native worker process.

use std::collections::HashMap;
use std::io::{self, Read as _};
use std::os::fd::{AsFd as _, AsRawFd as _, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};

use nix::errno::Errno;
use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal, sigaction};

// Both ends live until worker exit. A signal can arrive on another thread even
// while its trap is being removed; its writer must never refer to a recycled fd.
static PIPE: OnceLock<(UnixStream, UnixStream)> = OnceLock::new();
static WRITER: AtomicI32 = AtomicI32::new(-1);
static OWNER: AtomicI32 = AtomicI32::new(0);
static PENDING: AtomicU64 = AtomicU64::new(0);

extern "C" fn notify(number: libc::c_int) {
    // A forked file opener closes inherited fds and may reuse the writer's number.
    // SAFETY: getpid takes no arguments and is async-signal-safe.
    if unsafe { libc::getpid() } != OWNER.load(Ordering::Relaxed) {
        return;
    }
    let Some(mask) = 1u64.checked_shl(number as u32) else {
        return;
    };
    if PENDING.fetch_or(mask, Ordering::Relaxed) & mask == 0 {
        let saved = Errno::last_raw();
        let byte = 1u8;
        // SAFETY: the installed handler has a process-lifetime nonblocking writer;
        // write is async-signal-safe. A full socket is already readable.
        unsafe { libc::write(WRITER.load(Ordering::Relaxed), (&raw const byte).cast(), 1) };
        Errno::set_raw(saved);
    }
}

fn initialize() -> io::Result<()> {
    if PIPE.get().is_none() {
        let pair = UnixStream::pair()?;
        pair.0.set_nonblocking(true)?;
        pair.1.set_nonblocking(true)?;
        PIPE.get_or_init(|| {
            OWNER.store(nix::unistd::getpid().as_raw(), Ordering::Relaxed);
            WRITER.store(pair.1.as_raw_fd(), Ordering::Relaxed);
            pair
        });
    }
    Ok(())
}

fn reader() -> Option<BorrowedFd<'static>> {
    PIPE.get().map(|(reader, _)| reader.as_fd())
}

fn drain_wakeup() {
    if let Some((reader, _)) = PIPE.get() {
        let mut reader = reader;
        let mut bytes = [0; 128];
        loop {
            match reader.read(&mut bytes) {
                Ok(0) => break,
                Ok(_) => (),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => (),
                Err(_) => break,
            }
        }
    }
}

pub(crate) fn take_pending() -> u64 {
    drain_wakeup();
    PENDING.swap(0, Ordering::Relaxed)
}

pub(crate) fn pending_number() -> Option<u8> {
    let mask = PENDING.load(Ordering::Relaxed);
    (mask != 0).then(|| mask.trailing_zeros() as u8)
}

/// Waits for a trapped signal without consuming the shell's pending action.
/// The caller can cancel this wait when the job finishes first.
pub async fn wait_for_trap(fd: BorrowedFd<'static>) -> io::Result<u8> {
    let owned = fd.try_clone_to_owned()?;
    // SAFETY: this registration exclusively owns the duplicate until deregistration.
    let input = unsafe { tokio::io::unix::AsyncFd::register(owned) }.map_err(io::Error::from)?;
    loop {
        if let Some(number) = pending_number() {
            return Ok(number);
        }
        let mut ready = input.readable().await?;
        drain_wakeup();
        ready.clear_ready();
    }
}

#[derive(Default)]
pub(crate) struct ProcessTraps {
    previous: HashMap<Signal, SigAction>,
    child_handler: Option<signal_hook_registry::SigId>,
    caught: u64,
}

impl ProcessTraps {
    pub(crate) fn reader(&self) -> Option<BorrowedFd<'static>> {
        (self.caught != 0).then(reader).flatten()
    }

    pub(crate) fn set(&mut self, signal: Signal, command: Option<&str>) -> io::Result<()> {
        if matches!(signal, Signal::SIGKILL | Signal::SIGSTOP) {
            return Ok(());
        }
        let bit = 1u64
            .checked_shl(signal as u32)
            .ok_or(io::ErrorKind::Unsupported)?;
        if signal == Signal::SIGCHLD {
            // Tokio also needs SIGCHLD to reap children. Never replace its action
            // or install SIG_IGN (which would let the kernel discard exit status).
            if let Some(id) = self.child_handler.take() {
                signal_hook_registry::unregister(id);
            }
            if command.is_some_and(|s| !s.is_empty()) {
                initialize()?;
                // SAFETY: notify only changes lock-free atomics and writes one byte.
                self.child_handler = Some(unsafe {
                    signal_hook_registry::register(libc::SIGCHLD, || notify(libc::SIGCHLD))?
                });
            }
        } else if let Some(command) = command {
            let handler = if command.is_empty() {
                SigHandler::SigIgn
            } else {
                // Returning to a faulting instruction with the signal swallowed
                // can loop forever; don't replace Rust's synchronous fault actions.
                if matches!(
                    signal,
                    Signal::SIGSEGV | Signal::SIGILL | Signal::SIGFPE | Signal::SIGBUS
                ) {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "cannot catch synchronous faults",
                    ));
                }
                initialize()?;
                SigHandler::Handler(notify)
            };
            let action = SigAction::new(handler, SaFlags::SA_RESTART, SigSet::empty());
            // SAFETY: notify is an async-signal-safe C handler; SIG_IGN is a kernel disposition.
            let previous = unsafe { sigaction(signal, &action) }?;
            self.previous.entry(signal).or_insert(previous);
        } else if let Some(previous) = self.previous.remove(&signal) {
            // SAFETY: restore the disposition obtained for this signal from sigaction.
            unsafe { sigaction(signal, &previous) }?;
        }
        if command.is_some_and(|s| !s.is_empty()) {
            self.caught |= bit;
        } else {
            self.caught &= !bit;
            PENDING.fetch_and(!bit, Ordering::Relaxed);
        }
        Ok(())
    }
}
