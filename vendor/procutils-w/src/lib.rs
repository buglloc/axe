use clap::{Arg, ArgAction, ArgMatches, Command, FromArgMatches, Parser};
use jiff::{Timestamp, ZonedDateTime};
use procfs::prelude::*;
use procutils_common::{MAX_TERM_WIDTH, man::ManContent, uid, utmp};
use std::{
    collections::HashMap,
    fs, io,
    os::unix::fs::{FileTypeExt, MetadataExt},
    process::ExitCode,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

mod process;
mod sessions;

use process::{ProcInfo, ProcessTable};
use sessions::Session;

pub const MAN: ManContent = ManContent {
    description: Some(include_str!("../man/description.man")),
    extra_sections: &[
        (
            "FIELD DESCRIPTIONS",
            include_str!("../man/field_descriptions.man"),
        ),
        ("EXAMPLES", include_str!("../man/examples.man")),
        ("ENVIRONMENT", include_str!("../man/environment.man")),
        ("NOTES", include_str!("../man/notes.man")),
        ("SEE ALSO", include_str!("../man/see_also.man")),
    ],
};

/// Show who is logged on and what they are doing.
#[derive(Parser)]
#[command(name = "w", version, about, disable_help_flag = true, args_override_self = true, max_term_width = MAX_TERM_WIDTH)]
pub struct Args {
    /// Show logins for this user only (ignored with --terminal).
    #[arg(value_name = "USER")]
    user: Vec<String>,

    /// Print help.
    #[arg(long, action = clap::ArgAction::HelpLong)]
    help: Option<bool>,

    /// Show container uptime, measured from the start of PID 1.
    #[arg(short, long)]
    container: bool,

    /// Don't print the header line.
    #[arg(short = 'h', long = "no-header")]
    no_header: bool,

    /// Ignore the current process username when selecting the foreground command.
    #[arg(short = 'u', long = "no-current")]
    no_current: bool,

    /// Short format: omit LOGIN@, JCPU and PCPU columns.
    #[arg(short, long)]
    short: bool,

    /// Show active terminals, even without utmp login records.
    #[arg(short, long)]
    terminal: bool,

    #[command(flatten)]
    from: FromColumn,

    /// Show PIDs in the WHAT column as `loginpid/whatpid`.
    #[arg(short, long)]
    pids: bool,

    /// Use old-style intervals, leaving short times blank.
    #[arg(short, long)]
    old_style: bool,
}

#[derive(Default)]
struct FromColumn {
    show: bool,
    ip: bool,
}

impl clap::Args for FromColumn {
    fn augment_args(cmd: Command) -> Command {
        cmd.arg(
            Arg::new("from")
                .short('f')
                .long("from")
                .action(ArgAction::Append)
                .num_args(0)
                .default_missing_value("toggle")
                .help("Toggle the FROM column (default: off)"),
        )
        .arg(
            Arg::new("ip-addr")
                .short('i')
                .long("ip-addr")
                .action(ArgAction::SetTrue)
                .help("Show FROM using the recorded IP address when available"),
        )
    }

    fn augment_args_for_update(cmd: Command) -> Command {
        Self::augment_args(cmd)
    }
}

impl FromArgMatches for FromColumn {
    fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
        let mut column = Self::default();
        column.update_from_arg_matches(matches)?;
        Ok(column)
    }

    fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
        // Each -i forces FROM on. Only toggles after the last -i still matter.
        let mut after = 0;
        if matches.get_flag("ip-addr") {
            self.ip = true;
            self.show = true;
            after = matches.index_of("ip-addr").unwrap_or(0);
        }
        for index in matches.indices_of("from").into_iter().flatten() {
            if index > after {
                self.show = !self.show;
            }
        }
        Ok(())
    }
}

