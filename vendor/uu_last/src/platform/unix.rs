// This file is part of the uutils util-linux package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use crate::{options, uu_app};
use jiff::{tz::TimeZone, SignedDuration, Timestamp};
use std::fmt::Write;
use std::fs;
use std::io::{self, Write as _};
use std::net::Ipv4Addr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use uucore::error::{UIoError, UResult, USimpleError};
use uucore::utmpx::{Utmpx, UtmpxRecord};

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

    let user: Option<Vec<String>> =
        if let Some(users) = matches.get_many::<String>(options::USER_TTY) {
            users
                .map(|v| {
                    if is_numeric(v) {
                        Some(format!("tty{v}"))
                    } else {
                        Some(v.to_owned())
                    }
                })
                .collect()
        } else {
            None
        };

    let mut last = Last {
        last_reboot: None,
        last_shutdown: None,
        logouts: vec![],
        system,
        dns,
        host_last: hostlast,
        no_host: nohost,
        limit,
        file,
        zone: TimeZone::system(),
        users: user,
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

fn login_time(ut: &Utmpx) -> UResult<Timestamp> {
    Timestamp::from_nanosecond(ut.login_time().unix_timestamp_nanos())
        .map_err(|_| USimpleError::new(1, "login timestamp out of range"))
}

const RUN_LEVEL_STR: &str = "runlevel";
const REBOOT_STR: &str = "reboot";
const SHUTDOWN_STR: &str = "shutdown";

struct Last<'a> {
    last_reboot: Option<Timestamp>,
    last_shutdown: Option<Timestamp>,
    logouts: Vec<(String, Timestamp)>,
    system: bool,
    dns: bool,
    host_last: bool,
    no_host: bool,
    file: &'a Path,
    zone: TimeZone,
    time_format: &'a str,
    users: Option<Vec<String>>,
    limit: i32,
    since: Option<Timestamp>,
    until: Option<Timestamp>,
}

fn is_numeric(s: &str) -> bool {
    s.chars().all(|c| c.is_numeric())
}

fn duration_string(duration: SignedDuration) -> String {
    let mut seconds = duration.as_secs();

    let days = seconds / 86400;
    seconds -= days * 86400;
    let hours = seconds / 3600;
    seconds -= hours * 3600;
    let minutes = seconds / 60;

    if days > 0 {
        format!("({days}+{hours:0>2}:{minutes:0>2})")
    } else {
        format!("({hours:0>2}:{minutes:0>2})")
    }
}

fn find_dns_name(ut: &Utmpx) -> String {
    let default = Ipv4Addr::new(0, 0, 0, 0);
    let ip = std::net::IpAddr::V4(Ipv4Addr::from_str(&ut.host()).unwrap_or(default));

    if ip.to_string().trim() == "0.0.0.0" {
        ip.to_string()
    } else {
        dns_lookup::lookup_addr(&ip).unwrap_or_default()
    }
}

