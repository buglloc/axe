// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore IDLEN logind ohos setutxdb UTXDB

//! Aims to provide platform-independent methods to obtain login records
//!
//! **ONLY** support linux, macos and freebsd for the time being
//!
//! # Examples:
//!
//! ```
//! use uucore::utmpx::Utmpx;
//! for ut in Utmpx::iter_all_records() {
//!     if ut.is_user_process() {
//!         println!("{}: {}", ut.host(), ut.user())
//!     }
//! }
//! ```
//!
//! Specifying the path to login record:
//!
//! ```
//! use uucore::utmpx::Utmpx;
//! for ut in Utmpx::iter_all_records_from("/some/where/else") {
//!     if ut.is_user_process() {
//!         println!("{}: {}", ut.host(), ut.user())
//!     }
//! }
//! ```

pub extern crate time;

#[cfg(not(all(target_os = "linux", target_env = "musl")))]
use std::ffi::CString;
use std::io::Result as IOResult;
use std::marker::PhantomData;
#[cfg(not(all(target_os = "linux", target_env = "musl")))]
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
#[cfg(not(all(target_os = "linux", target_env = "musl")))]
use std::{
    ptr,
    sync::{Mutex, MutexGuard},
};

#[cfg(all(feature = "systemd_logind", target_os = "linux"))]
use crate::features::systemd_logind;

pub use self::ut::*;

// Musl's utmpx functions are stubs. Keep the libc re-exports for callers that
// need them, but read the system's login files directly in UtmpxIter.
#[cfg_attr(any(target_env = "musl", target_env = "ohos"), allow(deprecated))]
pub use libc::endutxent;
#[cfg_attr(any(target_env = "musl", target_env = "ohos"), allow(deprecated))]
pub use libc::getutxent;
#[cfg(target_os = "freebsd")]
use libc::setutxdb;
#[cfg_attr(any(target_env = "musl", target_env = "ohos"), allow(deprecated))]
pub use libc::setutxent;
use libc::utmpx;
#[cfg(any(
    target_vendor = "apple",
    target_os = "linux",
    target_os = "netbsd",
    target_os = "cygwin"
))]
#[cfg_attr(any(target_env = "musl", target_env = "ohos"), allow(deprecated))]
pub use libc::utmpxname;

use crate::libc; // import macros from `../../macros.rs`

// In case the c_char array doesn't end with NULL
macro_rules! chars2string {
    ($arr:expr) => {
        $arr.iter()
            .take_while(|i| **i > 0)
            .map(|&i| i as u8 as char)
            .collect::<String>()
    };
}

#[cfg(target_os = "linux")]
mod ut {
    pub static DEFAULT_FILE: &str = "/var/run/utmp";

    #[cfg(target_env = "gnu")]
    pub use libc::__UT_HOSTSIZE as UT_HOSTSIZE;
    #[cfg(not(target_env = "gnu"))]
    pub use libc::UT_HOSTSIZE;

    #[cfg(target_env = "gnu")]
    pub use libc::__UT_LINESIZE as UT_LINESIZE;
    #[cfg(not(target_env = "gnu"))]
    pub use libc::UT_LINESIZE;

    #[cfg(target_env = "gnu")]
    pub use libc::__UT_NAMESIZE as UT_NAMESIZE;
    #[cfg(not(target_env = "gnu"))]
    pub use libc::UT_NAMESIZE;

    pub const UT_IDSIZE: usize = 4;

    pub use libc::{
        ACCOUNTING, BOOT_TIME, DEAD_PROCESS, EMPTY, INIT_PROCESS, LOGIN_PROCESS, NEW_TIME,
        OLD_TIME, RUN_LVL, USER_PROCESS,
    };
}

#[cfg(target_vendor = "apple")]
mod ut {
    pub static DEFAULT_FILE: &str = "/var/run/utmpx";

    pub use libc::{
        _UTX_HOSTSIZE as UT_HOSTSIZE, _UTX_IDSIZE as UT_IDSIZE, _UTX_LINESIZE as UT_LINESIZE,
        _UTX_USERSIZE as UT_NAMESIZE,
    };

