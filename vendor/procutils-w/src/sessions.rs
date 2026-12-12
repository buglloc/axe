use procutils_common::utmp;
use std::{
    fs, io,
    mem::{offset_of, size_of},
    net::{Ipv4Addr, Ipv6Addr},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(super) struct Session {
    pub pid: i32,
    pub user: String,
    pub line: String,
    pub host: String,
    pub login: Option<SystemTime>,
    pub xdm: bool,
}

// Linux x86-64 uses the 32-bit-compatible glibc file layout even when w
// itself is linked with musl, whose native utmpx is larger and unused.
#[cfg(target_arch = "x86_64")]
const RECORD_SIZE: usize = 384;
#[cfg(not(target_arch = "x86_64"))]
const RECORD_SIZE: usize = size_of::<libc::utmpx>();
const ADDRESS: usize = if RECORD_SIZE == 384 {
    348
} else {
    offset_of!(libc::utmpx, ut_addr_v6)
};

pub(super) fn read(ip: bool) -> io::Result<Vec<Session>> {
    let data = fs::read(utmp::DEFAULT_UTMP_PATH)?;
    let (records, _) = data.as_chunks::<RECORD_SIZE>();
    Ok(records
        .iter()
        .filter_map(|record| parse(record, ip))
        .collect())
}

fn parse(record: &[u8], ip: bool) -> Option<Session> {
    let kind = i16::from_ne_bytes(record[..2].try_into().ok()?);
    if kind != utmp::USER_PROCESS {
        return None;
    }
    let user = field(record, offset_of!(libc::utmpx, ut_user), 32);
    if user.is_empty() {
        return None;
    }
    let pid = offset_of!(libc::utmpx, ut_pid);
    let pid = i32::from_ne_bytes(record[pid..pid + size_of::<i32>()].try_into().ok()?);
    let line = field(record, offset_of!(libc::utmpx, ut_line), 32);
    let xdm = line.starts_with(':');
    let line = line
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '/')
        .next()
        .unwrap_or_default()
        .to_owned();
    let host = field(record, offset_of!(libc::utmpx, ut_host), 256);
    let address = &record[ADDRESS..ADDRESS + 16];
    let host = if ip && address.iter().any(|&b| b != 0) {
        let mut name = if address[4..].iter().all(|&b| b == 0) {
            Ipv4Addr::new(address[0], address[1], address[2], address[3]).to_string()
        } else {
            let addr = Ipv6Addr::from(<[u8; 16]>::try_from(address).ok()?);
            addr.to_canonical().to_string()
        };
        let suffix = if host.matches(':').count() == 1 {
            host.find(':')
        } else {
            host.find('%')
        };
        if let Some(i) = suffix {
            name.push_str(&host[i..]);
        }
        name
    } else if host.is_empty() {
        "-".into()
    } else {
        host.to_owned()
    };
    let seconds = if RECORD_SIZE == 384 {
        i64::from(i32::from_ne_bytes(
            record[ADDRESS - 8..ADDRESS - 4].try_into().ok()?,
        ))
    } else {
        i64::from_ne_bytes(record[ADDRESS - 16..ADDRESS - 8].try_into().ok()?)
    };
    let login = if seconds < 0 {
        UNIX_EPOCH.checked_sub(Duration::from_secs(seconds.unsigned_abs()))
    } else {
        UNIX_EPOCH.checked_add(Duration::from_secs(seconds as u64))
    };
    Some(Session {
        pid,
        user: user.to_owned(),
        line,
        host,
        login,
        xdm,
    })
}

fn field(record: &[u8], offset: usize, len: usize) -> &str {
    let bytes = &record[offset..offset + len];
    let end = bytes
        .iter()
        .position(|&b| b == 0 || b.is_ascii_control())
        .unwrap_or(len);
    std::str::from_utf8(&bytes[..end]).unwrap_or_default()
}
