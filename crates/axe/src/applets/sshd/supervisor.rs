use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::process::{Child, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use signal_hook::consts::signal::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
use signal_hook::iterator::Signals;

const APPLET: &str = "sshd";
const SUPERVISOR_FLAG: &str = "--axe-supervisor";
const WORKER_FLAG: &str = "--axe-worker";
const READY_FD_ENV: &str = "AXE_INTERNAL_READY_FD";
const READY_BYTE: u8 = 1;
const ERROR_BYTE: u8 = 0;
const MAX_ERROR_BYTES: usize = 4096;
const READY_TIMEOUT: Duration = Duration::from_secs(15);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) struct ReadyNotifier(UnixStream);

impl ReadyNotifier {
    pub(super) fn notify(mut self) -> io::Result<()> {
        self.0.write_all(&[READY_BYTE])?;
        // The launcher may already have closed its end after reading the byte.
        let _ = self.0.shutdown(Shutdown::Write);
        Ok(())
    }

    pub(super) fn fail(mut self, message: &str) -> io::Result<()> {
        let end = message.floor_char_boundary(MAX_ERROR_BYTES);
        self.0.write_all(&[ERROR_BYTE])?;
        self.0.write_all(&message.as_bytes()[..end])?;
        // End the message even while the supervisor holds its copy of the socket.
        self.0.shutdown(Shutdown::Write)
    }

    fn launcher_closed(&self) -> bool {
        let mut byte = 0_u8;
        // SAFETY: the socket is live and the buffer holds one byte. MSG_DONTWAIT
        // leaves the worker's writes blocking on the shared socket.
        unsafe {
            libc::recv(
                self.0.as_raw_fd(),
                (&raw mut byte).cast(),
                1,
                libc::MSG_DONTWAIT,
            ) == 0
        }
    }
}

fn read_response(mut socket: UnixStream) -> io::Result<()> {
    let mut byte = [0];
    socket.read_exact(&mut byte)?;
    match byte[0] {
        READY_BYTE => Ok(()),
        ERROR_BYTE => {
            let mut message = String::new();
            socket
                .take(MAX_ERROR_BYTES as u64)
                .read_to_string(&mut message)?;
            if message.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            Err(io::Error::other(message))
        }
        _ => Err(io::Error::other(
            "daemon worker sent an invalid readiness response",
        )),
    }
}

pub(super) struct ShutdownSignals {
    interrupt: tokio::signal::unix::Signal,
    terminate: tokio::signal::unix::Signal,
    quit: tokio::signal::unix::Signal,
}

impl ShutdownSignals {
    pub(super) fn new() -> io::Result<Self> {
        Ok(Self {
            interrupt: tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?,
            terminate: tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?,
            quit: tokio::signal::unix::signal(tokio::signal::unix::SignalKind::quit())?,
        })
    }

    pub(super) async fn recv(&mut self) -> io::Result<()> {
        tokio::select! {
            signal = self.interrupt.recv() => signal
                .map(|_| ())
                .ok_or_else(|| io::Error::other("SIGINT handler closed")),
            signal = self.terminate.recv() => signal
                .map(|_| ())
                .ok_or_else(|| io::Error::other("SIGTERM handler closed")),
            signal = self.quit.recv() => signal
                .map(|_| ())
                .ok_or_else(|| io::Error::other("SIGQUIT handler closed")),
        }
    }
}

fn strip_internal(args: &[OsString]) -> Vec<OsString> {
    args.iter()
        .filter(|arg| {
            *arg != OsStr::new("--daemon")
                && *arg != OsStr::new(SUPERVISOR_FLAG)
                && *arg != OsStr::new(WORKER_FLAG)
        })
        .cloned()
        .collect()
}

