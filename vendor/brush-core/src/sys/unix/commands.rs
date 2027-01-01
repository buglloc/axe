//! Command execution utilities.

pub use std::os::unix::process::CommandExt;
pub use std::os::unix::process::ExitStatusExt;

use command_fds::{CommandFdExt, FdMapping};

use crate::ShellFd;
use crate::error;
use crate::openfiles;

/// Replaces the current process with `command`. Returns only if that fails, with
/// the reason why.
pub(crate) fn exec(mut command: std::process::Command) -> std::io::Error {
    CommandExt::exec(&mut command)
}

/// Returns the standard stream for a process to have `file` as: the shell's own
/// output streams as they are, and any other file as a duplicate of its descriptor,
/// so that the shell's stdin can be an output stream of the process's (e.g., for
/// `>&0`), and a custom stream the process's too.
pub(crate) fn stdio_for(file: openfiles::OpenFile) -> std::io::Result<std::process::Stdio> {
    match file {
        openfiles::OpenFile::Stdout(s) => Ok(s.into()),
        openfiles::OpenFile::Stderr(s) => Ok(s.into()),
        file => Ok(file
            .try_clone_to_owned()
            .map_err(std::io::Error::other)?
            .into()),
    }
}

/// Extension trait for injecting file descriptors into commands.
pub trait CommandFdInjectionExt {
    /// Injects the given open files as file descriptors into the command.
    ///
    /// # Arguments
    ///
    /// * `open_files` - A mapping of child file descriptors to open files.
    fn inject_fds(
        &mut self,
        open_files: impl Iterator<Item = (ShellFd, openfiles::OpenFile)>,
    ) -> Result<(), error::Error>;
}

