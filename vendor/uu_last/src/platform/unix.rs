// This file is part of the uutils util-linux package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use crate::{options, uu_app};
use jiff::{tz::TimeZone, SignedDuration, Timestamp};
use std::collections::HashMap;
use std::fmt::Write;
use std::fs;
use std::io::{self, Write as _};
use std::net::Ipv4Addr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::SystemTime;
use uucore::entries::Passwd;
use uucore::error::{UIoError, UResult, USimpleError};
use uucore::libc;
use uucore::utmpx::{self, Utmpx, UtmpxRecord};

fn get_long_usage() -> String {
    format!("If FILE is not specified, use {WTMP_PATH}.  /var/log/wtmp as FILE is common.")
}

const WTMP_PATH: &str = "/var/log/wtmp";
static TIME_FORMAT_STR: [&str; 4] = ["notime", "short", "full", "iso"];

pub fn uumain(args: impl uucore::Args) -> UResult<()> {
    let matches = uu_app()
        .after_help(get_long_usage())
        .try_get_matches_from(args)?;

    let system = matches.get_flag(options::SYSTEM);
    let dns = matches.get_flag(options::DNS);
    let hostlast = matches.get_flag(options::HOSTLAST);
    let nohost = matches.get_flag(options::NO_HOST);

    let since = matches
        .get_one::<String>(options::SINCE)
        .map(|s| parse_time_value(s))
        .transpose()?;
    let until = matches
        .get_one::<String>(options::UNTIL)
        .map(|s| parse_time_value(s))
        .transpose()?;

    let limit: i32 = if let Some(num) = matches.get_one::<i32>(options::LIMIT) {
        *num
    } else {
        0 // Original implementation has 0 mean no limit (print all values)
    };

    let time_format = matches
        .get_one::<String>(options::TIME_FORMAT)
        .expect("time format has a default")
        .trim();
    if !TIME_FORMAT_STR.contains(&time_format) {
        return Err(USimpleError::new(
            1,
            format!("unknown time format: {time_format}"),
        ));
    }

    let file = matches
        .get_one::<PathBuf>(options::FILE)
        .expect("file has a default");

    let users = matches
        .get_many::<String>(options::USER_TTY)
        .unwrap_or_default()
        .map(String::as_bytes)
        .collect();

    let last = Last {
        system,
        dns,
        host_last: hostlast,
        no_host: nohost,
        limit,
        file,
        zone: TimeZone::system(),
        users,
        time_format,
        since,
        until,
    };

    last.exec()
}

fn parse_time_value(time_value: &str) -> UResult<Timestamp> {
    parse_datetime::parse_datetime(time_value)
        .ok()
        .and_then(|value| value.into_zoned())
        .map(|time| time.timestamp())
        .ok_or_else(|| USimpleError::new(1, format!("invalid time value \"{time_value}\"")))
}

fn login_time(ut: &libc::utmpx) -> UResult<Timestamp> {
    Timestamp::from_second(ut.ut_tv.tv_sec.into())
        .map_err(|_| USimpleError::new(1, "login timestamp out of range"))
}

const SHUTDOWN_TIME: i16 = 254;

#[derive(Clone, Copy)]
enum End {
    Logout(Timestamp),
    Down(Timestamp),
    Crash(Timestamp),
    Unpaired,
    LoggedIn,
    Running,
    ClockChange,
}

struct Last<'a> {
    system: bool,
    dns: bool,
    host_last: bool,
    no_host: bool,
    file: &'a Path,
    zone: TimeZone,
    time_format: &'a str,
    users: Vec<&'a [u8]>,
    limit: i32,
    since: Option<Timestamp>,
    until: Option<Timestamp>,
}

fn field(bytes: &[u8]) -> &[u8] {
    bytes.split(|&b| b == 0).next().unwrap()
}

// Older writers identify system events by name and may omit the record type.
fn record_type(kind: i16, tty: &[u8], user: &[u8]) -> i16 {
    if tty.starts_with(b"~") {
        return match user {
            u if u.starts_with(b"shutdown") => SHUTDOWN_TIME,
            u if u.starts_with(b"reboot") => utmpx::BOOT_TIME,
            u if u.starts_with(b"runlevel") => utmpx::RUN_LVL,
            _ => kind,
        };
    }
    if user.is_empty() {
        return utmpx::DEAD_PROCESS;
    }
    if user.starts_with(b"date") {
        match tty.first() {
            Some(b'|') => return utmpx::OLD_TIME,
            Some(b'{') => return utmpx::NEW_TIME,
            _ => {}
        }
    }
    if kind != utmpx::DEAD_PROCESS && !tty.is_empty() && !user.starts_with(b"LOGIN") {
        utmpx::USER_PROCESS
    } else {
        kind
    }
}

