//! Process management utilities

use std::io;
use std::process::Stdio;

use futures::FutureExt as _;

use crate::{
    ExecutionResult, ShellFd,
    openfiles::OpenFiles,
    processes::{ChildProcess, LaunchRequest, ProcessGroup},
    sys::commands::{self, CommandExt, CommandFdInjectionExt, CommandFgControlExt},
};

pub(crate) type ProcessId = i32;

/// Returns the current process ID.
#[must_use]
pub fn id() -> u32 {
    std::process::id()
}

/// Starts a native child process.
///
/// # Arguments
///
/// * `command` - The process to start.
pub(crate) fn spawn(command: LaunchRequest) -> std::io::Result<ChildProcess> {
    let process_group = command.process_group;
    // See `CreateOptions::kill_external_commands_on_drop` (false for ordinary shells).
    let kill_on_drop = command.kill_on_drop;

    let mut command = tokio::process::Command::from(compose_std_command(command)?);
    command.kill_on_drop(kill_on_drop);
    let child = command.spawn()?;

    #[expect(clippy::cast_possible_wrap)]
    let pid = child.id().map(|id| id as ProcessId);
    if pid.is_none() {
        tracing::warn!("could not retrieve pid for child process");
    }

    let pgid = match process_group {
        ProcessGroup::Inherit => None,
        ProcessGroup::Join(pgid) => Some(pgid),
        ProcessGroup::New { .. } | ProcessGroup::NewSession => pid,
    };

    let exited = child
        .wait_with_output()
        .map(|output| output.map(ExecutionResult::from));
    Ok(ChildProcess::from_future(exited).native_child(pid, pgid))
}

/// Replaces the current process with a new one. Returns only if that fails, with
/// the reason why.
///
/// # Arguments
///
/// * `command` - The process to replace the current one with.
pub(crate) fn exec(command: LaunchRequest) -> std::io::Error {
    match compose_std_command(command) {
        Ok(command) => commands::exec(command),
        Err(err) => err,
    }
}

/// Composes the `std::process::Command` that starts a process.
fn compose_std_command(command: LaunchRequest) -> std::io::Result<std::process::Command> {
    let mut cmd = std::process::Command::new(command.program);

    // Override argv[0].
    // NOTE: Not supported on all platforms.
    cmd.arg0(&command.argv0);
    cmd.args(command.args);
    cmd.current_dir(command.working_dir);
    cmd.env_clear();
    cmd.envs(command.env);
    #[cfg(all(unix, feature = "serde"))]
    if let Some(worker) = command.worker {
        cmd.envs(std::env::vars_os());
        commands::prepare_background_worker(&mut cmd, worker);
    }
    #[cfg(unix)]
    if let Some(sigpipe_handler) = crate::sys::sigpipe::child_sigpipe_handler() {
        use std::os::unix::process::CommandExt as _;

        // std resets SIGPIPE to SIG_DFL in the forked child.  AXE's shell
        // records an inherited SIG_IGN disposition in process-global state
        // so it can be restored for this child, matching bash.
        unsafe {
            cmd.pre_exec(move || {
                let result = libc::signal(libc::SIGPIPE, sigpipe_handler);
                if result == libc::SIG_ERR {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }

    let mut open_files = command.open_files;
    #[cfg(all(unix, feature = "serde"))]
    if crate::native_worker::enabled() {
        commands::close_missing_standard_fds(&mut cmd, &open_files);
    }
    #[cfg(target_os = "linux")]
    let executable = command
        .executable_descriptor
        .map(|exe| exe.avoiding_fd_conflicts(&open_files))
        .transpose()?;
    cmd.stdin(take_stdio(&mut open_files, OpenFiles::STDIN_FD)?);
    cmd.stdout(take_stdio(&mut open_files, OpenFiles::STDOUT_FD)?);
    cmd.stderr(take_stdio(&mut open_files, OpenFiles::STDERR_FD)?);

    cmd.inject_fds(open_files.iter_fds().map(|(fd, file)| (fd, file.clone())))
        .map_err(std::io::Error::other)?;

    match command.process_group {
        ProcessGroup::Inherit => {}
        ProcessGroup::Join(pgid) => {
            cmd.process_group(pgid);
        }
        ProcessGroup::New { take_foreground } => {
            cmd.process_group(0);
            if take_foreground {
                cmd.take_foreground();
            }
        }
        // setsid() makes a new process group too.
        ProcessGroup::NewSession => cmd.lead_session(),
    }

    #[cfg(unix)]
    if command.umask.is_some() || !command.resource_limits.is_empty() {
        let umask = command.umask;
        let resource_limits = command.resource_limits;
        // SAFETY: the captured settings are immutable and only applied with
        // async-signal-safe setrlimit and umask operations.
        unsafe {
            cmd.pre_exec(move || {
                for &(resource, soft, hard) in &resource_limits {
                    resource.set(soft, hard)?;
                }
                if let Some(umask) = umask {
                    nix::sys::stat::umask(nix::sys::stat::Mode::from_bits_truncate(umask));
                }
                Ok(())
            });
        }
    }

    #[cfg(target_os = "linux")]
    if let Some(executable) = executable {
        executable.prepare_command(&mut cmd, std::ffi::OsStr::new(&command.argv0))?;
    }

    Ok(cmd)
}

/// Takes the file for standard stream `fd` out of `open_files`, for the process
/// to have as that stream: the null device if it's closed.
fn take_stdio(open_files: &mut OpenFiles, fd: ShellFd) -> std::io::Result<Stdio> {
    match open_files.remove_fd(fd) {
        Some(file) => commands::stdio_for(file),
        None => Ok(Stdio::null()),
    }
}