impl CommandFdInjectionExt for std::process::Command {
    fn inject_fds(
        &mut self,
        open_files: impl Iterator<Item = (ShellFd, openfiles::OpenFile)>,
    ) -> Result<(), error::Error> {
        let fd_mappings: Vec<FdMapping> = open_files
            .map(|(child_fd, open_file)| -> Result<FdMapping, error::Error> {
                let parent_fd = open_file.try_clone_to_owned()?;
                Ok(FdMapping {
                    child_fd,
                    parent_fd,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;

        if !fd_mappings.is_empty() {
            // `command_fds::CommandFdExt::fd_mappings` always installs a `pre_exec` closure,
            // which disables `std::process::Command`'s `posix_spawn` fast path even when empty.
            self.fd_mappings(fd_mappings)
                .map_err(|_e| error::ErrorKind::ChildCreationFailure)?;
        }

        Ok(())
    }
}

/// Extension trait for arranging for commands to take the foreground.
pub trait CommandFgControlExt {
    /// Arranges for the command to take the foreground when it is executed.
    fn take_foreground(&mut self);
    /// Arranges for the command to become a session leader when it is executed.
    fn lead_session(&mut self);
}

impl CommandFgControlExt for std::process::Command {
    fn take_foreground(&mut self) {
        // SAFETY:
        // This arranges for a provided function to run in the context of
        // the forked process before it exec's the target command. In general,
        // rust can't guarantee safety of code running in such a context.
        unsafe {
            self.pre_exec(pre_exec_take_foreground);
        }
    }

    fn lead_session(&mut self) {
        // SAFETY:
        // This arranges for a provided function to run in the context of
        // the forked process before it exec's the target command. In general,
        // rust can't guarantee safety of code running in such a context.
        unsafe {
            self.pre_exec(pre_exec_lead_session);
        }
    }
}

fn pre_exec_take_foreground() -> Result<(), std::io::Error> {
    use crate::sys;

    sys::terminal::move_self_to_foreground()?;
    Ok(())
}

fn pre_exec_lead_session() -> Result<(), std::io::Error> {
    if let Err(e) = nix::unistd::setsid() {
        return Err(std::io::Error::other(format!(
            "failed to become session leader: {e}"
        )));
    }

    #[cfg(not(target_os = "macos"))]
    let control = libc::TIOCSCTTY;
    #[cfg(target_os = "macos")]
    let control: u64 = libc::TIOCSCTTY.into();

    // SAFETY:
    // This is calling a libc function to set the controlling terminal.
    let result = unsafe { libc::ioctl(0, control, 0) };
    if result != 0 {
        return Err(std::io::Error::other("failed to set controlling terminal"));
    }

    Ok(())
}

#[cfg(feature = "serde")]
pub(crate) fn close_missing_standard_fds(
    cmd: &mut std::process::Command,
    files: &openfiles::OpenFiles,
) {
    let closed = [0, 1, 2].map(|fd| files.try_fd(fd).is_none());
    if closed.contains(&true) {
        // SAFETY: std has installed /dev/null in each missing standard slot.
        // Marking it close-on-exec leaves the descriptor usable on exec failure.
        unsafe {
            cmd.pre_exec(move || {
                for (fd, missing) in (0..3).zip(closed) {
                    if missing && libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
    }
}

#[cfg(feature = "serde")]
pub(crate) fn worker_payload_file() -> std::io::Result<std::fs::File> {
    #[cfg(target_os = "linux")]
    {
        use nix::sys::memfd::{MFdFlags, memfd_create};
        match memfd_create(c"brush-worker", MFdFlags::MFD_CLOEXEC) {
            Ok(fd) => return Ok(fd.into()),
            Err(nix::errno::Errno::ENOSYS | nix::errno::Errno::EPERM) => {}
            Err(error) => return Err(error.into()),
        }
    }
    tempfile::tempfile()
}

#[cfg(feature = "serde")]
pub(crate) fn prepare_background_worker(
    cmd: &mut std::process::Command,
    worker: crate::processes::WorkerLaunch,
) {
    // SAFETY: sysconf takes a numeric selector, without pointers.
    let max_fd = i32::try_from(unsafe { libc::sysconf(libc::_SC_OPEN_MAX) }).unwrap_or(i32::MAX);
    // SAFETY: the child performs only fcntl, signal and signal-mask operations on
    // private process state. All iteration is over immutable, preallocated data.
    unsafe {
        cmd.pre_exec(move || {
            cloexec_inherited(max_fd)?;
            let interrupt = if worker.monitored {
                libc::SIG_DFL
            } else {
                libc::SIG_IGN
            };
            for (sig, disposition) in [
                (libc::SIGINT, interrupt),
                (libc::SIGQUIT, interrupt),
                (libc::SIGTSTP, libc::SIG_DFL),
                (libc::SIGTTIN, libc::SIG_DFL),
                (libc::SIGTTOU, libc::SIG_DFL),
            ] {
                set_disposition(sig, disposition)?;
            }
            for &sig in &worker.ignored {
                set_disposition(sig, libc::SIG_IGN)?;
            }
            let mut unblock = nix::sys::signal::SigSet::empty();
            for signal in [
                nix::sys::signal::Signal::SIGTSTP,
                nix::sys::signal::Signal::SIGTTIN,
                nix::sys::signal::Signal::SIGTTOU,
            ] {
                unblock.add(signal);
            }
            nix::sys::signal::pthread_sigmask(
                nix::sys::signal::SigmaskHow::SIG_UNBLOCK,
                Some(&unblock),
                None,
            )?;
            Ok(())
        });
    }
}

#[cfg(feature = "serde")]
fn set_disposition(signal: i32, disposition: libc::sighandler_t) -> std::io::Result<()> {
    // SAFETY: disposition is one of SIG_DFL or SIG_IGN.
    if unsafe { libc::signal(signal, disposition) } == libc::SIG_ERR {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(feature = "serde")]
fn cloexec_inherited(max_fd: i32) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    // SAFETY: only changes descriptor flags in the child. Explicit mappings run afterwards.
    if unsafe {
        libc::syscall(
            libc::SYS_close_range,
            3u32,
            u32::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        )
    } == 0
    {
        return Ok(());
    }
    for fd in 3..max_fd {
        // SAFETY: F_SETFD takes an integer and EBADF just denotes a hole.
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::EBADF) {
                return Err(err);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::panic_in_result_fn, reason = "assertions in a fallible test")]
mod tests {
    use std::io::{Read as _, Seek as _};

    use super::*;

    #[test]
    fn inject_fds_empty_spawns_command() -> anyhow::Result<()> {
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.args(["-c", "printf ok"]);
        cmd.inject_fds(std::iter::empty())?;

        let output = cmd.output()?;
        assert!(output.status.success());
        assert_eq!(output.stdout, b"ok");
        Ok(())
    }

    #[test]
    fn inject_fds_maps_extra_fd() -> anyhow::Result<()> {
        let mut file = tempfile::tempfile()?;
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.args(["-c", "printf hello >&3"]);
        cmd.inject_fds(std::iter::once((3, file.try_clone()?.into())))?;

        let status = cmd.status()?;
        assert!(status.success());

        file.rewind()?;
        let mut buf = String::new();
        file.read_to_string(&mut buf)?;
        assert_eq!(buf, "hello");
        Ok(())
    }
}