fn is_active(pid: i32, user: &[u8], tty: &[u8]) -> bool {
    let Ok(name) = std::str::from_utf8(user) else {
        return false;
    };
    let Ok(account) = Passwd::locate_name(name) else {
        return false;
    };
    if pid > 0 {
        if let Ok(value) = fs::read_to_string(format!("/proc/{pid}/loginuid")) {
            return value
                .trim()
                .parse::<u32>()
                .is_ok_and(|uid| uid == u32::MAX || uid == account.uid);
        }
    }

    // Display sessions have no device. For terminals, never resolve arbitrary
    // paths or symlinks from a caller-supplied wtmp file.
    if tty.starts_with(b":") {
        return true;
    }
    let Ok(tty) = std::str::from_utf8(tty) else {
        return false;
    };
    if tty.contains('/')
        && !tty
            .strip_prefix("pts/")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    !matches!(tty, "" | "." | "..")
        && fs::symlink_metadata(Path::new("/dev").join(tty))
            .is_ok_and(|st| st.file_type().is_char_device() && st.uid() == account.uid)
}

fn duration_string(duration: SignedDuration) -> String {
    let seconds = duration.as_secs();
    let days = seconds / 86400;
    let hours = seconds / 3600 % 24;
    let minutes = (seconds / 60 % 60).abs();
    if days != 0 {
        format!("({days}+{:02}:{minutes:02})", hours.abs())
    } else if seconds < 0 && hours == 0 {
        format!(" (-00:{minutes:02})")
    } else {
        format!(" ({hours:02}:{minutes:02})")
    }
}

fn find_dns_name(host: &[u8]) -> String {
    let ip = std::net::IpAddr::V4(
        std::str::from_utf8(host)
            .ok()
            .and_then(|s| Ipv4Addr::from_str(s).ok())
            .unwrap_or(Ipv4Addr::UNSPECIFIED),
    );

    if ip.is_unspecified() {
        ip.to_string()
    } else {
        dns_lookup::lookup_addr(&ip).unwrap_or_default()
    }
}

fn write_field(buf: &mut String, value: &[u8], width: usize, mark: bool) {
    let truncated = mark && value.len() > width;
    let len = value.len().min(width - usize::from(truncated));
    for &byte in &value[..len] {
        match byte {
            b' '..=b'~' => buf.push(char::from(byte)),
            0..=31 | 127 => {
                buf.push('*');
                buf.push(char::from(byte ^ 0x40));
            }
            _ => write!(buf, "\\{byte:03o}").unwrap(),
        }
    }
    if truncated {
        buf.push('*');
    }
    buf.extend(std::iter::repeat_n(' ', width.saturating_sub(value.len())));
}

