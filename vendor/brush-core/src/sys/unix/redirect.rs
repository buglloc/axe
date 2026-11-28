use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{self, IoSliceMut};
use std::mem::{self, MaybeUninit};
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::net::UnixStream;
use std::path::Path;

use nix::errno::Errno;
use nix::fcntl::{FcntlArg, FdFlag, OFlag, fcntl, open};
use nix::sys::socket::{ControlMessageOwned, MsgFlags, recvmsg};
use nix::sys::stat::{Mode, umask};
use nix::unistd::{ForkResult, fork};

use crate::sys::fs::RedirectMode;

pub(crate) fn open_with_umask(path: &Path, mode: RedirectMode, mask: libc::mode_t) -> io::Result<File> {
    let flags = OFlag::O_CREAT | OFlag::O_CLOEXEC | match mode {
        RedirectMode::Read => return File::open(path),
        RedirectMode::Write => OFlag::O_WRONLY | OFlag::O_TRUNC,
        RedirectMode::WriteNew => OFlag::O_WRONLY | OFlag::O_EXCL,
        RedirectMode::WriteWithoutTruncate => OFlag::O_WRONLY,
        RedirectMode::Append => OFlag::O_WRONLY | OFlag::O_APPEND,
        RedirectMode::ReadWrite => OFlag::O_RDWR,
    };
    let path = CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)?;
    let (receiver, sender) = UnixStream::pair()?;
    let sender_fd = sender.as_raw_fd();
    // SAFETY: sysconf takes an integer selector and has no pointer arguments.
    let max_fd = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) };
    let max_fd = i32::try_from(max_fd).ok().filter(|&fd| fd > 0).unwrap_or(256);

    // Opening under a separate process's mask preserves atomic creation and
    // filesystem ACLs without changing any other shell's file creation.
    // SAFETY: the child only calls async-signal-safe operations and _exit.
    match unsafe { fork()? } {
        ForkResult::Child => open_in_child(sender_fd, &path, flags, mask, max_fd),
        ForkResult::Parent { child } => {
            drop(sender);
            let result = receive_file(&receiver);
            super::resource::reap_child(child)?;
            result.map(File::from)
        }
    }
}

fn open_in_child(socket: RawFd, path: &CStr, flags: OFlag, mask: libc::mode_t, max_fd: RawFd) -> ! {
    // Keep the handoff socket only. A blocking open of a named pipe must not
    // keep unrelated pipe ends inherited from the shell alive.
    // SAFETY: socket is live and dup2 does not affect the parent's descriptors.
    let socket = unsafe { libc::dup2(socket, 0) };
    if socket >= 0 {
        close_inherited_descriptors(max_fd);
        umask(Mode::from_bits_truncate(mask));
        let result = loop {
            match open(path, flags, Mode::from_bits_truncate(0o666)) {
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

fn receive_file(receiver: &UnixStream) -> io::Result<OwnedFd> {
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
        match recvmsg::<()>(receiver.as_raw_fd(), &mut payload, Some(&mut control), flags) {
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
        Ok(fd)
    } else if status[0] == 0 {
        Err(io::ErrorKind::UnexpectedEof.into())
    } else {
        Err(io::Error::from_raw_os_error(i32::from(status[0])))
    }
}
