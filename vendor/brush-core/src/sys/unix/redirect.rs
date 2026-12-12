use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{self, IoSliceMut};
use std::mem::{self, MaybeUninit};
use std::os::fd::{AsRawFd as _, BorrowedFd, FromRawFd as _, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::net::UnixStream;
use std::path::Path;

use nix::errno::Errno;
use nix::fcntl::{FcntlArg, FdFlag, OFlag, fcntl, open};
use nix::sys::signal::{Signal, kill};
use nix::sys::socket::{ControlMessageOwned, MsgFlags, recvmsg};
use nix::sys::stat::{Mode, umask};
use nix::unistd::{ForkResult, Pid, fork};
use tokio::io::{Interest, unix::AsyncFd};

use crate::sys::fs::RedirectMode;

pub(crate) fn open_with_umask(
    path: &Path,
    mode: RedirectMode,
    mask: libc::mode_t,
    permissions: libc::mode_t,
) -> io::Result<File> {
    open_redirect(path, mode, Some(mask), OFlag::empty(), permissions)
}

pub(crate) fn open_background_redirect(
    path: &Path,
    mode: RedirectMode,
    mask: Option<libc::mode_t>,
    before_blocking: impl FnOnce(),
) -> io::Result<File> {
    if matches!(mode, RedirectMode::Read) {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        if let Some(result) = try_open_regular_input(path) {
            return result;
        }
        before_blocking();
        return File::open(path);
    }

    let open = |flags| open_redirect(path, mode, mask, flags, 0o666);
    match open(OFlag::O_NONBLOCK) {
        Ok(file) => {
            let flags = OFlag::from_bits_retain(fcntl(&file, FcntlArg::F_GETFL)?);
            fcntl(&file, FcntlArg::F_SETFL(flags - OFlag::O_NONBLOCK))?;
            Ok(file)
        }
        Err(err) if matches!(err.raw_os_error(), Some(libc::ENXIO | libc::EAGAIN)) => {
            // A nonblocking open of a FIFO writer failed without opening it.
            // Let the parent start a reader before retrying in blocking mode.
            before_blocking();
            open(OFlag::empty())
        }
        Err(err) => Err(err),
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn try_open_regular_input(path: &Path) -> Option<io::Result<File>> {
    // O_NONBLOCK alone isn't enough for FIFO inputs: opening one prematurely
    // lets a writer send data even though the blocking reader isn't there yet.
    // Pin the file before checking its type so a replacement can't turn the
    // subsequent open of a regular file into a blocking FIFO open.
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};

    let handle = File::from(open(path, OFlag::O_PATH | OFlag::O_CLOEXEC, Mode::empty()).ok()?);
    let metadata = handle.metadata().ok()?;
    if !metadata.is_file()
        && !metadata.is_dir()
        && !(metadata.file_type().is_char_device()
            && metadata.rdev() == nix::sys::stat::makedev(1, 3))
    {
        return None;
    }

    match File::open(format!("/proc/self/fd/{}", handle.as_raw_fd())) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        result => Some(result),
    }
}

pub(crate) struct InterruptibleRedirect {
    receiver: AsyncFd<UnixStream>,
    signal: AsyncFd<OwnedFd>,
    child: RedirectChild,
}

impl InterruptibleRedirect {
    pub(crate) fn start(
        path: &Path,
        mode: RedirectMode,
        mask: Option<libc::mode_t>,
        signal: BorrowedFd<'_>,
    ) -> io::Result<Self> {
        let signal = signal.try_clone_to_owned()?;
        // SAFETY: AsyncFd owns the duplicate; no other code closes or replaces it.
        let signal = unsafe { AsyncFd::register(signal) }?;
        let (receiver, child) = fork_open(
            path,
            redirect_flags(mode),
            mask,
            Mode::from_bits_truncate(0o666),
        )?;
        receiver.set_nonblocking(true)?;
        // SAFETY: AsyncFd owns the socket; no other code closes or replaces it.
        let receiver = unsafe { AsyncFd::register(receiver) }?;
        Ok(Self {
            receiver,
            signal,
            child,
        })
    }

    // None means the shell must dispatch pending signals before resuming the same open.
    pub(crate) async fn wait(&mut self) -> io::Result<Option<File>> {
        let file = tokio::select! {
            biased;
            ready = self.signal.readable() => {
                ready?.clear_ready();
                return Ok(None);
            }
            file = self.receiver.async_io(Interest::READABLE, receive_file) => file?,
        };
        self.child.reap()?;
        file.map(|file| Some(File::from(file)))
    }
}

struct RedirectChild(Option<Pid>);

impl RedirectChild {
    fn reap(&mut self) -> io::Result<()> {
        if let Some(child) = self.0.take() {
            super::resource::reap_child(child)?;
        }
        Ok(())
    }
}

impl Drop for RedirectChild {
    fn drop(&mut self) {
        if let Some(child) = self.0.take() {
            let _ = kill(child, Signal::SIGKILL);
            let _ = super::resource::reap_child(child);
        }
    }
}

fn open_redirect(
    path: &Path,
    mode: RedirectMode,
    mask: Option<libc::mode_t>,
    extra_flags: OFlag,
    permissions: libc::mode_t,
) -> io::Result<File> {
    let flags = redirect_flags(mode) | extra_flags;
    let permissions = Mode::from_bits_truncate(permissions);
    let Some(mask) = mask.filter(|_| flags.contains(OFlag::O_CREAT)) else {
        return Ok(File::from(open(path, flags, permissions)?));
    };
    let (receiver, mut child) = fork_open(path, flags, Some(mask), permissions)?;
    let result = receive_file(&receiver);
    child.reap()?;
    result?.map(File::from)
}

fn redirect_flags(mode: RedirectMode) -> OFlag {
    OFlag::O_CLOEXEC
        | match mode {
            RedirectMode::Read => OFlag::O_RDONLY,
            RedirectMode::Write => OFlag::O_CREAT | OFlag::O_WRONLY | OFlag::O_TRUNC,
            RedirectMode::WriteNew => OFlag::O_CREAT | OFlag::O_WRONLY | OFlag::O_EXCL,
            RedirectMode::WriteWithoutTruncate => OFlag::O_CREAT | OFlag::O_WRONLY,
            RedirectMode::Append => OFlag::O_CREAT | OFlag::O_WRONLY | OFlag::O_APPEND,
            RedirectMode::ReadWrite => OFlag::O_CREAT | OFlag::O_RDWR,
        }
}

fn fork_open(
    path: &Path,
    flags: OFlag,
    mask: Option<libc::mode_t>,
    permissions: Mode,
) -> io::Result<(UnixStream, RedirectChild)> {
    let path = CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)?;
    let (receiver, sender) = UnixStream::pair()?;
    let sender_fd = sender.as_raw_fd();
    // SAFETY: sysconf takes an integer selector and has no pointer arguments.
    let max_fd = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) };
    let max_fd = i32::try_from(max_fd)
        .ok()
        .filter(|&fd| fd > 0)
        .unwrap_or(256);

    // Opening under a separate process's mask preserves atomic creation and
    // filesystem ACLs without changing any other shell's file creation.
    // The parent can also use this handoff to wait on a FIFO and signals together.
    // SAFETY: the child only calls async-signal-safe operations and _exit.
    match unsafe { fork()? } {
        ForkResult::Child => open_in_child(sender_fd, &path, flags, mask, permissions, max_fd),
        ForkResult::Parent { child } => {
            drop(sender);
            Ok((receiver, RedirectChild(Some(child))))
        }
    }
}