    pub use libc::{
        ACCOUNTING, BOOT_TIME, DEAD_PROCESS, EMPTY, INIT_PROCESS, LOGIN_PROCESS, NEW_TIME,
        OLD_TIME, RUN_LVL, SHUTDOWN_TIME, SIGNATURE, USER_PROCESS,
    };
}

#[cfg(target_os = "freebsd")]
mod ut {
    pub static DEFAULT_FILE: &str = "";

    pub const UT_LINESIZE: usize = 16;
    pub const UT_NAMESIZE: usize = 32;
    pub const UT_IDSIZE: usize = 8;
    pub const UT_HOSTSIZE: usize = 128;

    pub use libc::{
        BOOT_TIME, DEAD_PROCESS, EMPTY, INIT_PROCESS, LOGIN_PROCESS, NEW_TIME, OLD_TIME,
        SHUTDOWN_TIME, USER_PROCESS,
    };
}

#[cfg(target_os = "netbsd")]
mod ut {
    pub static DEFAULT_FILE: &str = "/var/run/utmpx";

    pub const SHUTDOWN_TIME: usize = 11;

    pub use libc::{
        _UTX_HOSTSIZE as UT_HOSTSIZE, _UTX_IDSIZE as UT_IDSIZE, _UTX_LINESIZE as UT_LINESIZE,
        _UTX_USERSIZE as UT_NAMESIZE,
    };

    pub use libc::ACCOUNTING;
    pub const BOOT_TIME: i16 = libc::BOOT_TIME as i16;
    pub const DEAD_PROCESS: i16 = libc::DEAD_PROCESS as i16;
    pub const EMPTY: i16 = libc::EMPTY as i16;
    pub const INIT_PROCESS: i16 = libc::INIT_PROCESS as i16;
    pub const LOGIN_PROCESS: i16 = libc::LOGIN_PROCESS as i16;
    pub const NEW_TIME: i16 = libc::NEW_TIME as i16;
    pub const OLD_TIME: i16 = libc::OLD_TIME as i16;
    pub const RUN_LVL: i16 = libc::RUN_LVL as i16;
    pub const SIGNATURE: i16 = libc::SIGNATURE as i16;
    pub const USER_PROCESS: i16 = libc::USER_PROCESS as i16;
}

#[cfg(target_os = "cygwin")]
mod ut {
    pub static DEFAULT_FILE: &str = "";

    pub use libc::{UT_HOSTSIZE, UT_IDLEN, UT_LINESIZE, UT_NAMESIZE};

    pub use libc::{
        BOOT_TIME, DEAD_PROCESS, INIT_PROCESS, LOGIN_PROCESS, NEW_TIME, OLD_TIME, RUN_LVL,
        USER_PROCESS,
    };
}

/// A login record
pub struct Utmpx {
    inner: utmpx,
}

#[cfg(target_os = "netbsd")]
impl Utmpx {
    fn ut_type(&self) -> i16 {
        self.inner.ut_type as i16
    }
    fn ut_user(&self) -> String {
        chars2string!(self.inner.ut_name)
    }
}

#[cfg(not(target_os = "netbsd"))]
impl Utmpx {
    fn ut_type(&self) -> i16 {
        self.inner.ut_type
    }
    fn ut_user(&self) -> String {
        chars2string!(self.inner.ut_user)
    }
}