impl Last<'_> {
    const TIME_FULL_FMT: &'static str = "%a %b %e %H:%M:%S %Y";
    const TIME_ISO_FMT: &'static str = "%Y-%m-%dT%H:%M:%S%:z";

    #[allow(clippy::cognitive_complexity)]
    fn exec(&mut self) -> UResult<()> {
        let mut ut_stack: Vec<Utmpx> = vec![];
        // For 'last' output, older output needs to be printed last (FILO), as
        // UtmpxIter does not implement Rev trait. A better implementation
        // might include implementing UtmpxIter as doubly linked
        Utmpx::iter_all_records_from(self.file).for_each(|ut| {
            let UtmpxRecord::Traditional(utmpx) = ut;
            ut_stack.push(*utmpx);
        });

        // "begins" is the time of the first record, whatever -n, --since and
        // --until skip
        let first_ut_time = ut_stack.first().map(login_time).transpose()?;

        let mut counter = 0;
        while let Some(ut) = ut_stack.pop() {
            let login = login_time(&ut)?;
            if self.since.is_some_and(|since| login < since)
                || self.until.is_some_and(|until| login > until)
            {
                continue;
            }

            if counter >= self.limit && self.limit > 0 {
                break;
            }
            if ut.is_user_process() {
                let tty = ut.tty_device();
                let logout = self
                    .logouts
                    .iter()
                    .position(|(device, _)| *device == tty)
                    .map(|pos| self.logouts.swap_remove(pos).1);
                if self.print_user(&ut, login, logout) {
                    counter += 1;
                }
            } else if ut.user() == RUN_LEVEL_STR {
                if self.print_runlevel(&ut, login) {
                    counter += 1;
                }
            } else if ut.user() == SHUTDOWN_STR {
                if self.print_shutdown(&ut, login) {
                    counter += 1;
                }
                self.last_shutdown = Some(login);
            } else if ut.user() == REBOOT_STR {
                if self.print_reboot(&ut, login) {
                    counter += 1;
                }
                self.last_reboot = Some(login);
            } else if ut.user() == "" {
                // Dead process end date
                self.logouts.push((ut.tty_device(), login));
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

    fn start_time_string(&self, login: Timestamp) -> String {
        self.time_string(login, "%a %b %e %H:%M")
    }

    fn end_state_string(
        &self,
        login: Timestamp,
        logout: Option<Timestamp>,
        user_process: bool,
    ) -> (String, String) {
        if self.time_format == "notime" {
            return (String::new(), String::new());
        }
        if let Some(end) = logout.or(self.last_shutdown) {
            let status = if logout.is_none() && user_process {
                "- down ".to_string()
            } else {
                format!("- {}", self.time_string(end, "%H:%M"))
            };
            return (status, duration_string(end.duration_since(login)));
        }
        let status = if !user_process {
            "  still running"
        } else if self.last_reboot.is_some_and(|reboot| reboot > login) {
            "- crash"
        } else {
            "  still logged in"
        };
        (status.to_string(), String::new())
    }

    #[inline]
    fn print_runlevel(&self, ut: &Utmpx, login: Timestamp) -> bool {
        if let Some(users) = &self.users {
            if !users
                .iter()
                .any(|val| val.as_str().trim() == ut.user().trim())
            {
                return false;
            }
        }
        if self.system {
            let curr = (ut.pid() % 256) as u8 as char;
            let runlvline = format!("(to lvl {curr})");
            let (end_date, delta) = self.end_state_string(login, None, false);
            let host = if self.dns {
                find_dns_name(ut)
            } else {
                ut.host()
            };
            self.print_line(
                RUN_LEVEL_STR,
                &runlvline,
                &self.start_time_string(login),
                &host,
                &end_date,
                &delta,
            );
            true
        } else {
            false
        }
    }

    #[inline]
    fn print_shutdown(&self, ut: &Utmpx, login: Timestamp) -> bool {
        if let Some(users) = &self.users {
            if !users.iter().any(|val| {
                val.as_str().trim() == "system down" || val.as_str().trim() == ut.user().trim()
            }) {
                return false;
            }
        }
        let host = if self.dns {
            find_dns_name(ut)
        } else {
            ut.host()
        };
        if self.system {
            let (end_date, delta) = self.end_state_string(login, None, false);
            self.print_line(
                SHUTDOWN_STR,
                "system down",
                &self.start_time_string(login),
                &host,
                &end_date,
                &delta,
            );
            true
        } else {
            false
        }
    }

    #[inline]
    fn print_reboot(&self, ut: &Utmpx, login: Timestamp) -> bool {
        if let Some(users) = &self.users {
            if !users.iter().any(|val| {
                val.as_str().trim() == ut.user().trim() || val.as_str().trim() == "system boot"
            }) {
                return false;
            }
        }
        let (end_date, delta) = self.end_state_string(login, None, false);
        let host = if self.dns {
            find_dns_name(ut)
        } else {
            ut.host()
        };
        self.print_line(
            REBOOT_STR,
            "system boot",
            &self.start_time_string(login),
            &host,
            &end_date,
            &delta,
        );

        true
    }

    #[inline]
    fn print_user(&self, ut: &Utmpx, login: Timestamp, logout: Option<Timestamp>) -> bool {
        if let Some(users) = &self.users {
            if !users.iter().any(|val| {
                val.as_str().trim() == ut.tty_device().as_str().trim()
                    || val.as_str().trim() == ut.user().trim()
            }) {
                return false;
            }
        }
        let host = if self.dns {
            find_dns_name(ut)
        } else {
            ut.host()
        };

        let (end_date, delta) = self.end_state_string(login, logout, true);

        self.print_line(
            ut.user().as_ref(),
            ut.tty_device().as_ref(),
            &self.start_time_string(login),
            &host,
            &end_date,
            &delta,
        );

        true
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn print_line(
        &self,
        user: &str,
        line: &str,
        time: &str,
        host: &str,
        end_time: &str,
        delta: &str,
    ) {
        let mut buf = String::with_capacity(64);
        let host_to_print = host.get(0..16).unwrap_or(host);

        write!(buf, "{user:<8}").unwrap_or_default();
        write!(buf, " {line:<12}").unwrap_or_default();
        if !self.host_last && !self.no_host {
            write!(buf, " {host_to_print:<16}").unwrap_or_default();
        }

        if self.time_format != "notime" {
            let time_fmt = 12;
            let end_time_delta = format!("{end_time:<6} {delta}");
            let end_time_delta_fmt = 18;

            write!(buf, " {time:<time_fmt$}").unwrap_or_default();
            write!(buf, " {end_time_delta:<end_time_delta_fmt$}").unwrap_or_default();
        }

        if self.host_last && !self.no_host {
            write!(buf, " {host_to_print:<16}").unwrap_or_default();
        }
        println!("{}", buf.trim_end());
    }
}