pub fn run(args: Args) -> ExitCode {
    let sessions = if args.terminal && args.no_header && !args.pids && !args.from.show {
        Vec::new()
    } else {
        match sessions::read(args.from.ip) {
            Ok(entries) => entries,
            Err(e) if args.terminal || e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                eprintln!("w: cannot read {}: {e}", utmp::DEFAULT_UTMP_PATH);
                return ExitCode::FAILURE;
            }
        }
    };

    let layout = Layout::new(&args);
    let now = ZonedDateTime::now();
    if !args.no_header {
        let container = args.container || std::env::var_os("PROCPS_CONTAINER").is_some();
        let uptime = if container {
            process::container_uptime()
        } else {
            procfs::Uptime::current().map(|u| u.uptime)
        };
        let uptime = match uptime {
            Ok(secs) => secs,
            Err(e) => {
                let source = if container { "container" } else { "system" };
                eprintln!("w: cannot get {source} uptime: {e}");
                return ExitCode::FAILURE;
            }
        };
        print_header(sessions.len(), &now, uptime);
        layout.print_heading();
    }

    let user = args.user.first();
    let matching = sessions
        .iter()
        .filter(|s| user.is_none_or(|u| *u == s.user));
    if !args.terminal && matching.clone().next().is_none() {
        return ExitCode::SUCCESS;
    }

    let table = match ProcessTable::build(&args, &sessions) {
        Ok(table) => table,
        Err(e) => {
            eprintln!("w: cannot load process information: {e}");
            return ExitCode::FAILURE;
        }
    };
    if args.terminal {
        layout.print_terminals(&table, &sessions, &now);
    } else {
        for session in matching {
            layout.print_session(session, &table, &now);
        }
    }

    ExitCode::SUCCESS
}

fn print_header(n_users: usize, now: &ZonedDateTime, uptime_secs: f64) {
    let now = now.strftime("%T");
    let load = procfs::LoadAverage::current()
        .map(|l| (l.one as f64, l.five as f64, l.fifteen as f64))
        .unwrap_or((0.0, 0.0, 0.0));

    println!(
        " {now} up {uptime}, {n_users:2} user{plural},  load average: {:.2}, {:.2}, {:.2}",
        load.0,
        load.1,
        load.2,
        uptime = format_uptime(uptime_secs),
        plural = if n_users == 1 { "" } else { "s" },
    );
}

fn format_uptime(secs: f64) -> String {
    let total = secs as u64;
    let days = total / 86400;
    let hours = (total % 86400) / 3600;
    let mins = (total % 3600) / 60;
    let time = if hours > 0 {
        format!("{hours:2}:{mins:02}")
    } else {
        format!("{mins} min")
    };
    match days {
        0 => time,
        1 => format!("1 day, {time}"),
        _ => format!("{days} days, {time}"),
    }
}

struct Layout<'a> {
    args: &'a Args,
    user_width: usize,
    from_width: usize,
    command_width: usize,
    hz: u64,
}

struct Row<'a> {
    user: &'a str,
    tty: &'a str,
    device: Option<&'a fs::Metadata>,
    session: Option<&'a Session>,
    login: Option<SystemTime>,
    jcpu: u64,
    pcpu: u64,
    current: &'a ProcInfo,
}

impl<'a> Layout<'a> {
    fn new(args: &'a Args) -> Self {
        let user_width = field_width("PROCPS_USERLEN", 8, 32);
        let from_width = field_width("PROCPS_FROMLEN", 16, 256);
        let fixed = 21
            + user_width
            + if args.from.show { from_width } else { 0 }
            + if args.short { 0 } else { 20 };
        Self {
            args,
            user_width,
            from_width,
            command_width: output_width().saturating_sub(fixed).max(7),
            hz: procfs::ticks_per_second(),
        }
    }

    fn print_heading(&self) {
        print!("{:<width$} TTY      ", "USER", width = self.user_width);
        if self.args.from.show {
            print!("{:<width$}", "FROM", width = self.from_width);
        }
        if self.args.short {
            println!("   IDLE WHAT");
        } else {
            println!(" LOGIN@   IDLE   JCPU   PCPU  WHAT");
        }
    }