impl Utmpx {
    /// A.K.A. `ut.ut_type`
    pub fn record_type(&self) -> i16 {
        self.ut_type()
    }
    /// A.K.A. `ut.ut_pid`
    pub fn pid(&self) -> i32 {
        self.inner.ut_pid
    }
    /// A.K.A. `ut.ut_id`
    pub fn terminal_suffix(&self) -> String {
        chars2string!(self.inner.ut_id)
    }
    ///  A.K.A. `ut.ut_user` / `ut.ut_name` (NetBSD)
    pub fn user(&self) -> String {
        self.ut_user()
    }
    /// A.K.A. `ut.ut_host`
    pub fn host(&self) -> String {
        chars2string!(self.inner.ut_host)
    }
    /// A.K.A. `ut.ut_line`
    pub fn tty_device(&self) -> String {
        chars2string!(self.inner.ut_line)
    }
    /// Login timestamp in the local offset, or the Unix epoch if out of range.
    pub fn login_time(&self) -> time::OffsetDateTime {
        let ts_nanos = 1_000_000_000 * i128::from(self.inner.ut_tv.tv_sec)
            + 1_000 * i128::from(self.inner.ut_tv.tv_usec);
        let local_offset = time::OffsetDateTime::now_local()
            .map_or_else(|_| time::UtcOffset::UTC, time::OffsetDateTime::offset);
        let ts = time::OffsetDateTime::from_unix_timestamp_nanos(ts_nanos)
            .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
        ts.checked_to_offset(local_offset).unwrap_or(ts)
    }
    /// A.K.A. `ut.ut_exit`
    ///
    /// Return (`e_termination`, `e_exit`)
    #[cfg(target_os = "linux")]
    pub fn exit_status(&self) -> (i16, i16) {
        (self.inner.ut_exit.e_termination, self.inner.ut_exit.e_exit)
    }
    /// A.K.A. `ut.ut_exit`
    ///
    /// Return (0, 0) on Non-Linux platform
    #[cfg(not(target_os = "linux"))]
    pub fn exit_status(&self) -> (i16, i16) {
        (0, 0)
    }
    /// Consumes the `Utmpx`, returning the underlying C struct utmpx
    pub fn into_inner(self) -> utmpx {
        self.inner
    }
    /// check if the record is a user process
    pub fn is_user_process(&self) -> bool {
        !self.user().is_empty() && self.record_type() == USER_PROCESS
    }

    /// Canonicalize host name using DNS
    pub fn canon_host(&self) -> IOResult<String> {
        let host = self.host();

        let (hostname, display) = host.split_once(':').unwrap_or((&host, ""));

        if !hostname.is_empty() {
            use dns_lookup::{AddrInfoHints, getaddrinfo};

            const AI_CANONNAME: i32 = 0x2;
            let hints = AddrInfoHints {
                flags: AI_CANONNAME,
                ..AddrInfoHints::default()
            };
            if let Ok(sockets) = getaddrinfo(Some(hostname), None, Some(hints)) {
                let sockets = sockets.collect::<IOResult<Vec<_>>>()?;
                for socket in sockets {
                    if let Some(ai_canonname) = socket.canonname {
                        return Ok(if display.is_empty() {
                            ai_canonname
                        } else {
                            format!("{ai_canonname}:{display}")
                        });
                    }
                }
            } else {
                // GNU coreutils has this behavior
                return Ok(hostname.to_string());
            }
        }

        Ok(host)
    }