impl Last<'_> {
    const TIME_FULL_FMT: &'static str = "%a %b %e %H:%M:%S %Y";
    const TIME_ISO_FMT: &'static str = "%Y-%m-%dT%H:%M:%S%:z";

    fn exec(&self) -> UResult<()> {
        // The uucore reader is forward-only. Keep raw fields for exact terminal
        // comparisons, including full-width fields without a terminating NUL.
        let records: Vec<_> = Utmpx::iter_all_records_from(self.file)
            .map(|record| {
                let UtmpxRecord::Traditional(ut) = record;
                ut.into_inner()
            })
            .collect();
        let first_ut_time = records.first().map(login_time).transpose()?;
        let now = SystemTime::now();
        let boot = uucore::uptime::get_uptime(None)
            .ok()
            .and_then(|uptime| now.checked_sub(uptime))
            .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|time| time.as_secs() as i64);
        let mut terminals = HashMap::new();
        let mut boundary = Timestamp::UNIX_EPOCH;
        let mut unpaired = End::Unpaired;
        let mut shutdown = None;
        let mut runlevel = End::Running;
        let mut counter = 0;
        for ut in records.iter().rev() {
            let login = login_time(ut)?;
            if self.since.is_some_and(|since| login < since)
                || self.until.is_some_and(|until| login > until)
            {
                continue;
            }

            let user = ut.ut_user.map(|c| c as u8);
            let user = field(&user);
            let tty = ut.ut_line.map(|c| c as u8);
            let tty = field(&tty);
            let key = &ut.ut_line[..tty.len()];
            let kind = record_type(ut.ut_type, tty, user);
            let mut level = *b"(to lvl  )";
            let (line, mut end): (&[u8], End) = match kind {
                utmpx::DEAD_PROCESS => {
                    if !key.is_empty() {
                        terminals.insert(key, login);
                    }
                    continue;
                }
                utmpx::USER_PROCESS => {
                    // A subsequent login also ends a session. Insert it before
                    // applying display filters, even if it belongs to another user.
                    let end = if key.is_empty() {
                        unpaired
                    } else {
                        terminals.insert(key, login).map_or(unpaired, End::Logout)
                    };
                    (tty, end)
                }
                utmpx::BOOT_TIME => {
                    let end = match shutdown {
                        Some(time) if time > boundary => End::Crash(boundary),
                        Some(time) => End::Logout(time),
                        None => End::Running,
                    };
                    terminals.clear();
                    boundary = login;
                    unpaired = End::Crash(login);
                    (b"system boot", end)
                }
                SHUTDOWN_TIME | utmpx::RUN_LVL => {
                    let next = if kind == SHUTDOWN_TIME {
                        End::Logout(boundary)
                    } else {
                        runlevel
                    };
                    level[8] = ut.ut_pid as u8;
                    if kind == SHUTDOWN_TIME || matches!(level[8], b'0' | b'6') {
                        terminals.clear();
                        boundary = login;
                        unpaired = End::Down(login);
                        shutdown = Some(login);
                    }
                    runlevel = End::Logout(login);
                    if !self.system {
                        continue;
                    }
                    if kind == SHUTDOWN_TIME {
                        (b"system down", next)
                    } else {
                        (&level, next)
                    }
                }
                utmpx::OLD_TIME if self.system => (b"old time", End::ClockChange),
                utmpx::NEW_TIME if self.system => (b"new time", End::ClockChange),
                _ => continue,
            };
            if !self.users.is_empty()
                && !self.users.iter().any(|&filter| {
                    filter == user || filter == line || line.strip_prefix(b"tty") == Some(filter)
                })
            {
                continue;
            }
            if matches!(end, End::Unpaired)
                && boot.is_none_or(|boot| login.as_second() >= boot)
                && is_active(ut.ut_pid, user, tty)
            {
                end = End::LoggedIn;
            }
            self.print_line(ut, user, line, login, end);
            counter += 1;
            if self.limit > 0 && counter >= self.limit {
                break;
            }
        }

        let path = std::path::absolute(self.file)?;
        let name = path.file_name().ok_or_else(|| {
            if path.is_dir() {
                UIoError::new(io::ErrorKind::InvalidData, "Is a directory")
            } else {
                UIoError::new(io::ErrorKind::Unsupported, "Undefined")
            }
        })?;
        let begin = if let Some(first) = first_ut_time {
            first
        } else {
            let metadata = fs::metadata(self.file)?;
            Timestamp::new(metadata.ctime(), metadata.ctime_nsec() as i32)
                .map_err(|_| USimpleError::new(1, "file timestamp out of range"))?
        };
        if self.time_format == "notime" {
            return Ok(());
        }
        let file_time = self.time_string(begin, Self::TIME_FULL_FMT);
        let mut output = io::stdout().lock();
        output.write_all(b"\n")?;
        output.write_all(name.as_bytes())?;
        writeln!(output, " begins {file_time}")?;

        Ok(())
    }

    fn time_string(&self, time: Timestamp, short_format: &str) -> String {
        let format = match self.time_format {
            "short" => short_format,
            "full" => Self::TIME_FULL_FMT,
            "iso" => Self::TIME_ISO_FMT,
            _ => return String::new(),
        };
        time.to_zoned(self.zone.clone())
            .strftime(format)
            .to_string()
    }

    fn print_line(&self, ut: &libc::utmpx, user: &[u8], line: &[u8], login: Timestamp, end: End) {
        let mut buf = String::with_capacity(128);
        write_field(&mut buf, user, 8, true);
        buf.push(' ');
        write_field(&mut buf, line, 12, false);
        let raw_host = ut.ut_host.map(|c| c as u8);
        let mut host = field(&raw_host);
        let resolved;
        if !self.no_host && self.dns {
            resolved = find_dns_name(host);
            host = resolved.as_bytes();
        }
        if !self.no_host && !self.host_last {
            buf.push(' ');
            write_field(&mut buf, host, 16, true);
        }

        let width = match self.time_format {
            "short" => 7,
            "full" => 26,
            "iso" => 27,
            _ => 0,
        };
        let start = self.time_string(login, "%a %b %e %H:%M");
        let logout;
        let duration;
        let (status, length) = match end {
            End::Logout(time) | End::Crash(time) | End::Down(time) => {
                let status = match end {
                    End::Crash(_) => "- crash",
                    End::Down(_) => "- down",
                    _ => {
                        logout = format!("- {}", self.time_string(time, "%H:%M"));
                        &logout
                    }
                };
                duration = duration_string(time.duration_since(login));
                (status, duration.as_str())
            }
            End::Unpaired if width == 0 => ("", "no logout"),
            End::Unpaired if width == 7 => ("   gone", "- no logout"),
            End::Unpaired => ("  gone - no logout", ""),
            End::LoggedIn if width <= 7 => ("  still", "logged in"),
            End::LoggedIn => ("  still logged in", ""),
            End::Running if width <= 7 => ("  still", "running"),
            End::Running => ("  still running", ""),
            End::ClockChange => ("", ""),
        };
        write!(buf, " {start} {status:<width$.width$} ").unwrap();
        if self.host_last && !self.no_host {
            write!(buf, "{length:<12.12} ").unwrap();
            write_field(&mut buf, host, host.len(), false);
        } else {
            buf.push_str(length);
        }
        println!("{}", buf.trim_end());
    }
}
