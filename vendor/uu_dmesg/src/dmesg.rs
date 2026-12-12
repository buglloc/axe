// This file is part of the uutils util-linux package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use clap::{crate_version, Arg, ArgAction, Command};
use std::{
    cell::OnceCell,
    collections::HashSet,
    fs::File,
    fs::OpenOptions,
    io::{BufRead, BufReader, ErrorKind, Read},
    path::{Path, PathBuf},
};

#[cfg(not(target_os = "windows"))]
use std::{os::fd::AsRawFd, os::unix::fs::OpenOptionsExt};

use uucore::{
    error::{FromIo, UIoError, UResult, USimpleError},
    format_usage,
};

#[cfg(not(target_os = "windows"))]
use uucore::libc;

mod json;
mod time_formatter;

const ABOUT: &str = "Display or control the kernel ring buffer.";
const USAGE: &str = "{} [options]";

#[uucore::main]
pub fn uumain(args: impl uucore::Args) -> UResult<()> {
    let mut dmesg = Dmesg::new();
    let matches: clap::ArgMatches = uu_app().try_get_matches_from(args)?;
    if matches.get_flag(options::JSON) {
        dmesg.output_format = OutputFormat::Json;
    }
    if let Some(time_format) = matches.get_one::<String>(options::TIME_FORMAT) {
        dmesg.time_format = match &time_format[..] {
            "delta" => TimeFormat::Delta,
            "reltime" => TimeFormat::Reltime,
            "ctime" => TimeFormat::Ctime,
            "notime" => TimeFormat::Notime,
            "iso" => TimeFormat::Iso,
            "raw" => TimeFormat::Raw,
            _ => {
                return Err(USimpleError::new(
                    1,
                    format!("unknown time format: {time_format}"),
                ))
            }
        };
    }
    if let Some(list_args) = matches.get_many::<String>(options::FACILITY) {
        let mut facility_filters = HashSet::new();
        for list in list_args {
            for arg in list.split(',') {
                let facility = match arg {
                    "kern" => Facility::Kern,
                    "user" => Facility::User,
                    "mail" => Facility::Mail,
                    "daemon" => Facility::Daemon,
                    "auth" => Facility::Auth,
                    "syslog" => Facility::Syslog,
                    "lpr" => Facility::Lpr,
                    "news" => Facility::News,
                    "uucp" => Facility::Uucp,
                    "cron" => Facility::Cron,
                    "authpriv" => Facility::Authpriv,
                    "ftp" => Facility::Ftp,
                    "res0" => Facility::Res0,
                    "res1" => Facility::Res1,
                    "res2" => Facility::Res2,
                    "res3" => Facility::Res3,
                    "local0" => Facility::Local0,
                    "local1" => Facility::Local1,
                    "local2" => Facility::Local2,
                    "local3" => Facility::Local3,
                    "local4" => Facility::Local4,
                    "local5" => Facility::Local5,
                    "local6" => Facility::Local6,
                    "local7" => Facility::Local7,
                    _ => return Err(USimpleError::new(1, format!("unknown facility '{arg}'"))),
                };
                facility_filters.insert(facility);
            }
        }
        dmesg.facility_filters = Some(facility_filters);
    }
    if let Some(list_args) = matches.get_many::<String>(options::LEVEL) {
        let mut level_filters = HashSet::new();
        for list in list_args {
            for arg in list.split(',') {
                let level = match arg {
                    "emerg" => Level::Emerg,
                    "alert" => Level::Alert,
                    "crit" => Level::Crit,
                    "err" => Level::Err,
                    "warn" => Level::Warn,
                    "notice" => Level::Notice,
                    "info" => Level::Info,
                    "debug" => Level::Debug,
                    _ => return Err(USimpleError::new(1, format!("unknown level '{arg}'"))),
                };
                level_filters.insert(level);
            }
        }
        dmesg.level_filters = Some(level_filters);
    }
    let since = matches.get_one::<String>(options::SINCE);
    let until = matches.get_one::<String>(options::UNTIL);
    if since.is_some() || until.is_some() {
        let now = jiff::Zoned::now();
        let relative = |value: &String| time_formatter::time_since_boot(value, &now);
        dmesg.since_filter = since.map(relative).transpose()?.flatten();
        dmesg.until_filter = until.map(relative).transpose()?.flatten();
    }
    if let Some(kmsg_file) = matches.get_one::<PathBuf>(options::KMSG_FILE) {
        dmesg.kmsg_file = kmsg_file;
        dmesg.kmsg_record_separator = 0;
    } else if cfg!(target_os = "windows") {
        return Err(USimpleError::new(1, "Windows requires the use of '-K'"));
    }
    dmesg.print()?;
    Ok(())
}

