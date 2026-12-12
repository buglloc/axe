//! Unix re-execution of asynchronous shell commands in an embedding executable.

use std::fs::File;
use std::io::{self, BufWriter, Read as _, Seek as _, Write as _};
use std::os::fd::{AsRawFd as _, FromRawFd as _, RawFd};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use brush_parser::ast;

use crate::extensions::ProcessLauncher as _;
use crate::openfiles::OpenFiles;
use crate::processes::{ChildProcess, LaunchRequest, ProcessGroup};
use crate::{Error, ExecutionParameters, Shell, ShellExtensions, traps::TrapSignal};

/// Private invocation understood by the host that installed the executable provider.
pub const BACKGROUND_WORKER_FLAG: &str = "--axe-background-worker";
const MAGIC: &[u8; 8] = b"BRUSHFD1";

/// A freshly resolved capability for launching the embedding executable.
pub enum WorkerExecutable {
    /// A conventional executable path.
    Path(PathBuf),
    /// A retained Linux executable, including its validated fallback path.
    #[cfg(target_os = "linux")]
    Descriptor(crate::commands::DescriptorExecutable),
}

type Provider = fn() -> Option<WorkerExecutable>;
static PROVIDER: OnceLock<Provider> = OnceLock::new();
static IN_WORKER: AtomicBool = AtomicBool::new(false);

/// Enables native background jobs for this host process. The first provider wins.
pub fn install(provider: Provider) {
    let _ = PROVIDER.set(provider);
}

pub(crate) fn enabled() -> bool {
    PROVIDER.get().is_some()
}

pub(crate) fn in_worker() -> bool {
    IN_WORKER.load(Ordering::Relaxed)
}

/// Takes the shell-visible descriptors passed across exec. Leaves `payload` at the
/// first byte of the interpreter state. `reserved` is the host executable handoff.
///
/// # Safety
/// Call only at single-threaded process entry, before opening new descriptors.
/// Apart from `payload` and `reserved`, all inherited non-standard descriptors
/// named by the header must be unowned and available for this function to adopt.
pub unsafe fn take_background_fds(
    payload: &mut File,
    reserved: Option<RawFd>,
) -> io::Result<OpenFiles> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid worker descriptor table",
        )
    };
    let mut magic = [0; 8];
    payload.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(invalid());
    }
    let mut files = OpenFiles::default();
    loop {
        let mut bytes = [0; 4];
        payload.read_exact(&mut bytes)?;
        let fd = RawFd::from_le_bytes(bytes);
        if fd == -1 {
            IN_WORKER.store(true, Ordering::Relaxed);
            return Ok(files);
        }
        if fd < 0 || fd == payload.as_raw_fd() || Some(fd) == reserved || files.contains_fd(fd) {
            return Err(invalid());
        }
        // SAFETY: F_GETFD checks an integer descriptor without taking ownership.
        if unsafe { libc::fcntl(fd, libc::F_GETFD) } != 0 {
            return Err(invalid());
        }
        let file = if fd < 3 {
            // SAFETY: F_GETFD succeeded and the standard streams remain live at startup.
            let standard = unsafe { std::os::fd::BorrowedFd::borrow_raw(fd) };
            File::from(standard.try_clone_to_owned()?)
        } else {
            // SAFETY: entry-point contract; we rejected duplicates and both private fds.
            let file = unsafe { File::from_raw_fd(fd) };
            nix::fcntl::fcntl(
                &file,
                nix::fcntl::FcntlArg::F_SETFD(nix::fcntl::FdFlag::FD_CLOEXEC),
            )?;
            file
        };
        files.set_fd(fd, file.into());
    }
}

pub(crate) fn spawn(
    shell: &Shell<impl ShellExtensions>,
    params: &ExecutionParameters,
    list: &ast::AndOrList,
    group: ProcessGroup,
) -> Result<ChildProcess, Error> {
    let executable = PROVIDER
        .get()
        .and_then(|provide| provide())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "background worker executable unavailable",
            )
        })?;
    let mut open_files: OpenFiles = params.iter_fds(shell).into();
    let mut file = crate::sys::commands::worker_payload_file()?;
    {
        let mut writer = BufWriter::new(&mut file);
        writer.write_all(MAGIC)?;
        for (fd, _) in open_files.iter_fds() {
            writer.write_all(&fd.to_le_bytes())?;
        }
        writer.write_all(&(-1_i32).to_le_bytes())?;
        writer.write_all(&[u8::from(params.suppress_errexit)])?;
        shell.write_background_state(list, &mut writer)?;
        writer.flush()?;
    }
    file.rewind()?;
    let payload_fd = (3..RawFd::MAX)
        .find(|&fd| !open_files.contains_fd(fd))
        .ok_or(crate::ErrorKind::TooManyOpenFiles)?;
    open_files.set_fd(payload_fd, file.into());
    let program = match &executable {
        WorkerExecutable::Path(path) => path.clone(),
        #[cfg(target_os = "linux")]
        WorkerExecutable::Descriptor(descriptor) => descriptor
            .fallback_path()
            .unwrap_or_else(|| std::path::Path::new("/dev/null"))
            .to_owned(),
    };
    let ignored = shell
        .traps()
        .iter_handlers()
        .filter_map(|(signal, handler)| match signal {
            // SIGCHLD must remain waitable; SIGKILL and SIGSTOP cannot be ignored.
            TrapSignal::Signal(
                nix::sys::signal::Signal::SIGCHLD
                | nix::sys::signal::Signal::SIGKILL
                | nix::sys::signal::Signal::SIGSTOP,
            ) => None,
            TrapSignal::Signal(signal) if handler.command.is_empty() => Some(signal as i32),
            _ => None,
        })
        .collect();
    let request = LaunchRequest {
        program,
        argv0: "axe".into(),
        args: vec![BACKGROUND_WORKER_FLAG.into(), payload_fd.to_string()],
        // The worker bootstraps the same host as its parent, independent of shell
        // exports. The native launcher supplies its full (OS-string) host environment.
        env: vec![],
        working_dir: shell.working_dir().to_owned(),
        umask: shell.configured_umask(),
        resource_limits: shell.configured_resource_limits().to_vec(),
        open_files,
        process_group: group,
        kill_on_drop: shell.options().kill_external_commands_on_drop,
        worker: Some(crate::processes::WorkerLaunch {
            monitored: shell.options().enable_job_control,
            ignored,
        }),
        #[cfg(target_os = "linux")]
        executable_descriptor: match executable {
            WorkerExecutable::Path(_) => None,
            WorkerExecutable::Descriptor(descriptor) => Some(descriptor),
        },
    };
    Ok(shell.process_launcher().spawn(request)?)
}