pub(super) fn take_ready_notifier() -> io::Result<Option<ReadyNotifier>> {
    let value = std::env::var_os(READY_FD_ENV);
    // SAFETY: both supervisor and worker take the descriptor before starting threads.
    unsafe { std::env::remove_var(READY_FD_ENV) };
    let Some(value) = value else {
        return Ok(None);
    };
    let descriptor = value
        .to_str()
        .and_then(|value| value.parse::<RawFd>().ok())
        .filter(|descriptor| *descriptor > libc::STDERR_FILENO)
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "invalid readiness descriptor")
        })?;

    // SAFETY: F_GETFD validates the inherited descriptor without taking ownership.
    let flags = unsafe { libc::fcntl(descriptor, libc::F_GETFD) };
    if flags == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor is live. CLOEXEC prevents it from leaking to
    // commands subsequently launched by the daemon worker.
    if unsafe { libc::fcntl(descriptor, libc::F_SETFD, flags | libc::FD_CLOEXEC) } == -1 {
        return Err(io::Error::last_os_error());
    }

    // SAFETY: the inherited socket has no other owner in this process.
    Ok(Some(ReadyNotifier(unsafe {
        UnixStream::from_raw_fd(descriptor)
    })))
}

/// Starts a detached supervisor and returns its PID once the first worker is
/// serving.
pub(super) fn daemonize(args: &[OsString], log_path: Option<&OsStr>) -> io::Result<u32> {
    let (readiness, notifier) = UnixStream::pair()?;
    readiness.set_read_timeout(Some(READY_TIMEOUT))?;

    let mut command = crate::executable::current().command()?;
    let output = log_path
        .filter(|path| !path.is_empty())
        .and_then(|path| OpenOptions::new().create(true).append(true).open(path).ok());
    let stdout = output
        .as_ref()
        .and_then(|file| file.try_clone().ok())
        .map_or_else(Stdio::null, Stdio::from);
    let stderr = output.map_or_else(Stdio::null, Stdio::from);
    command
        .arg(brush_shell::bundled::DISPATCH_FLAG)
        .arg(APPLET)
        .args(strip_internal(args))
        .arg(SUPERVISOR_FLAG)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr);
    // SAFETY: setsid is async-signal-safe between fork and exec.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    inherit_readiness(&mut command, &notifier);

    let mut child = command.spawn()?;
    drop(notifier);

    if let Err(error) = read_response(readiness) {
        let status = terminate_process_group(&mut child);
        return Err(match (error.kind(), status) {
            (io::ErrorKind::UnexpectedEof, Some(status)) => io::Error::other(format!(
                "daemon worker did not become ready: supervisor exited ({status})"
            )),
            (io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock, _) => io::Error::new(
                error.kind(),
                format!("daemon worker did not become ready: {error}"),
            ),
            _ => error,
        });
    }
    Ok(child.id())
}