pub fn uu_app() -> Command {
    Command::new(uucore::util_name())
        .override_usage(format_usage(USAGE))
        .about(ABOUT)
        .version(crate_version!())
        .arg(
            Arg::new(options::KMSG_FILE)
                .short('K')
                .long("kmsg-file")
                .value_parser(clap::value_parser!(PathBuf))
                .help("use the file in kmsg format")
                .action(ArgAction::Set),
        )
        .arg(
            Arg::new(options::JSON)
                .short('J')
                .long("json")
                .help("use JSON output format")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::TIME_FORMAT)
                .long("time-format")
                .help(
                    "show timestamp using the given format:\n".to_string()
                        + "  [delta|reltime|ctime|notime|iso|raw]",
                )
                .action(ArgAction::Set),
        )
        .arg(
            Arg::new(options::FACILITY)
                .short('f')
                .long("facility")
                .help("restrict output to defined facilities")
                .action(ArgAction::Append),
        )
        .arg(
            Arg::new(options::LEVEL)
                .short('l')
                .long("level")
                .help("restrict output to defined levels")
                .action(ArgAction::Append),
        )
        .arg(
            Arg::new(options::SINCE)
                .long("since")
                .allow_hyphen_values(true)
                .help("show messages after this time (e.g. -5m or an ISO timestamp)")
                .action(ArgAction::Set),
        )
        .arg(
            Arg::new(options::UNTIL)
                .long("until")
                .allow_hyphen_values(true)
                .help("show messages before this time")
                .action(ArgAction::Set),
        )
}

mod options {
    pub const KMSG_FILE: &str = "kmsg-file";
    pub const JSON: &str = "json";
    pub const TIME_FORMAT: &str = "time-format";
    pub const FACILITY: &str = "facility";
    pub const LEVEL: &str = "level";
    pub const SINCE: &str = "since";
    pub const UNTIL: &str = "until";
}

struct Dmesg<'a> {
    kmsg_file: &'a Path,
    kmsg_record_separator: u8,
    output_format: OutputFormat,
    time_format: TimeFormat,
    facility_filters: Option<HashSet<Facility>>,
    level_filters: Option<HashSet<Level>>,
    since_filter: Option<i64>,
    until_filter: Option<i64>,
}

impl Dmesg<'_> {
    fn new() -> Self {
        Dmesg {
            kmsg_file: Path::new("/dev/kmsg"),
            kmsg_record_separator: b'\n',
            output_format: OutputFormat::Normal,
            time_format: TimeFormat::Raw,
            facility_filters: None,
            level_filters: None,
            since_filter: None,
            until_filter: None,
        }
    }

    fn print(&self) -> UResult<()> {
        match self.output_format {
            OutputFormat::Json => self.print_json(),
            OutputFormat::Normal => self.print_normal(),
        }
    }

    fn print_json(&self) -> UResult<()> {
        let records: UResult<Vec<Record>> = self
            .try_iter()?
            .filter(|result| match result {
                Ok(record) => self.accepts(record),
                Err(_) => true,
            })
            .collect();
        println!("{}", json::serialize_records(&records?));
        Ok(())
    }

    fn print_normal(&self) -> UResult<()> {
        let mut reltime = time_formatter::ReltimeFormatter::default();
        let mut previous = 0;
        let caller_width = OnceCell::new();
        for record in self.try_iter()? {
            let record = record?;
            // Delta is relative to the preceding record, even if it was filtered out.
            let prev = std::mem::replace(&mut previous, record.timestamp_us);
            if !self.accepts(&record) {
                continue;
            }
            let delta = if prev == 0 {
                0
            } else {
                record.timestamp_us - prev
            };
            match self.time_format {
                TimeFormat::Delta => {
                    print!("[<{}>] ", time_formatter::delta(delta, false))
                }
                TimeFormat::Reltime => {
                    print!("[{}] ", reltime.format(record.timestamp_us, delta)?)
                }
                TimeFormat::Ctime => {
                    print!("[{}] ", time_formatter::ctime(record.timestamp_us)?)
                }
                TimeFormat::Iso => {
                    print!("{} ", time_formatter::iso(record.timestamp_us)?)
                }
                TimeFormat::Raw => {
                    print!("[{}] ", time_formatter::raw(record.timestamp_us))
                }
                TimeFormat::Notime => (),
            }
            if let Some(caller) = record.caller.as_deref() {
                let width = *caller_width.get_or_init(|| {
                    std::fs::read_to_string("/proc/sys/kernel/pid_max")
                        .map_or(5, |limit| limit.trim_end().len() + 1)
                });
                print!("[{caller:>width$}] ");
            }
            println!("{}", record.message);
        }
        Ok(())
    }

    fn accepts(&self, record: &Record) -> bool {
        self.since_filter
            .is_none_or(|since| record.timestamp_us > since)
            && self
                .until_filter
                .is_none_or(|until| record.timestamp_us < until)
            && self
                .facility_filters
                .as_ref()
                .is_none_or(|set| set.contains(&Facility::from(record.priority_facility)))
            && self
                .level_filters
                .as_ref()
                .is_none_or(|set| set.contains(&Level::from(record.priority_facility)))
    }

    fn try_iter(&self) -> UResult<RecordIterator> {
        let mut open_option = OpenOptions::new();
        open_option.read(true);

        #[cfg(not(target_os = "windows"))]
        open_option.custom_flags(libc::O_NONBLOCK);

        let file = open_option
            .open(self.kmsg_file)
            .map_err_context(|| format!("cannot open {}", self.kmsg_file.display()))?;

        #[cfg(not(target_os = "windows"))]
        {
            let fd = file.as_raw_fd();
            // SAFETY: `file` owns the open descriptor throughout the call.
            unsafe { libc::lseek(fd, 0, libc::SEEK_DATA) };
        }

        let file_reader = BufReader::new(file);
        Ok(RecordIterator {
            file_reader,
            kmsg_record_separator: self.kmsg_record_separator,
            buf: Vec::new(),
        })
    }
}