    /// Iterate through all the utmp records.
    ///
    /// On Linux musl, this uses the default file. Other builds can reuse the
    /// path most recently selected by [`Utmpx::iter_all_records_from`].
    ///
    /// On systems with systemd-logind feature enabled at compile time,
    /// this will use systemd-logind instead of traditional utmp files.
    ///
    /// On non-musl builds this blocks while another [`UtmpxIter`] is active.
    pub fn iter_all_records() -> UtmpxIter {
        #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
        {
            // Use systemd-logind instead of traditional utmp when feature is enabled
            UtmpxIter::new_systemd()
        }

        #[cfg(all(
            target_os = "linux",
            target_env = "musl",
            not(feature = "systemd_logind")
        ))]
        {
            UtmpxIter::new_file(Path::new(DEFAULT_FILE))
        }

        #[cfg(not(any(
            all(target_os = "linux", feature = "systemd_logind"),
            all(target_os = "linux", target_env = "musl")
        )))]
        {
            let iter = UtmpxIter::new();
            unsafe {
                // This can technically fail, and it would be nice to detect that,
                // but it doesn't return anything so we'd have to do nasty things
                // with errno.
                #[cfg_attr(target_env = "ohos", allow(deprecated))]
                setutxent();
            }
            iter
        }
    }

    /// Iterate through all the utmp records from a specific file.
    ///
    /// On Linux musl, this reads the host architecture's glibc utmp format and
    /// ignores a partial final record. On other builds, this can change the
    /// file used by subsequent calls to [`Utmpx::iter_all_records`].
    /// File open and read errors are not reported.
    ///
    /// On systems with systemd-logind feature enabled at compile time,
    /// if the path matches the default utmp file, this will use systemd-logind
    /// instead of traditional utmp files.
    ///
    /// The same caveats as for [`Utmpx::iter_all_records`] apply.
    pub fn iter_all_records_from<P: AsRef<Path>>(path: P) -> UtmpxIter {
        #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
        {
            // Use systemd-logind for default utmp file when feature is enabled
            if path.as_ref() == Path::new(DEFAULT_FILE) {
                return UtmpxIter::new_systemd();
            }
        }

        #[cfg(all(target_os = "linux", target_env = "musl"))]
        {
            UtmpxIter::new_file(path.as_ref())
        }

        #[cfg(not(all(target_os = "linux", target_env = "musl")))]
        {
            let iter = UtmpxIter::new();
            let path = CString::new(path.as_ref().as_os_str().as_bytes()).unwrap();
            unsafe {
                #[cfg(target_os = "freebsd")]
                setutxdb(libc::UTXDB_ACTIVE, path.as_ptr());

                #[cfg(not(target_os = "freebsd"))]
                #[cfg_attr(target_env = "ohos", allow(deprecated))]
                utmpxname(path.as_ptr());

                #[cfg_attr(target_env = "ohos", allow(deprecated))]
                setutxent();
            }
            iter
        }
    }
}

// libc may replace the data behind getutxent's pointer, so serialize the
// libc-backed iterators while they copy records.
#[cfg(not(all(target_os = "linux", target_env = "musl")))]
static LOCK: Mutex<()> = Mutex::new(());

/// Iterator of login records
pub struct UtmpxIter {
    #[cfg(not(all(target_os = "linux", target_env = "musl")))]
    #[allow(dead_code)]
    guard: MutexGuard<'static, ()>,
    #[cfg(all(target_os = "linux", target_env = "musl"))]
    file: Option<musl::Reader>,
    /// Ensure [`UtmpxIter`] is !Send, even without a libc mutex guard.
    phantom: PhantomData<std::rc::Rc<()>>,
    #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
    systemd_iter: Option<systemd_logind::SystemdUtmpxIter>,
}

impl UtmpxIter {
    #[cfg(not(all(target_os = "linux", target_env = "musl")))]
    fn new() -> Self {
        // PoisonErrors can safely be ignored
        let guard = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self {
            guard,
            phantom: PhantomData,
            #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
            systemd_iter: None,
        }
    }

    #[cfg(all(target_os = "linux", target_env = "musl"))]
    fn new_file(path: &Path) -> Self {
        Self {
            file: musl::Reader::open(path).ok(),
            phantom: PhantomData,
            #[cfg(feature = "systemd_logind")]
            systemd_iter: None,
        }
    }

    #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
    fn new_systemd() -> Self {
        // PoisonErrors can safely be ignored
        #[cfg(not(target_env = "musl"))]
        let guard = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let systemd_iter = match systemd_logind::SystemdUtmpxIter::new() {
            Ok(iter) => iter,
            Err(_) => {
                // Like GNU coreutils: graceful degradation, not fallback to traditional utmp
                // Return empty iterator rather than falling back  (GNU coreutils also returns 0 when /var/run/utmp is not present, so we don't need to propagate the error here)
                systemd_logind::SystemdUtmpxIter::empty()
            }
        };
        Self {
            #[cfg(not(target_env = "musl"))]
            guard,
            #[cfg(target_env = "musl")]
            file: None,
            phantom: PhantomData,
            systemd_iter: Some(systemd_iter),
        }
    }
}

