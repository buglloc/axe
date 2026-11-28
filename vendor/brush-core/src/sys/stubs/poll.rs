//! Stub file descriptor polling utilities for platforms without poll support.

use std::time::{Duration, Instant};

use crate::openfiles::OpenFile;

/// Readiness helper for in-memory streams.
#[derive(Default)]
pub struct InputReadiness {
    _private: (),
}

impl InputReadiness {
    /// Lets the writer run, unless the deadline has already expired.
    pub async fn wait(
        &mut self,
        _file: &OpenFile,
        deadline: Option<Instant>,
    ) -> std::io::Result<bool> {
        tokio::task::yield_now().await;
        Ok(deadline.is_none_or(|deadline| Instant::now() < deadline))
    }
}

/// Native nonblocking descriptors are not supported on this platform.
pub const fn is_nonblocking(_file: &OpenFile) -> bool {
    false
}

/// Stub implementation that always returns an unsupported error.
///
/// Timeout-based reading is not supported on this platform.
pub fn poll_for_input(_file: &OpenFile, _timeout: Duration) -> std::io::Result<bool> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "poll-based timeout is not supported on this platform",
    ))
}