enum OutputFormat {
    Normal,
    Json,
}

enum TimeFormat {
    Delta,
    Reltime,
    Ctime,
    Notime,
    Iso,
    Raw,
}

#[derive(Eq, Hash, PartialEq)]
enum Facility {
    Kern,
    User,
    Mail,
    Daemon,
    Auth,
    Syslog,
    Lpr,
    News,
    Uucp,
    Cron,
    Authpriv,
    Ftp,
    Res0,
    Res1,
    Res2,
    Res3,
    Local0,
    Local1,
    Local2,
    Local3,
    Local4,
    Local5,
    Local6,
    Local7,
    Unknown,
}

#[derive(Eq, Hash, PartialEq)]
enum Level {
    Emerg,
    Alert,
    Crit,
    Err,
    Warn,
    Notice,
    Info,
    Debug,
    Unknown,
}

struct RecordIterator {
    file_reader: BufReader<File>,
    kmsg_record_separator: u8,
    buf: Vec<u8>,
}

impl Iterator for RecordIterator {
    type Item = UResult<Record>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            self.buf.clear();
            // Linux's extended printk records fit in 8 KiB. Read one extra
            // byte to distinguish oversized file input from a full record.
            const MAX_RECORD: usize = 8192;
            let mut reader = self.file_reader.by_ref().take(MAX_RECORD as u64 + 1);
            match reader.read_until(self.kmsg_record_separator, &mut self.buf) {
                Ok(0) => return None,
                Ok(n) if n > MAX_RECORD => {
                    return Some(Err(USimpleError::new(1, "record too large")))
                }
                Ok(_) => {
                    if let Some(record) = Record::parse(&self.buf) {
                        return Some(Ok(record));
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return None,
                Err(e) => return Some(Err(Box::new(UIoError::from(e)))),
            }
        }
    }
}

struct Record {
    priority_facility: u32,
    timestamp_us: i64,
    caller: Option<String>,
    message: String,
}

impl Record {
    fn parse(buf: &[u8]) -> Option<Self> {
        let line = buf.split(|&byte| matches!(byte, b'\n' | 0)).next()?;
        let separator = line.iter().position(|&byte| byte == b';')?;
        let (header, message) = line.split_at(separator);
        let mut fields = std::str::from_utf8(header).ok()?.trim_start().split(',');
        let priority_facility = fields.next()?.parse().ok()?;
        fields.next()?.parse::<u64>().ok()?;
        let timestamp_us = i64::try_from(fields.next()?.parse::<u64>().ok()?).ok()?;
        let caller = fields
            .find_map(|field| field.strip_prefix("caller="))
            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()))
            .map(str::to_owned);
        Some(Self {
            priority_facility,
            timestamp_us,
            caller,
            message: String::from_utf8_lossy(&message[1..]).into_owned(),
        })
    }
}

impl From<u32> for Level {
    fn from(value: u32) -> Self {
        let priority = value & 0b111;
        match priority {
            0 => Level::Emerg,
            1 => Level::Alert,
            2 => Level::Crit,
            3 => Level::Err,
            4 => Level::Warn,
            5 => Level::Notice,
            6 => Level::Info,
            7 => Level::Debug,
            _ => Level::Unknown,
        }
    }
}

impl From<u32> for Facility {
    fn from(value: u32) -> Self {
        let facility = value >> 3;
        match facility {
            0 => Facility::Kern,
            1 => Facility::User,
            2 => Facility::Mail,
            3 => Facility::Daemon,
            4 => Facility::Auth,
            5 => Facility::Syslog,
            6 => Facility::Lpr,
            7 => Facility::News,
            8 => Facility::Uucp,
            9 => Facility::Cron,
            10 => Facility::Authpriv,
            11 => Facility::Ftp,
            12 => Facility::Res0,
            13 => Facility::Res1,
            14 => Facility::Res2,
            15 => Facility::Res3,
            16 => Facility::Local0,
            17 => Facility::Local1,
            18 => Facility::Local2,
            19 => Facility::Local3,
            20 => Facility::Local4,
            21 => Facility::Local5,
            22 => Facility::Local6,
            23 => Facility::Local7,
            _ => Facility::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_bounds_exclude_records_exactly_at_either_endpoint() {
        let mut filter = Dmesg::new();
        filter.since_filter = Some(999_999);
        filter.until_filter = Some(1_000_001);
        for (micros, accepted) in [(999_999, false), (1_000_000, true), (1_000_001, false)] {
            let line = format!("6,1,{micros},-;message");
            let record = Record::parse(line.as_bytes()).unwrap();
            assert_eq!(filter.accepts(&record), accepted);
        }
    }
}