fn open_in_child(
    socket: RawFd,
    path: &CStr,
    flags: OFlag,
    mask: Option<libc::mode_t>,
    permissions: Mode,
    max_fd: RawFd,
) -> ! {
    // Keep the handoff socket only. A blocking open of a named pipe must not
    // keep unrelated pipe ends inherited from the shell alive.
    // SAFETY: socket is live and dup2 does not affect the parent's descriptors.
    let socket = unsafe { libc::dup2(socket, 0) };
    if socket >= 0 {
        close_inherited_descriptors(max_fd);
        if let Some(mask) = mask {
            umask(Mode::from_bits_truncate(mask));
        }
        let result = loop {
            match open(path, flags, permissions) {
                Err(Errno::EINTR) => (),
                result => break result,
            }
        };
        if send_file(socket, result) {
            // SAFETY: _exit runs no inherited exit handlers.
            unsafe { libc::_exit(0) }
        }
    }
    // SAFETY: _exit runs no inherited exit handlers.
    unsafe { libc::_exit(1) }
}

fn close_inherited_descriptors(max_fd: RawFd) {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    // SAFETY: close_range takes integers and affects only the forked child's descriptor table.
    if unsafe { libc::syscall(libc::SYS_close_range, 1u32, u32::MAX, 0u32) } == 0 {
        return;
    }
    for fd in 1..max_fd {
        // SAFETY: this is the helper's descriptor table; descriptor 0 is retained.
        unsafe { libc::close(fd) };
    }
}