/// Runs sshd workers until a shutdown signal, restarting them with backoff.
pub(super) fn supervise(
    args: &[OsString],
    readiness: &mut Option<ReadyNotifier>,
) -> io::Result<()> {
    let executable = crate::executable::current();
    let worker_args = strip_internal(args);
    let mut signals = Signals::new([SIGTERM, SIGINT, SIGQUIT, SIGHUP]).map_err(|error| {
        io::Error::other(format!("install supervisor signal handlers: {error}"))
    })?;
    let mut failures = 0_u32;

    loop {
        let mut command = executable
            .command()
            .map_err(|error| io::Error::other(format!("cannot preserve executable: {error}")))?;
        command
            .arg(brush_shell::bundled::DISPATCH_FLAG)
            .arg(APPLET)
            .args(&worker_args)
            .arg(WORKER_FLAG);
        install_parent_death_signal(&mut command);
        if let Some(notifier) = readiness.as_ref() {
            inherit_readiness(&mut command, &notifier.0);
        }

        let started = Instant::now();
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) if readiness.is_some() => {
                return Err(io::Error::other(format!(
                    "initial worker launch failed: {error}"
                )));
            }
            Err(error) => {
                eprintln!("sshd: worker launch failed ({error}); retrying");
                failures = failures.saturating_add(1).min(6);
                thread::sleep(retry_delay(failures));
                continue;
            }
        };

        let status = loop {
            // Only the supervisor can recover the exit status if the first
            // worker dies without replying. The launcher closes after one reply.
            if readiness
                .as_ref()
                .is_some_and(ReadyNotifier::launcher_closed)
            {
                *readiness = None;
            }
            let signal = signals.pending().next();
            if let Some(signal) = signal {
                if let Err(error) = signal_process(child.id(), signal) {
                    eprintln!("sshd: forward signal {signal} to worker: {error}");
                }
                if matches!(signal, SIGTERM | SIGINT | SIGQUIT) {
                    wait_for_shutdown(&mut child);
                    return Ok(());
                }
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => thread::sleep(Duration::from_millis(50)),
                Err(error) => break Err(error),
            }
        };

        if let Some(notifier) = readiness.take() {
            let detail = match &status {
                Ok(status) => format!("worker exited ({status})"),
                Err(error) => format!("wait for worker failed ({error})"),
            };
            if notifier
                .fail(&format!("daemon worker did not become ready: {detail}"))
                .is_ok()
            {
                return Ok(());
            }
        }

        if started.elapsed() >= Duration::from_secs(30) {
            failures = 0;
        } else {
            failures = failures.saturating_add(1).min(6);
        }

        match status {
            Ok(status) => eprintln!("sshd: worker exited ({status}); restarting"),
            Err(error) => eprintln!("sshd: wait for worker failed ({error}); restarting"),
        }
        thread::sleep(retry_delay(failures));
    }
}

fn signal_process(pid: u32, signal: libc::c_int) -> io::Result<()> {
    // SAFETY: kill accepts any numeric PID; the live child PID comes from Child.
    if unsafe { libc::kill(pid as libc::pid_t, signal) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn wait_for_shutdown(child: &mut Child) -> Option<ExitStatus> {
    let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
            Ok(None) | Err(_) => break,
        }
    }

    let _ = signal_process(child.id(), libc::SIGKILL);
    child.wait().ok()
}

fn terminate_process_group(child: &mut Child) -> Option<ExitStatus> {
    let process_group = -(child.id() as libc::pid_t);
    // SAFETY: the supervisor called setsid before exec, so its PID is also its
    // process-group ID. A negative PID signals the complete daemon group.
    unsafe { libc::kill(process_group, libc::SIGTERM) };
    wait_for_shutdown(child).or_else(|| {
        // SAFETY: same process-group invariant as above.
        unsafe { libc::kill(process_group, libc::SIGKILL) };
        child.wait().ok()
    })
}

fn retry_delay(failures: u32) -> Duration {
    let ceiling_ms = (1_u64 << failures.min(5)) * 1_000;
    let half = ceiling_ms / 2;
    let jitter = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| u64::from(time.subsec_nanos()) % (half + 1));
    Duration::from_millis((half + jitter).min(30_000))
}

fn inherit_readiness(command: &mut crate::executable::ExecutableCommand, socket: &UnixStream) {
    let ready_fd = socket.as_raw_fd();
    command.env(READY_FD_ENV, ready_fd.to_string());
    // SAFETY: the callback uses only async-signal-safe libc calls between fork
    // and exec. `ready_fd` remains live until spawn returns in the parent.
    unsafe {
        command.pre_exec(move || {
            let flags = libc::fcntl(ready_fd, libc::F_GETFD);
            if flags == -1 || libc::fcntl(ready_fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) == -1
            {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

#[cfg(target_os = "linux")]
fn install_parent_death_signal(command: &mut crate::executable::ExecutableCommand) {
    // SAFETY: prctl/getppid are async-signal-safe syscalls. The post-prctl
    // parent check closes the race where the supervisor dies before PR_SET_PDEATHSIG.
    unsafe {
        command.pre_exec(|| {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) == -1 {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() == 1 {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "supervisor exited before worker exec",
                ));
            }
            Ok(())
        });
    }
}

#[cfg(not(target_os = "linux"))]
fn install_parent_death_signal(_: &mut crate::executable::ExecutableCommand) {}
