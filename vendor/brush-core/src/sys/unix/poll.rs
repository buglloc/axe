//! File descriptor polling utilities for timeout support.

use std::os::fd::{BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use nix::poll::{PollFd, PollFlags, PollTimeout, poll};

use crate::openfiles::OpenFile;

/// Lazily registers a nonblocking input descriptor after its first `WouldBlock`.
#[derive(Default)]
pub struct InputReadiness(Option<tokio::io::unix::AsyncFd<OwnedFd>>);

impl InputReadiness {
    /// Waits until a `WouldBlock` read should be retried, or returns `false` at the deadline.
    pub async fn wait(&mut self, file: &OpenFile, deadline: Option<Instant>) -> std::io::Result<bool> {
        let input = match &mut self.0 {
            Some(input) => input,
            slot @ None => {
                let Ok(fd) = file.try_borrow_as_fd() else {
                    // An in-memory stream can only be made ready by its writer.
                    tokio::task::yield_now().await;
                    return Ok(deadline.is_none_or(|deadline| Instant::now() < deadline));
                };
                // Two shell contexts may wait on the same open file independently.
                let owned = fd.try_clone_to_owned()?;
                // SAFETY: AsyncFd owns this duplicate, and nothing else can close or replace it.
                let input = unsafe { tokio::io::unix::AsyncFd::register(owned) }
                    .map_err(std::io::Error::from)?;
                slot.insert(input)
            }
        };

        let ready = input.readable();
        let mut guard = if let Some(deadline) = deadline {
            match tokio::time::timeout_at(deadline.into(), ready).await {
                Ok(result) => result?,
                Err(_) => return Ok(false),
            }
        } else {
            ready.await?
        };
        // A retry must re-arm registration even if a second reader drained the input.
        guard.clear_ready();
        Ok(true)
    }
}

/// Checks whether reads on the file return `WouldBlock` instead of blocking.
pub fn is_nonblocking(file: &OpenFile) -> bool {
    file.try_borrow_as_fd()
        .ok()
        .and_then(|fd| nix::fcntl::fcntl(fd, nix::fcntl::FcntlArg::F_GETFL).ok())
        .is_some_and(|flags| {
            nix::fcntl::OFlag::from_bits_truncate(flags).contains(nix::fcntl::OFlag::O_NONBLOCK)
        })
}

/// Polls an open file for input readability with a timeout.
///
/// Returns `Ok(true)` if data is available for reading, `Ok(false)` if the timeout
/// elapsed without data becoming available.
///
/// For regular files, always returns `Ok(true)` immediately since they're always
/// "ready" (matching bash behavior where `-t` has no effect on regular files).
///
/// # Arguments
///
/// * `file` - The open file to poll.
/// * `timeout` - Maximum time to wait. Use `Duration::ZERO` to check without blocking.
///
/// # Errors
///
/// Returns an error if polling fails or the file descriptor cannot be borrowed.
pub fn poll_for_input(file: &OpenFile, timeout: Duration) -> std::io::Result<bool> {
    let fd = file
        .try_borrow_as_fd()
        .map_err(|e| std::io::Error::other(e.to_string()))?;

    // Regular files are always ready - timeout has no effect (bash behavior).
    if is_regular_file(fd) {
        return Ok(true);
    }

    // Convert timeout to deadline for accurate time tracking across EINTR retries.
    let deadline = if timeout.is_zero() {
        // For zero timeout, use current instant so first check sees zero remaining.
        Some(Instant::now())
    } else {
        Some(Instant::now() + timeout)
    };

    let mut fds = [PollFd::new(fd, PollFlags::POLLIN)];
    Ok(poll_until_ready(&mut fds, deadline)? && input_ready(&fds[0]))
}

/// An event that can wake a worker's input read.
pub enum InputPoll {
    /// Input is ready to read or has no native descriptor.
    Ready,
    /// The worker's signal pipe is readable.
    Signal,
    /// No input was ready before the deadline.
    TimedOut,
}

/// Polls for input and gives pending signals priority over consuming more bytes.
pub fn poll_for_input_or_signal(
    input: Option<BorrowedFd<'_>>,
    signal: BorrowedFd<'_>,
    deadline: Option<Instant>,
) -> std::io::Result<InputPoll> {
    let signal = PollFd::new(signal, PollFlags::POLLIN);
    let Some(input) = input else {
        let mut fds = [signal];
        // A stream without a descriptor must be read directly.
        return Ok(if poll_until_ready(&mut fds, Some(Instant::now()))? {
            InputPoll::Signal
        } else {
            InputPoll::Ready
        });
    };

    let mut fds = [signal, PollFd::new(input, PollFlags::POLLIN)];
    if !poll_until_ready(&mut fds, deadline)? {
        return Ok(InputPoll::TimedOut);
    }
    if input_ready(&fds[0]) {
        return Ok(InputPoll::Signal);
    }
    if input_ready(&fds[1]) {
        return Ok(InputPoll::Ready);
    }
    Err(std::io::Error::from_raw_os_error(
        nix::errno::Errno::EBADF as i32,
    ))
}

fn input_ready(fd: &PollFd<'_>) -> bool {
    // On hangup/error, read to get the corresponding EOF/error.
    fd.revents().is_some_and(|events| {
        events.intersects(PollFlags::POLLIN | PollFlags::POLLHUP | PollFlags::POLLERR)
    })
}

fn poll_until_ready(fds: &mut [PollFd<'_>], deadline: Option<Instant>) -> std::io::Result<bool> {
    loop {
        // Calculate remaining time on each iteration to handle EINTR correctly.
        let timeout_ms = match deadline {
            Some(d) => {
                let remaining = d.saturating_duration_since(Instant::now());
                // poll accepts integral milliseconds; don't expire a deadline early.
                let rounded_ms = remaining.as_nanos().div_ceil(1_000_000);
                i32::try_from(rounded_ms).unwrap_or(i32::MAX)
            }
            None => -1, // Block indefinitely.
        };
        let poll_timeout = PollTimeout::try_from(timeout_ms).unwrap_or(PollTimeout::MAX);

        match poll(fds, poll_timeout) {
            Ok(0) if deadline.is_some_and(|d| Instant::now() >= d) => return Ok(false),
            Ok(0) | Err(nix::errno::Errno::EINTR) => (),
            Ok(_) => return Ok(true),
            Err(e) => return Err(std::io::Error::from_raw_os_error(e as i32)),
        }
    }
}

/// Checks if a file descriptor refers to a regular file.
///
/// Regular files are always "ready" for reading (poll has no effect).
///
/// # Arguments
///
/// * `fd` - File descriptor to check
fn is_regular_file(fd: BorrowedFd<'_>) -> bool {
    match nix::sys::stat::fstat(fd) {
        Ok(stat) => {
            use nix::sys::stat::{SFlag, mode_t};
            // By the whole file type: a socket's, for one, has the regular file's bit set.
            mode_t::try_from(stat.st_mode).is_ok_and(|mode| {
                (SFlag::from_bits_truncate(mode) & SFlag::S_IFMT) == SFlag::S_IFREG
            })
        }
        Err(_) => false,
    }
}

#[cfg(test)]
#[allow(clippy::panic_in_result_fn, reason = "assertions in a fallible test")]
mod tests {
    use std::os::fd::AsFd as _;

    use super::*;

    /// Only a regular file is one: a socket's file type has the regular file's bit set among
    /// others, and a read from one must poll, not take the input to be ready.
    #[test]
    fn only_a_regular_file_is_regular() -> std::io::Result<()> {
        let file = tempfile::tempfile()?;
        assert!(is_regular_file(file.as_fd()));

        let (socket, _other_end) = std::os::unix::net::UnixStream::pair()?;
        assert!(!is_regular_file(socket.as_fd()));

        let (reader, _writer) = std::io::pipe()?;
        assert!(!is_regular_file(reader.as_fd()));
        Ok(())
    }

    /// Polling a socket with nothing to read waits out the timeout, as `read -t` from one does.
    #[test]
    fn a_socket_without_input_times_out() -> std::io::Result<()> {
        let (socket, _other_end) = std::os::unix::net::UnixStream::pair()?;
        let socket: OpenFile = std::fs::File::from(std::os::fd::OwnedFd::from(socket)).into();

        assert!(!poll_for_input(&socket, Duration::from_millis(50))?);
        Ok(())
    }
}