    fn print_session(&self, session: &Session, table: &ProcessTable, now: &ZonedDateTime) {
        let Some(login) = table.by_pid.get(&session.pid) else {
            return;
        };
        let uid = if self.args.no_current {
            None
        } else if let Some(uid) = uid::resolve_uid(&session.user) {
            Some(uid)
        } else {
            return;
        };
        let inferred;
        let tty = if session.line.is_empty() {
            inferred = table.child_tty(session.pid).unwrap_or_default();
            &inferred
        } else {
            &session.line
        };
        let device = tty_metadata(tty);
        let group = device
            .as_ref()
            .and_then(|d| table.by_tty.get(&(d.rdev() as i32)));
        let mut current = login;
        let mut jcpu = 0u64;
        for pid in group.into_iter().flatten() {
            let p = &table.by_pid[pid];
            jcpu = jcpu.saturating_add(p.cpu);
            if p.start > current.start && p.foreground && uid.is_none_or(|id| p.has_uid(id)) {
                current = p;
            }
        }
        self.print_row(
            Row {
                user: &session.user,
                tty,
                device: device.as_ref(),
                session: Some(session),
                login: session.login,
                jcpu,
                pcpu: current.cpu,
                current,
            },
            now,
        );
    }

    fn print_terminals(&self, table: &ProcessTable, sessions: &[Session], now: &ZonedDateTime) {
        let mut names = uid::UidCache::new();
        let mut logins = HashMap::new();
        if self.args.pids || self.args.from.show {
            for session in sessions {
                logins.entry(session.line.as_str()).or_insert(session);
            }
        }
        let boot = if self.args.short {
            None
        } else {
            procfs::boot_time_secs().ok()
        };
        for (&number, group) in &table.by_tty {
            let tty = process::tty_name(number);
            let device = tty_metadata(&tty);
            let user = device.as_ref().map(|m| names.get(m.uid())).unwrap_or("?");
            let first = &table.by_pid[&group[0]];
            let mut current = first;
            let mut jcpu = 0u64;
            for pid in group {
                let p = &table.by_pid[pid];
                jcpu = jcpu.saturating_add(p.cpu);
                if p.start > current.start {
                    current = p;
                }
            }
            let login = boot
                .and_then(|boot| boot.checked_add(first.start / self.hz))
                .and_then(|secs| UNIX_EPOCH.checked_add(Duration::from_secs(secs)));
            // procps terminal mode takes PCPU and LOGIN@ from the oldest
            // process, but displays the newest command, even a background job.
            self.print_row(
                Row {
                    user,
                    tty: &tty,
                    device: device.as_ref(),
                    session: logins.get(tty.as_str()).copied(),
                    login,
                    jcpu,
                    pcpu: first.cpu,
                    current,
                },
                now,
            );
        }
    }

    fn print_row(&self, row: Row<'_>, now: &ZonedDateTime) {
        let user = truncate(row.user, self.user_width);
        print!(
            "{user:<width$} {:<8} ",
            truncate(row.tty, 8),
            width = self.user_width
        );
        if self.args.from.show {
            let host = row.session.map(|s| s.host.as_str()).unwrap_or("-");
            print!(
                "{:<width$}",
                truncate(host, self.from_width),
                width = self.from_width
            );
        }
        if !self.args.short {
            let login = row
                .login
                .map(|t| format_login_time(t, now))
                .unwrap_or_else(|| "?".into());
            print!(" {login:<7}");
        }
        if row.session.is_some_and(|s| s.xdm) && !self.args.terminal {
            print!(" ?xdm? ");
        } else if row.tty.is_empty() {
            print!("       ");
        } else {
            let last = row.device.map(|d| d.atime().max(d.mtime()));
            let idle = last.map_or(0, |time| now.timestamp().as_second().saturating_sub(time));
            if idle < 0 {
                print!("   ?   ");
            } else {
                self.print_interval(idle as u64, 0);
            }
        }
        if !self.args.short {
            self.print_cpu(row.jcpu);
            if row.pcpu == 0 {
                print!("   ?   ");
            } else {
                self.print_cpu(row.pcpu);
            }
        }
        let mut width = self.command_width;
        if self.args.pids {
            let login = row.session.map_or(-1, |s| s.pid);
            let current = row.current.pid;
            let prefix = if self.args.terminal {
                format!(" {login:6}/{current:6}")
            } else {
                format!(" {login}/{current}")
            };
            print!("{prefix}");
            width = width.saturating_sub(prefix.len());
        }
        println!(" {}", truncate(&row.current.command, width));
    }