/// Wrapper type that can hold either traditional utmpx records or systemd records
pub enum UtmpxRecord {
    Traditional(Box<Utmpx>),
    #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
    Systemd(systemd_logind::SystemdUtmpxCompat),
}

impl UtmpxRecord {
    /// A.K.A. `ut.ut_type`
    pub fn record_type(&self) -> i16 {
        match self {
            Self::Traditional(utmpx) => utmpx.record_type(),
            #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
            Self::Systemd(systemd) => systemd.record_type(),
        }
    }

    /// A.K.A. `ut.ut_pid`
    pub fn pid(&self) -> i32 {
        match self {
            Self::Traditional(utmpx) => utmpx.pid(),
            #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
            Self::Systemd(systemd) => systemd.pid(),
        }
    }

    /// A.K.A. `ut.ut_id`
    pub fn terminal_suffix(&self) -> String {
        match self {
            Self::Traditional(utmpx) => utmpx.terminal_suffix(),
            #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
            Self::Systemd(systemd) => systemd.terminal_suffix(),
        }
    }

    /// A.K.A. `ut.ut_user`
    pub fn user(&self) -> String {
        match self {
            Self::Traditional(utmpx) => utmpx.user(),
            #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
            Self::Systemd(systemd) => systemd.user(),
        }
    }

    /// A.K.A. `ut.ut_host`
    pub fn host(&self) -> String {
        match self {
            Self::Traditional(utmpx) => utmpx.host(),
            #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
            Self::Systemd(systemd) => systemd.host(),
        }
    }

    /// A.K.A. `ut.ut_line`
    pub fn tty_device(&self) -> String {
        match self {
            Self::Traditional(utmpx) => utmpx.tty_device(),
            #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
            Self::Systemd(systemd) => systemd.tty_device(),
        }
    }

    /// A.K.A. `ut.ut_tv`
    pub fn login_time(&self) -> time::OffsetDateTime {
        match self {
            Self::Traditional(utmpx) => utmpx.login_time(),
            #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
            Self::Systemd(systemd) => systemd.login_time(),
        }
    }

    /// A.K.A. `ut.ut_exit`
    ///
    /// Return (`e_termination`, `e_exit`)
    pub fn exit_status(&self) -> (i16, i16) {
        match self {
            Self::Traditional(utmpx) => utmpx.exit_status(),
            #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
            Self::Systemd(systemd) => systemd.exit_status(),
        }
    }

    /// check if the record is a user process
    pub fn is_user_process(&self) -> bool {
        match self {
            Self::Traditional(utmpx) => utmpx.is_user_process(),
            #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
            Self::Systemd(systemd) => systemd.is_user_process(),
        }
    }

    /// Canonicalize host name using DNS
    pub fn canon_host(&self) -> IOResult<String> {
        match self {
            Self::Traditional(utmpx) => utmpx.canon_host(),
            #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
            Self::Systemd(systemd) => Ok(systemd.canon_host()),
        }
    }
}

impl Iterator for UtmpxIter {
    type Item = UtmpxRecord;
    fn next(&mut self) -> Option<Self::Item> {
        #[cfg(all(feature = "systemd_logind", target_os = "linux"))]
        {
            if let Some(ref mut systemd_iter) = self.systemd_iter {
                // We have a systemd iterator - use it exclusively (never fall back to traditional utmp)
                return systemd_iter.next().map(UtmpxRecord::Systemd);
            }
        }

        #[cfg(all(target_os = "linux", target_env = "musl"))]
        {
            match self.file.as_mut()?.next_record() {
                Some(record) => Some(UtmpxRecord::Traditional(Box::new(record))),
                None => {
                    self.file = None;
                    None
                }
            }
        }

        #[cfg(not(all(target_os = "linux", target_env = "musl")))]
        unsafe {
            #[cfg_attr(target_env = "ohos", allow(deprecated))]
            let res = getutxent();
            if res.is_null() {
                None
            } else {
                // The data behind this pointer will be replaced by the next
                // call to getutxent(), so we have to read it now.
                // All the strings live inline in the struct as arrays, which
                // makes things easier.
                Some(UtmpxRecord::Traditional(Box::new(Utmpx {
                    inner: ptr::read(res.cast_const()),
                })))
            }
        }
    }
}

