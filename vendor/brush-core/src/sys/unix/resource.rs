//! Resource utilities

use crate::error;

#[derive(Clone, Default)]
pub(crate) struct ProcessAttributes {
    pub(crate) umask: Option<libc::mode_t>,
    pub(crate) limits: Vec<(rlimit::Resource, u64, u64)>,
}

pub(crate) fn inherited_umask() -> std::io::Result<libc::mode_t> {
    // SAFETY: the operation uses only umask and returns a small integer.
    let value = unsafe {
        query_in_child(|| {
            i32::try_from(nix::sys::stat::umask(nix::sys::stat::Mode::empty()).bits()).unwrap_or(0)
        })
    }?;
    libc::mode_t::try_from(value).map_err(std::io::Error::other)
}

pub(crate) fn validate_limit(
    resource: rlimit::Resource,
    previous: Option<(u64, u64)>,
    soft: u64,
    hard: u64,
) -> std::io::Result<()> {
    // SAFETY: setrlimit and fetching its errno do not allocate or take locks.
    let errno = unsafe {
        query_in_child(|| {
            if let Some((soft, hard)) = previous {
                if let Err(error) = resource.set(soft, hard) {
                    return error.raw_os_error().unwrap_or(libc::EIO);
                }
            }
            resource
                .set(soft, hard)
                .err()
                .map_or(0, |error| error.raw_os_error().unwrap_or(libc::EIO))
        })
    }?;
    if errno == 0 {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(errno))
    }
}

/// The operation must be valid between fork and _exit in a multithreaded process.
unsafe fn query_in_child(operation: impl FnOnce() -> i32) -> std::io::Result<i32> {
    use nix::unistd::{ForkResult, fork};
    use std::io::Read as _;
    use std::os::fd::AsRawFd as _;

    let (mut reader, writer) = std::io::pipe()?;
    let fd = writer.as_raw_fd();
    // SAFETY: the caller guarantees the operation is async-signal-safe; the
    // child below performs only that operation, write, and _exit.
    match unsafe { fork()? } {
        ForkResult::Child => {
            let value = operation().to_ne_bytes();
            // SAFETY: fd is the pipe's live write end, and value is valid for 4 bytes.
            let written = unsafe { libc::write(fd, value.as_ptr().cast(), value.len()) };
            // SAFETY: _exit runs no destructors or inherited exit handlers.
            unsafe { libc::_exit(i32::from(written != 4)) }
        }
        ForkResult::Parent { child } => {
            drop(writer);
            let mut value = [0; 4];
            let result = reader.read_exact(&mut value);
            reap_child(child)?;
            result.map(|()| i32::from_ne_bytes(value))
        }
    }
}

pub(crate) fn reap_child(child: nix::unistd::Pid) -> std::io::Result<()> {
    use nix::errno::Errno;
    use nix::sys::wait::{WaitStatus, waitpid};
    loop {
        match waitpid(child, None) {
            Ok(WaitStatus::Exited(_, 0)) => return Ok(()),
            Err(Errno::EINTR) => (),
            Ok(_) => return Err(std::io::Error::other("shell attribute helper failed")),
            Err(error) => return Err(error.into()),
        }
    }
}

/// Returns the user and system CPU time used by the current process;
/// expressed as a tuple containing user time and system time, in that order.
pub fn get_self_user_and_system_time()
-> Result<(std::time::Duration, std::time::Duration), error::Error> {
    let usage = nix::sys::resource::getrusage(nix::sys::resource::UsageWho::RUSAGE_SELF)?;
    Ok((
        convert_rusage_time(usage.user_time()),
        convert_rusage_time(usage.system_time()),
    ))
}

/// Returns the user and system CPU time used by child processes; expressed
/// as a tuple containing user time and system time, in that order.
pub fn get_children_user_and_system_time()
-> Result<(std::time::Duration, std::time::Duration), error::Error> {
    let usage = nix::sys::resource::getrusage(nix::sys::resource::UsageWho::RUSAGE_CHILDREN)?;
    Ok((
        convert_rusage_time(usage.user_time()),
        convert_rusage_time(usage.system_time()),
    ))
}

const fn convert_rusage_time(time: nix::sys::time::TimeVal) -> std::time::Duration {
    #[allow(clippy::cast_sign_loss)]
    #[allow(clippy::cast_possible_truncation)]
    std::time::Duration::new(time.tv_sec() as u64, time.tv_usec() as u32 * 1000)
}
