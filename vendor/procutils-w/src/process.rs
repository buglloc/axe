use super::{Args, Session};
use procfs::{ProcResult, process::Process};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{self, Read},
};

pub(super) fn container_uptime() -> ProcResult<f64> {
    let mut time = std::mem::MaybeUninit::<libc::timespec>::uninit();
    // SAFETY: time points to writable, aligned timespec storage.
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, time.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    // SAFETY: clock_gettime initialized both fields on success.
    let time = unsafe { time.assume_init() };
    let elapsed = time.tv_sec as f64 + time.tv_nsec as f64 * 1e-9;
    let init = Process::new(1)?;
    let mut buf = Vec::new();
    let stat = read_stat(&init, &mut buf)?;
    Ok((elapsed - stat.start as f64 / procfs::ticks_per_second() as f64).max(0.0))
}

#[derive(Default)]
pub(super) struct ProcessTable {
    pub by_pid: HashMap<i32, ProcInfo>,
    pub by_tty: BTreeMap<i32, Vec<i32>>,
}

pub(super) struct ProcInfo {
    pub pid: i32,
    pub start: u64,
    pub cpu: u64,
    pub command: String,
    pub foreground: bool,
    parent: i32,
    tty: i32,
    ids: Option<(u32, u32)>,
}

impl ProcInfo {
    pub fn has_uid(&self, uid: u32) -> bool {
        self.ids
            .is_some_and(|(real, effective)| uid == real || uid == effective)
    }
}

impl ProcessTable {
    pub fn build(args: &Args, sessions: &[Session]) -> ProcResult<Self> {
        let mut table = Self::default();
        let mut logins = HashSet::new();
        if !args.terminal {
            logins.extend(sessions.iter().map(|s| s.pid));
        }
        let mut buf = Vec::with_capacity(512);
        for process in procfs::process::all_processes()?.flatten() {
            let Ok(stat) = read_stat(&process, &mut buf) else {
                continue;
            };
            let pid = process.pid();
            if args.terminal {
                if stat.tty == 0 || stat.parent <= 1 {
                    continue;
                }
            } else if stat.tty == 0 && !logins.contains(&pid) && !logins.contains(&stat.parent) {
                continue;
            }
            let command = command_line(&process, stat.comm);
            let ids = if stat.foreground && !args.terminal && !args.no_current {
                process_uids(&process)
            } else {
                None
            };
            if stat.tty != 0 {
                table.by_tty.entry(stat.tty).or_default().push(pid);
            }
            table.by_pid.insert(
                pid,
                ProcInfo {
                    pid,
                    start: stat.start,
                    cpu: stat.cpu,
                    command,
                    foreground: stat.foreground,
                    parent: stat.parent,
                    tty: stat.tty,
                    ids,
                },
            );
        }
        for group in table.by_tty.values_mut() {
            group.sort_unstable_by_key(|pid| (table.by_pid[pid].start, *pid));
        }
        Ok(table)
    }

    pub fn child_tty(&self, login: i32) -> Option<String> {
        self.by_pid
            .values()
            .filter(|p| {
                p.tty != 0
                    && (p.parent == login
                        || self
                            .by_pid
                            .get(&p.parent)
                            .is_some_and(|parent| parent.parent == login))
            })
            .min_by_key(|p| (p.start, p.pid))
            .map(|p| tty_name(p.tty))
    }
}

struct Stat<'a> {
    comm: &'a [u8],
    parent: i32,
    tty: i32,
    foreground: bool,
    cpu: u64,
    start: u64,
}

fn read_stat<'a>(process: &Process, buf: &'a mut Vec<u8>) -> ProcResult<Stat<'a>> {
    buf.clear();
    process.open_relative("stat")?.read_to_end(buf)?;
    parse_stat(buf)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid process stat").into())
}

fn parse_stat(bytes: &[u8]) -> Option<Stat<'_>> {
    // comm can contain spaces, closing parentheses, newlines and non-UTF-8 bytes.
    let open = bytes.iter().position(|&b| b == b'(')?;
    let close = bytes.iter().rposition(|&b| b == b')')?;
    let comm = bytes.get(open + 1..close)?;
    let mut fields = std::str::from_utf8(&bytes[close + 1..])
        .ok()?
        .split_ascii_whitespace();
    let parent = fields.nth(1)?.parse().ok()?;
    let group: i32 = fields.next()?.parse().ok()?;
    let tty = fields.nth(1)?.parse().ok()?;
    let foreground = group == fields.next()?.parse::<i32>().ok()?;
    let user: u64 = fields.nth(5)?.parse().ok()?;
    let system = fields.next()?.parse().ok()?;
    let start = fields.nth(6)?.parse().ok()?;
    Some(Stat {
        comm,
        parent,
        tty,
        foreground,
        cpu: user.saturating_add(system),
        start,
    })
}

fn process_uids(process: &Process) -> Option<(u32, u32)> {
    let mut buf = Vec::new();
    process
        .open_relative("status")
        .ok()?
        .read_to_end(&mut buf)
        .ok()?;
    let line = buf
        .split(|&b| b == b'\n')
        .find_map(|s| s.strip_prefix(b"Uid:"))?;
    let mut ids = std::str::from_utf8(line).ok()?.split_ascii_whitespace();
    Some((ids.next()?.parse().ok()?, ids.next()?.parse().ok()?))
}

fn command_line(process: &Process, comm: &[u8]) -> String {
    let mut buf = Vec::new();
    if let Ok(file) = process.open_relative("cmdline") {
        let _ = file.take(512).read_to_end(&mut buf);
    }
    if buf.last() == Some(&0) {
        buf.pop();
    }
    let bytes = if buf.is_empty() { comm } else { &buf };
    String::from_utf8_lossy(bytes)
        .chars()
        .map(|c| match c {
            '\0' => ' ',
            c if c.is_control() => '?',
            c => c,
        })
        .collect()
}

pub(super) fn tty_name(number: i32) -> String {
    let device = number as u32 as libc::dev_t;
    let minor = libc::minor(device);
    match libc::major(device) {
        4 if minor < 64 => format!("tty{minor}"),
        4 => format!("ttyS{}", minor - 64),
        5 if minor == 1 => "console".into(),
        major @ 136..=143 => format!("pts/{}", (major - 136) * 256 + minor),
        166 => format!("ttyACM{minor}"),
        188 => format!("ttyUSB{minor}"),
        _ => "?".into(),
    }
}