#[cfg(not(all(target_os = "linux", target_env = "musl")))]
impl Drop for UtmpxIter {
    fn drop(&mut self) {
        unsafe {
            #[cfg_attr(target_env = "ohos", allow(deprecated))]
            endutxent();
        }
    }
}

#[cfg(all(target_os = "linux", target_env = "musl"))]
mod musl {
    use super::{Utmpx, libc};
    use std::{
        fs::File,
        io::{self, BufReader, Read},
        path::Path,
    };

    #[cfg(not(all(
        target_pointer_width = "64",
        any(target_arch = "aarch64", target_arch = "x86_64")
    )))]
    compile_error!("utmpx file layout is not defined for this Linux musl target");

    // The writer's ABI determines the file layout, not musl's struct utmpx.
    // See glibc sysdeps/gnu/bits/utmpx.h and sysdeps/{x86,aarch64}/bits/wordsize.h:
    // x86 uses the 32-bit compatibility layout; AArch64 uses long and timeval.
    const COMPAT32: bool = cfg!(target_arch = "x86_64");
    const RECORD_SIZE: usize = if COMPAT32 { 384 } else { 400 };
    const ADDR_OFFSET: usize = if COMPAT32 { 348 } else { 360 };

    pub(super) struct Reader(BufReader<File>);

    impl Reader {
        pub(super) fn open(path: &Path) -> io::Result<Self> {
            File::open(path).map(|file| Self(BufReader::new(file)))
        }

        pub(super) fn next_record(&mut self) -> Option<Utmpx> {
            let mut bytes = [0; RECORD_SIZE];
            self.0.read_exact(&mut bytes).ok()?;

            // SAFETY: Linux musl's utmpx contains only integers and padding.
            // Zero initializes the private fields that musl doesn't expose.
            let mut inner: libc::utmpx = unsafe { std::mem::zeroed() };
            inner.ut_type = i16::from_ne_bytes(bytes[0..2].try_into().unwrap());
            inner.ut_pid = i32::from_ne_bytes(bytes[4..8].try_into().unwrap());
            inner.ut_line = chars(&bytes[8..40]);
            inner.ut_id = chars(&bytes[40..44]);
            inner.ut_user = chars(&bytes[44..76]);
            inner.ut_host = chars(&bytes[76..332]);
            inner.ut_exit.e_termination = i16::from_ne_bytes(bytes[332..334].try_into().unwrap());
            inner.ut_exit.e_exit = i16::from_ne_bytes(bytes[334..336].try_into().unwrap());

            let (session, seconds, micros) = if COMPAT32 {
                (
                    i64::from(i32::from_ne_bytes(bytes[336..340].try_into().unwrap())),
                    i64::from(u32::from_ne_bytes(bytes[340..344].try_into().unwrap())),
                    i64::from(i32::from_ne_bytes(bytes[344..348].try_into().unwrap())),
                )
            } else {
                (
                    i64::from_ne_bytes(bytes[336..344].try_into().unwrap()),
                    i64::from_ne_bytes(bytes[344..352].try_into().unwrap()),
                    i64::from_ne_bytes(bytes[352..360].try_into().unwrap()),
                )
            };
            // libc still supports musl's old long-sized ut_session field.
            #[allow(deprecated)]
            {
                inner.ut_session = session as _;
            }
            inner.ut_tv.tv_sec = seconds;
            inner.ut_tv.tv_usec = micros;
            inner.ut_addr_v6 = std::array::from_fn(|i| {
                let start = ADDR_OFFSET + 4 * i;
                u32::from_ne_bytes(bytes[start..start + 4].try_into().unwrap())
            });
            Some(Utmpx { inner })
        }
    }

    fn chars<const N: usize>(bytes: &[u8]) -> [libc::c_char; N] {
        std::array::from_fn(|i| bytes[i] as libc::c_char)
    }
}