fn send_file(socket: RawFd, result: Result<OwnedFd, Errno>) -> bool {
    let mut status = result
        .as_ref()
        .err()
        .map_or(0, |errno| u8::try_from(*errno as i32).unwrap_or(5));
    let mut payload = libc::iovec {
        iov_base: (&raw mut status).cast(),
        iov_len: 1,
    };
    // SAFETY: null pointers and zero lengths describe an empty message header.
    let mut message: libc::msghdr = unsafe { mem::zeroed() };
    message.msg_iov = &raw mut payload;
    message.msg_iovlen = 1;
    let mut control = [MaybeUninit::<libc::cmsghdr>::zeroed(); 2];
    if let Ok(file) = &result {
        message.msg_control = control.as_mut_ptr().cast();
        const FD_BYTES: u32 = mem::size_of::<RawFd>() as u32;
        // SAFETY: the aligned two-header buffer fits one header and one descriptor.
        message.msg_controllen = unsafe { libc::CMSG_SPACE(FD_BYTES) } as _;
        // SAFETY: all pointers are inside the message's aligned control buffer.
        let header = unsafe { &mut *libc::CMSG_FIRSTHDR(&message) };
        header.cmsg_level = libc::SOL_SOCKET;
        header.cmsg_type = libc::SCM_RIGHTS;
        // SAFETY: FD_BYTES is the size of one descriptor.
        header.cmsg_len = unsafe { libc::CMSG_LEN(FD_BYTES) } as _;
        // SAFETY: header is live and the control buffer fits a RawFd after it.
        let data = unsafe { libc::CMSG_DATA(header) }.cast::<RawFd>();
        // SAFETY: the control buffer has room for this possibly unaligned descriptor.
        unsafe { data.write_unaligned(file.as_raw_fd()) };
    }
    loop {
        // SAFETY: message, payload, and control buffer remain live for the call.
        let sent = unsafe { libc::sendmsg(socket, &raw const message, libc::MSG_NOSIGNAL) };
        if sent != -1 || Errno::last() != Errno::EINTR {
            return sent == 1;
        }
    }
}

// Keep the helper's errno distinct from a nonblocking socket's WouldBlock.
fn receive_file(receiver: &UnixStream) -> io::Result<io::Result<OwnedFd>> {
    let mut status = [0];
    let mut control = nix::cmsg_space!(RawFd);
    let mut payload = [IoSliceMut::new(&mut status)];
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    ))]
    let flags = MsgFlags::MSG_CMSG_CLOEXEC;
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    )))]
    let flags = MsgFlags::empty();
    let descriptor = loop {
        match recvmsg::<()>(
            receiver.as_raw_fd(),
            &mut payload,
            Some(&mut control),
            flags,
        ) {
            Err(Errno::EINTR) => (),
            Ok(received) if received.bytes == 1 => {
                break received.cmsgs()?.find_map(|message| match message {
                    ControlMessageOwned::ScmRights(mut fds) => fds.pop(),
                    _ => None,
                });
            }
            Ok(_) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Err(error) => return Err(error.into()),
        }
    };
    if let Some(fd) = descriptor {
        // SAFETY: the private socket's SCM_RIGHTS message gives us ownership of this fd.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        if flags.is_empty() {
            fcntl(&fd, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
        }
        Ok(Ok(fd))
    } else if status[0] == 0 {
        Err(io::ErrorKind::UnexpectedEof.into())
    } else {
        Ok(Err(io::Error::from_raw_os_error(i32::from(status[0]))))
    }
}