    fn print_cpu(&self, ticks: u64) {
        self.print_interval(ticks / self.hz, (ticks % self.hz) * 100 / self.hz);
    }

    fn print_interval(&self, secs: u64, hundredths: u64) {
        let old = self.args.old_style;
        match secs {
            172800.. => print!(" {:2}days", secs / 86400),
            3600.. => print!(
                " {:2}:{:02}{}",
                secs / 3600,
                secs / 60 % 60,
                if old { ' ' } else { 'm' }
            ),
            61.. => print!(
                " {:2}:{:02}{}",
                secs / 60,
                secs % 60,
                if old { 'm' } else { ' ' }
            ),
            _ if old => print!("       "),
            _ => print!(" {secs:2}.{hundredths:02}s"),
        }
    }
}

fn field_width(name: &str, default: usize, max: usize) -> usize {
    let Some(value) = std::env::var_os(name) else {
        return default;
    };
    match value.to_str().and_then(|s| s.parse().ok()) {
        Some(n) if (8..=max).contains(&n) => n,
        _ => {
            eprintln!("w: {name} must be between 8 and {max}, ignoring");
            default
        }
    }
}

fn output_width() -> usize {
    let mut size = std::mem::MaybeUninit::<libc::winsize>::uninit();
    // SAFETY: TIOCGWINSZ initializes the entire winsize on success.
    if unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, size.as_mut_ptr()) } == 0 {
        // SAFETY: ioctl succeeded and initialized the output above.
        let columns = unsafe { size.assume_init() }.ws_col;
        if columns != 0 {
            return usize::from(columns).clamp(7, 512);
        }
    }
    std::env::var("COLUMNS").map_or(512, |s| s.parse().unwrap_or(0).clamp(7, 512))
}

fn tty_metadata(tty: &str) -> Option<fs::Metadata> {
    if tty.is_empty() {
        return None;
    }
    let tty = tty.strip_prefix("/dev/").unwrap_or(tty);
    ["/dev/", "/dev/tty", "/dev/pts/"]
        .into_iter()
        .find_map(|prefix| {
            fs::metadata(format!("{prefix}{tty}"))
                .ok()
                .filter(|m| m.file_type().is_char_device())
        })
}

fn format_login_time(t: SystemTime, now: &ZonedDateTime) -> String {
    let Ok(login) = Timestamp::try_from(t) else {
        return "?".to_string();
    };
    let local = now.time_zone().to_datetime(login);
    let elapsed = now.timestamp().duration_since(login).as_secs();
    let format = if local.date() == now.date() || elapsed <= 12 * 3600 {
        "%H:%M"
    } else if elapsed <= 6 * 86400 {
        "%a%H"
    } else {
        "%d%b%y"
    };
    local.strftime(format).to_string()
}

fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    s.char_indices().nth(max).map_or(s, |(end, _)| &s[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_uses_local_dates_and_elapsed_time_across_dst() {
        let zone = jiff::tz::TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
        let now = "2024-03-10T07:30:00Z"
            .parse::<Timestamp>()
            .unwrap()
            .to_zoned_datetime(zone);
        for (login, expected) in [
            ("2024-03-10T06:30:00Z", "01:30"),
            ("2024-03-10T04:59:00Z", "23:59"),
            ("2024-03-09T18:59:00Z", "Sat13"),
            ("2024-03-04T07:30:00Z", "Mon02"),
            ("2024-03-04T07:29:59Z", "04Mar24"),
        ] {
            let time = SystemTime::try_from(login.parse::<Timestamp>().unwrap()).unwrap();
            assert_eq!(format_login_time(time, &now), expected, "{login}");
        }
    }
}
