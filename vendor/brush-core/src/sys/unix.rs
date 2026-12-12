pub mod async_pipe;
pub(crate) mod commands;
/// Descriptor-backed process execution without procfs.
#[cfg(target_os = "linux")]
pub mod descriptor_exec;
pub(crate) mod env;
pub mod fd;
pub mod fs;
pub mod input;
pub(crate) use crate::sys::os_pipes as pipes;
pub(crate) mod network;
pub mod poll;
pub(crate) mod process_traps;
use crate::error;
pub use crate::sys::tokio_process as process;
mod redirect;
pub mod resource;
pub mod signal;
pub(crate) use crate::sys::tokio_tasks as tasks;
pub mod terminal;
pub(crate) mod users;

/// Platform-specific errors.
#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    /// A system error occurred.
    #[error("system error: {0}")]
    ErrnoError(#[from] nix::errno::Errno),
}

impl From<nix::errno::Errno> for error::ErrorKind {
    fn from(err: nix::errno::Errno) -> Self {
        PlatformError::ErrnoError(err).into()
    }
}