pub(crate) fn launch_job(
    list: &ast::AndOrList,
    parent: &mut Shell<impl ShellExtensions>,
    params: &ExecutionParameters,
) -> Result<(), Error> {
    let mut shell = parent.clone_for_background_worker();
    shell.options_mut().interactive = false;
    let mut params = params.clone();
    params.background = true;
    let monitored = parent.options().enable_job_control;
    if !monitored {
        params.set_fd(OpenFiles::STDIN_FD, crate::openfiles::null()?);
    }
    let group = if monitored {
        ProcessGroup::New {
            take_foreground: false,
        }
    } else {
        ProcessGroup::Inherit
    };

    // A boolean list or timed pipeline has shell work to do between or after its
    // commands. An ordinary pipeline, on the other hand, publishes its last stage.
    let child = if !list.additional.is_empty()
        || list.first.timed.is_some()
        || (list.first.seq.len() == 1 && !list.first.bang)
    {
        spawn(&shell, &params, list, group)?
    } else {
        launch_pipeline(&shell, &params, &list.first, group)?
    };
    let pid = child.pid();
    let jobs = parent.jobs_mut();
    jobs.add_as_current_background(crate::jobs::Job::new(
        [crate::jobs::JobTask::External(child)],
        list.to_string(),
        crate::jobs::JobState::Running,
    ));
    jobs.set_background_pid(pid);
    Ok(())
}

fn launch_pipeline(
    shell: &Shell<impl ShellExtensions>,
    params: &ExecutionParameters,
    pipeline: &ast::Pipeline,
    mut group: ProcessGroup,
) -> Result<ChildProcess, Error> {
    let mut processes = Vec::with_capacity(pipeline.seq.len());
    let mut input = None;
    let mut stages = pipeline.seq.iter().peekable();
    let launched = (|| {
        while let Some(stage) = stages.next() {
            let mut params = params.clone();
            if let Some(reader) = input.take() {
                params.set_fd(OpenFiles::STDIN_FD, reader);
            }
            if stages.peek().is_some() {
                let (reader, writer) = crate::sys::pipes::pipe()?;
                params.set_fd(OpenFiles::STDOUT_FD, writer.into());
                input = Some(reader.into());
            }
            params.suppress_errexit |= pipeline.bang || stages.peek().is_some();
            let list = ast::AndOrList {
                first: ast::Pipeline {
                    timed: None,
                    bang: false,
                    seq: vec![stage.clone()],
                },
                additional: vec![],
            };
            let child = spawn(shell, &params, &list, group)?;
            if let Some(pgid) = child.pgid() {
                group = ProcessGroup::Join(pgid);
            }
            processes.push(child);
        }
        Ok::<(), Error>(())
    })();
    if let Err(error) = launched {
        for child in processes {
            if let Some(pid) = child.pid() {
                let _ = nix::sys::signal::kill(
                    nix::unistd::Pid::from_raw(pid),
                    nix::sys::signal::Signal::SIGKILL,
                );
            }
        }
        return Err(error);
    }

    let last = processes
        .last()
        .ok_or_else(|| io::Error::other("empty background pipeline"))?;
    let (pid, pgid) = (last.pid(), last.pgid());
    let pipefail = shell.options().return_last_failure_from_pipeline;
    let negate = pipeline.bang;
    let result = async move {
        let mut code = crate::ExecutionExitCode::Success;
        for mut child in processes {
            let result = child.wait_for_exit().await?;
            if !pipefail || !result.is_success() {
                code = result.exit_code;
            }
        }
        if negate {
            code = u8::from(code.is_success()).into();
        }
        Ok(code.into())
    };
    Ok(ChildProcess::from_execution(result).native_child(pid, pgid))
}
