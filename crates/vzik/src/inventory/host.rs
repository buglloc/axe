use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use rustix::fs::{FileType, Mode, OFlags, fstat, open};
use serde_json::{Map, Value, json};

use super::{
    NAMESPACES, emit, finish, output_limit, path_value, read_bounded, source_failure, text,
    unavailable,
};
use crate::cli::{CapabilityId, Invocation, Request};
use crate::procfs::{self, hex_u64, malformed, parse_u64};
use crate::protocol::{
    CapabilityReport, Coverage, ExecutionContext, Outcome, ProtocolError, RecordSink,
    check_deadline,
};

const FIXED_SOURCE_BYTES: u64 = 512 << 10;
const PROCESS_SOURCE_BYTES: u64 = 64 << 10;
const PROCESS_DETAIL_VALUE_BYTES: usize = (crate::cli::MAX_LINE_BYTES / 32) as usize;
const PROCESS_FD_MAX: usize = 4096;
const PROCESS_FD_ENTRY_MAX: usize = 512;
const PROCESS_FD_VALUE_BYTES: usize = 48 << 10;
const PROCESS_FDINFO_SOURCE_BYTES: u64 = 16 << 10;
const PROCESS_ANCESTRY_MAX: usize = 32;
const MOUNT_SOURCE_BYTES: u64 = 16 << 20;
const RESOLVER_SOURCE_BYTES: u64 = 256 << 10;
const FILE_CHUNK_BYTES: usize = 48 << 10;
const FILE_CONTENT_JSON_BYTES: usize = crate::cli::MAX_LINE_BYTES as usize / 2;

pub fn run<W: Write>(
    invocation: &Invocation,
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
) -> Result<CapabilityReport, ProtocolError> {
    match invocation.capability {
        CapabilityId::HostInfo => host_info(sink, deadline),
        CapabilityId::KernelInfo => kernel_info(sink, deadline),
        CapabilityId::ProcessList => {
            let Request::ItemLimit { max_items } = &invocation.request else {
                return Err(ProtocolError::Internal(
                    "process.list request mismatch".into(),
                ));
            };
            process_list(sink, deadline, *max_items)
        }
        CapabilityId::ProcessInspect => {
            let Request::ProcessInspect { pid } = &invocation.request else {
                return Err(ProtocolError::Internal(
                    "process.inspect request mismatch".into(),
                ));
            };
            process_inspect(sink, deadline, *pid)
        }
        CapabilityId::MountList => {
            let Request::ItemLimit { max_items } = &invocation.request else {
                return Err(ProtocolError::Internal(
                    "mount.list request mismatch".into(),
                ));
            };
            mount_list(sink, deadline, *max_items)
        }
        CapabilityId::NetworkResolvers => network_resolvers(sink, deadline),
        CapabilityId::FileStat => {
            let Request::FileStat { path } = &invocation.request else {
                return Err(ProtocolError::Internal("file.stat request mismatch".into()));
            };
            file_stat(sink, deadline, path)
        }
        CapabilityId::FileRead => {
            let Request::FileRead { path, max_bytes } = &invocation.request else {
                return Err(ProtocolError::Internal("file.read request mismatch".into()));
            };
            file_read(sink, deadline, path, *max_bytes)
        }
        _ => unreachable!("host dispatcher received unrelated capability"),
    }
}

fn host_info<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
) -> Result<CapabilityReport, ProtocolError> {
    let capability = CapabilityId::HostInfo;
    let mut coverage = Coverage::default();
    let mut partial = false;
    let mut data = Map::new();
    data.insert("os".into(), json!(std::env::consts::OS));
    data.insert("architecture".into(), json!(std::env::consts::ARCH));

    read_trimmed_field(
        sink,
        capability,
        deadline,
        Path::new("/proc/sys/kernel/hostname"),
        "hostname",
        &mut data,
        &mut coverage,
        &mut partial,
    )?;

    let mut release = None;
    let mut release_error = None;
    for path in [
        Path::new("/etc/os-release"),
        Path::new("/usr/lib/os-release"),
    ] {
        match read_bounded(path, FIXED_SOURCE_BYTES) {
            Ok(value) => {
                release = Some((path, value));
                break;
            }
            Err(error) => release_error = Some((path, error)),
        }
    }

    if let Some((_path, (bytes, truncated))) = release {
        coverage.scanned += bytes.len() as u64;
        if truncated {
            coverage.truncated = true;
            partial = true;
        }
        for (key, value) in parse_os_release(&bytes) {
            data.insert(key, text(&value));
        }
    } else if let Some((path, error)) = release_error {
        partial = true;
        source_failure(sink, capability, path, &error, &mut coverage)?;
    }

    match read_bounded(Path::new("/proc/uptime"), 4096) {
        Ok((bytes, _)) => {
            coverage.scanned += bytes.len() as u64;
            if let Some(raw) = bytes.split(|byte| byte.is_ascii_whitespace()).next()
                && let Ok(text) = std::str::from_utf8(raw)
                && let Ok(seconds) = text.parse::<f64>()
            {
                data.insert("uptime_seconds".into(), json!(seconds));
            } else {
                partial = true;
                malformed_source(sink, capability, Path::new("/proc/uptime"), &mut coverage)?;
            }
        }
        Err(error) => {
            partial = true;
            source_failure(
                sink,
                capability,
                Path::new("/proc/uptime"),
                &error,
                &mut coverage,
            )?;
        }
    }

    if !emit(sink, capability, Value::Object(data), &mut coverage)? {
        return Ok(output_limit(coverage));
    }
    Ok(finish(coverage, partial, None))
}

fn kernel_info<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
) -> Result<CapabilityReport, ProtocolError> {
    let capability = CapabilityId::KernelInfo;
    let mut coverage = Coverage::default();
    let mut partial = false;
    let mut data = Map::new();
    data.insert("os".into(), json!(std::env::consts::OS));
    data.insert("architecture".into(), json!(std::env::consts::ARCH));

    for (path, field) in [
        ("/proc/sys/kernel/ostype", "name"),
        ("/proc/sys/kernel/osrelease", "release"),
        ("/proc/version", "version"),
        ("/proc/cmdline", "command_line"),
    ] {
        read_trimmed_field(
            sink,
            capability,
            deadline,
            Path::new(path),
            field,
            &mut data,
            &mut coverage,
            &mut partial,
        )?;
    }

    if !emit(sink, capability, Value::Object(data), &mut coverage)? {
        return Ok(output_limit(coverage));
    }
    Ok(finish(coverage, partial, None))
}

fn process_list<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
    max_items: usize,
) -> Result<CapabilityReport, ProtocolError> {
    let capability = CapabilityId::ProcessList;
    let mut coverage = Coverage::default();
    let self_pid = std::process::id();
    let capacity = max_items.saturating_sub(1);
    let mut lowest = BinaryHeap::<u32>::with_capacity(capacity.saturating_add(1));

    let directory = match fs::read_dir("/proc") {
        Ok(directory) => directory,
        Err(error) => {
            return unavailable(sink, capability, Path::new("/proc"), error, coverage);
        }
    };

    for entry in directory {
        check_deadline(deadline)?;
        coverage.scanned += 1;
        let Ok(entry) = entry else {
            coverage.skipped += 1;
            continue;
        };
        let Ok(pid) = entry
            .file_name()
            .as_bytes()
            .iter()
            .try_fold(0_u32, |value, byte| {
                byte.is_ascii_digit()
                    .then(|| {
                        value
                            .saturating_mul(10)
                            .saturating_add(u32::from(byte - b'0'))
                    })
                    .ok_or(())
            })
        else {
            continue;
        };
        if pid == 0 || pid == self_pid {
            continue;
        }
        if lowest.len() < capacity {
            lowest.push(pid);
        } else {
            coverage.truncated = true;
            if lowest.peek().is_some_and(|largest| pid < *largest) {
                lowest.pop();
                lowest.push(pid);
            }
        }
    }

    let mut pids = lowest.into_vec();
    pids.sort_unstable();
    if max_items > 0 {
        pids.insert(0, self_pid);
    }

    let mut partial = coverage.truncated;
    let mut cmdline_truncated = false;
    for pid in pids {
        check_deadline(deadline)?;
        match process_summary(pid, pid == self_pid) {
            Ok((data, security_context_complete, shortened_cmdline)) => {
                partial |= !security_context_complete;
                cmdline_truncated |= shortened_cmdline;
                if !emit(sink, capability, data, &mut coverage)? {
                    return Ok(output_limit(coverage));
                }
            }
            Err(error) => {
                partial = true;
                let path = PathBuf::from(format!("/proc/{pid}/stat"));
                source_failure(sink, capability, &path, &error, &mut coverage)?;
            }
        }
    }

    let limit = coverage.truncated.then_some("max_items");
    let mut report = finish(coverage, partial, limit);
    if cmdline_truncated {
        report.coverage.truncated = true;
        report.limits_hit.push("max_line_bytes");
    }
    Ok(report)
}

fn process_summary(pid: u32, is_self: bool) -> io::Result<(Value, bool, bool)> {
    let root = PathBuf::from(format!("/proc/{pid}"));
    let (stat, truncated) = read_bounded(&root.join("stat"), PROCESS_SOURCE_BYTES)?;
    if truncated {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "proc stat exceeds limit",
        ));
    }
    let (parsed_pid, name, state, ppid) = parse_proc_stat(&stat)?;

    let mut data = process_summary_fields(parsed_pid, text(name), text(state), ppid, is_self);
    let mut complete = true;

    match read_bounded(&root.join("status"), PROCESS_SOURCE_BYTES) {
        Ok((status, false)) => add_process_status(&mut data, &status),
        _ => complete = false,
    }

    match read_bounded(&root.join("cgroup"), PROCESS_SOURCE_BYTES) {
        Ok((cgroup, false)) => match process_cgroup_membership(&cgroup, usize::MAX) {
            Ok((value, _)) => {
                data.insert("cgroup_membership".into(), value);
            }
            Err(_) => complete = false,
        },
        _ => complete = false,
    }

    for (source, field) in [("exe", "exe"), ("cwd", "cwd"), ("root", "root")] {
        match fs::read_link(root.join(source)) {
            Ok(path) => {
                data.insert(field.into(), path_value(&path));
            }
            Err(_) => complete = false,
        }
    }

    let mut namespaces = Map::new();
    for name in NAMESPACES {
        match fs::read_link(root.join("ns").join(name)) {
            Ok(path) => {
                namespaces.insert(name.into(), path_value(&path));
            }
            Err(_) => complete = false,
        }
    }
    data.insert("namespaces".into(), Value::Object(namespaces));

    let mut cmdline_truncated = false;
    match read_bounded(&root.join("cmdline"), PROCESS_SOURCE_BYTES) {
        Ok((cmdline, false)) => {
            // Leave room for the record envelope and the cmdline and completeness keys.
            let budget = (crate::cli::MAX_LINE_BYTES as usize)
                .saturating_sub(json_bytes(&data)? + 512);
            let (value, shortened) = process_cmdline(&cmdline, budget, |arg| (text(arg), false))?;
            data.insert("cmdline".into(), value);
            cmdline_truncated = shortened;
            complete &= !shortened;
        }
        _ => complete = false,
    }

    data.insert("security_context_complete".into(), json!(complete));

    Ok((Value::Object(data), complete, cmdline_truncated))
}

fn process_summary_fields(
    pid: u32,
    name: Value,
    state: Value,
    ppid: u32,
    is_self: bool,
) -> Map<String, Value> {
    let mut data = Map::new();
    data.insert("pid".into(), json!(pid));
    data.insert("ppid".into(), json!(ppid));
    data.insert("name".into(), name);
    data.insert("state".into(), state);
    data.insert("is_self".into(), json!(is_self));
    data
}

fn process_arguments(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut arguments = bytes.split(|byte| *byte == 0);
    if bytes.is_empty() || bytes.ends_with(b"\0") {
        let _ = arguments.next_back();
    }
    arguments
}

#[derive(Default)]
struct ProcessDetailCoverage {
    coverage: Coverage,
    sources: Map<String, Value>,
    limits_hit: Vec<&'static str>,
    partial: bool,
}

impl ProcessDetailCoverage {
    fn report(self, outcome: Outcome) -> CapabilityReport {
        CapabilityReport {
            outcome,
            coverage: self.coverage,
            limits_hit: self.limits_hit,
        }
    }

    fn partial(&self) -> bool {
        self.partial
            || self
                .sources
                .values()
                .any(|source| source["availability"] != "available")
    }
}

fn process_inspect<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
    pid: u32,
) -> Result<CapabilityReport, ProtocolError> {
    let capability = CapabilityId::ProcessInspect;
    let root = PathBuf::from(format!("/proc/{pid}"));
    let stat_path = root.join("stat");
    let mut detail = ProcessDetailCoverage::default();
    let Some(stat_bytes) = read_process_source(sink, deadline, "stat", &stat_path, &mut detail)?
    else {
        return Ok(detail.report(Outcome::Unavailable));
    };
    let Some(stat) = process_source_result(
        sink,
        "stat",
        &stat_path,
        parse_process_detail_stat(&stat_bytes),
        &mut detail,
    )?
    else {
        return Ok(detail.report(Outcome::Unavailable));
    };
    if stat.pid != pid {
        return process_raced(sink, &stat_path, detail);
    }
    let Some(resources) = process_source_result(
        sink,
        "stat",
        &stat_path,
        process_resources(
            &stat,
            rustix::param::page_size() as u64,
            rustix::param::clock_ticks_per_second(),
        ),
        &mut detail,
    )?
    else {
        return Ok(detail.report(Outcome::Unavailable));
    };

    let (name, name_truncated) = process_detail_text(stat.name);
    let mut data = process_summary_fields(
        pid,
        name,
        text(stat.state),
        stat.ppid,
        pid == std::process::id(),
    );
    if name_truncated {
        process_detail_limit(sink, "stat", &stat_path, "max_line_bytes", &mut detail)?;
    }
    data.insert("scope".into(), json!("collector_visible"));
    data.insert("resources".into(), resources);
    data.insert("session".into(), process_session(&stat));
    let mut security_context_complete = !name_truncated;

    let status_path = root.join("status");
    if let Some(bytes) = read_process_source(sink, deadline, "status", &status_path, &mut detail)? {
        if process_source_result(
            sink,
            "status",
            &status_path,
            validate_process_status(&bytes),
            &mut detail,
        )?
        .is_some()
        {
            if add_process_status_limited(&mut data, &bytes, PROCESS_DETAIL_VALUE_BYTES / 16) {
                security_context_complete = false;
                process_detail_limit(sink, "status", &status_path, "max_line_bytes", &mut detail)?;
            }
        } else {
            security_context_complete = false;
        }
    } else {
        security_context_complete = false;
    }

    let cmdline_path = root.join("cmdline");
    if let Some(bytes) = read_process_source(sink, deadline, "cmdline", &cmdline_path, &mut detail)?
    {
        if let Some((cmdline, truncated)) = process_source_result(
            sink,
            "cmdline",
            &cmdline_path,
            process_detail_cmdline(&bytes),
            &mut detail,
        )? {
            data.insert("cmdline".into(), cmdline);
            if truncated {
                security_context_complete = false;
                process_detail_limit(
                    sink,
                    "cmdline",
                    &cmdline_path,
                    "max_line_bytes",
                    &mut detail,
                )?;
            }
        } else {
            security_context_complete = false;
        }
    } else {
        security_context_complete = false;
    }

    let cgroup_path = root.join("cgroup");
    if let Some(bytes) = read_process_source(sink, deadline, "cgroup", &cgroup_path, &mut detail)? {
        if let Some((value, truncated)) = process_source_result(
            sink,
            "cgroup",
            &cgroup_path,
            process_cgroup_membership(&bytes, PROCESS_DETAIL_VALUE_BYTES),
            &mut detail,
        )? {
            data.insert("cgroup_membership".into(), value);
            if truncated {
                security_context_complete = false;
                process_detail_limit(sink, "cgroup", &cgroup_path, "max_line_bytes", &mut detail)?;
            }
        } else {
            security_context_complete = false;
        }
    } else {
        security_context_complete = false;
    }

    for source in ["exe", "cwd", "root"] {
        let path = root.join(source);
        check_deadline(deadline)?;
        if let Some(target) =
            process_source_result(sink, source, &path, fs::read_link(&path), &mut detail)?
        {
            let (value, truncated) = process_detail_text(target.as_os_str().as_bytes());
            data.insert(source.into(), value);
            if truncated {
                security_context_complete = false;
                process_detail_limit(sink, source, &path, "max_line_bytes", &mut detail)?;
            }
        } else {
            security_context_complete = false;
        }
    }

    let mut namespaces = Map::new();
    for name in NAMESPACES {
        let source = format!("ns.{name}");
        let path = root.join("ns").join(name);
        check_deadline(deadline)?;
        if let Some(target) =
            process_source_result(sink, &source, &path, fs::read_link(&path), &mut detail)?
        {
            let (value, truncated) = process_detail_text(target.as_os_str().as_bytes());
            namespaces.insert(name.into(), value);
            if truncated {
                security_context_complete = false;
                process_detail_limit(sink, &source, &path, "max_line_bytes", &mut detail)?;
            }
        } else {
            security_context_complete = false;
        }
    }
    data.insert("namespaces".into(), Value::Object(namespaces));
    data.insert(
        "security_context_complete".into(),
        json!(security_context_complete),
    );
    process_ancestry(sink, deadline, pid, stat.ppid, &mut data, &mut detail)?;
    process_security_metadata(sink, deadline, &root, &mut data, &mut detail)?;
    process_fd_inventory(sink, deadline, &root, &mut data, &mut detail)?;

    let limits_path = root.join("limits");
    if let Some(bytes) = read_process_source(sink, deadline, "limits", &limits_path, &mut detail)?
        && let Some((limits, truncated)) = process_source_result(
            sink,
            "limits",
            &limits_path,
            parse_process_limits(&bytes),
            &mut detail,
        )?
    {
        data.insert("rlimits".into(), limits);
        if truncated {
            process_detail_limit(sink, "limits", &limits_path, "max_line_bytes", &mut detail)?;
        }
    }

    let io_path = root.join("io");
    if let Some(bytes) = read_process_source(sink, deadline, "io", &io_path, &mut detail)?
        && let Some(value) =
            process_source_result(sink, "io", &io_path, parse_process_io(&bytes), &mut detail)?
    {
        data.insert("io".into(), value);
    }

    let Some(final_stat) = read_process_source(sink, deadline, "stat", &stat_path, &mut detail)?
    else {
        return Ok(detail.report(Outcome::Unavailable));
    };
    let Some(matches) = process_source_result(
        sink,
        "stat",
        &stat_path,
        process_stat_matches(pid, stat.start_ticks, &final_stat),
        &mut detail,
    )?
    else {
        return Ok(detail.report(Outcome::Unavailable));
    };
    if !matches {
        return process_raced(sink, &stat_path, detail);
    }
    if name_truncated {
        detail.sources["stat"]["availability"] = json!("truncated");
    }

    let partial = detail.partial();
    data.insert(
        "sources".into(),
        Value::Object(std::mem::take(&mut detail.sources)),
    );
    check_deadline(deadline)?;
    if !emit(sink, capability, Value::Object(data), &mut detail.coverage)? {
        return Ok(output_limit(detail.coverage));
    }
    Ok(detail.report(if partial {
        Outcome::Partial
    } else {
        Outcome::Complete
    }))
}

fn process_session(stat: &ProcessStat<'_>) -> Value {
    json!({
        "process_group_id":stat.process_group_id,
        "session_id":stat.session_id,
        "tty": {
            "device_number":stat.tty_number,
            "foreground_process_group_id":stat.foreground_process_group_id,
        },
    })
}

fn process_ancestry<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
    pid: u32,
    ppid: u32,
    data: &mut Map<String, Value>,
    detail: &mut ProcessDetailCoverage,
) -> Result<(), ProtocolError> {
    let source = PathBuf::from(format!("/proc/{pid}/stat"));
    let mut parents = Vec::new();
    let mut current = ppid;
    let mut seen = Vec::new();

    while current != 0 && parents.len() < PROCESS_ANCESTRY_MAX && !seen.contains(&current) {
        check_deadline(deadline)?;
        seen.push(current);
        let path = PathBuf::from(format!("/proc/{current}/stat"));
        let name = format!("ancestry.{}", parents.len());
        let bytes = match read_bounded(&path, PROCESS_SOURCE_BYTES) {
            Ok((bytes, truncated)) => {
                detail.coverage.scanned += bytes.len() as u64;
                if truncated {
                    process_detail_limit(sink, &name, &path, "max_source_bytes", detail)?;
                    detail.partial = true;
                    break;
                }
                bytes
            }
            Err(error) => {
                detail.partial = true;
                process_source_result::<W, Vec<u8>>(sink, &name, &path, Err(error), detail)?;
                break;
            }
        };

        let Some(stat) = process_source_result(
            sink,
            &name,
            &path,
            parse_process_detail_stat(&bytes),
            detail,
        )?
        else {
            detail.partial = true;
            break;
        };
        let (name_value, name_truncated) = process_detail_text(stat.name);
        if name_truncated {
            detail.partial = true;
            process_detail_limit(sink, &name, &path, "max_line_bytes", detail)?;
        }
        parents.push(json!({
            "pid":stat.pid,
            "ppid":stat.ppid,
            "name":name_value,
            "state":text(stat.state),
            "start_time_ticks":stat.start_ticks,
        }));
        current = stat.ppid;
    }

    if current != 0 && parents.len() == PROCESS_ANCESTRY_MAX {
        detail.partial = true;
        detail.coverage.truncated = true;
        if !detail.limits_hit.contains(&"max_ancestry_depth") {
            detail.limits_hit.push("max_ancestry_depth");
        }
        sink.diagnostic(
            CapabilityId::ProcessInspect.id(),
            "limit",
            "limit_reached",
            path_value(&source),
            "process ancestry exceeded its bounded depth",
            1,
        )?;
    }
    data.insert("ancestry".into(), Value::Array(parents));
    Ok(())
}

fn process_security_metadata<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
    root: &Path,
    data: &mut Map<String, Value>,
    detail: &mut ProcessDetailCoverage,
) -> Result<(), ProtocolError> {
    let mut metadata = Map::new();

    let attr_path = root.join("attr/current");
    if let Some(bytes) = read_process_source(sink, deadline, "attr.current", &attr_path, detail)? {
        let (label, truncated) = process_detail_text(bytes.trim_ascii());
        if !bytes.trim_ascii().is_empty() {
            metadata.insert("security_label".into(), label);
        }
        if truncated {
            process_detail_limit(sink, "attr.current", &attr_path, "max_line_bytes", detail)?;
        }
    }

    for (source, field) in [("loginuid", "login_uid"), ("sessionid", "audit_session_id")] {
        let path = root.join(source);
        if let Some(bytes) = read_process_source(sink, deadline, source, &path, detail)?
            && let Some(value) =
                process_source_result(sink, source, &path, parse_process_u32(&bytes), detail)?
        {
            metadata.insert(field.into(), json!(value));
        }
    }

    let exe_path = root.join("exe");
    if let Some(file) = process_source_result(
        sink,
        "exe_metadata",
        &exe_path,
        fs::metadata(&exe_path),
        detail,
    )? {
        let file_type = FileType::from_raw_mode(file.mode());
        metadata.insert(
            "file".into(),
            json!({
                "type":process_file_type(file_type),
                "device":file.dev(),
                "inode":file.ino(),
                "mode":file.mode(),
                "uid":file.uid(),
                "gid":file.gid(),
                "size_bytes":file.size(),
                "hard_links":file.nlink(),
            }),
        );
    }
    if let Some(target) =
        process_source_result(sink, "exe", &exe_path, fs::read_link(&exe_path), detail)?
    {
        metadata.insert(
            "deleted".into(),
            json!(target.as_os_str().as_bytes().ends_with(b" (deleted)")),
        );
    }

    if !metadata.is_empty() {
        data.insert("exec_metadata".into(), Value::Object(metadata));
    }
    Ok(())
}

fn process_fd_inventory<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
    root: &Path,
    data: &mut Map<String, Value>,
    detail: &mut ProcessDetailCoverage,
) -> Result<(), ProtocolError> {
    let fd_dir = root.join("fd");
    let directory = match fs::read_dir(&fd_dir) {
        Ok(directory) => directory,
        Err(error) => {
            process_source_result::<W, fs::ReadDir>(sink, "fd", &fd_dir, Err(error), detail)?;
            return Ok(());
        }
    };
    detail.sources.insert(
        "fd".into(),
        json!({"source":path_value(&fd_dir), "availability":"available"}),
    );

    let mut descriptors = Vec::new();
    let mut skipped = 0_u64;
    let mut descriptor_truncated = false;
    for entry in directory {
        if descriptors.len() > PROCESS_FD_MAX {
            descriptor_truncated = true;
            break;
        }
        check_deadline(deadline)?;
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                skipped += 1;
                detail.partial = true;
                continue;
            }
        };
        let Some(fd) = entry
            .file_name()
            .as_bytes()
            .iter()
            .try_fold(0_u32, |value, byte| {
                if !byte.is_ascii_digit() {
                    return None;
                }
                value.checked_mul(10)?.checked_add(u32::from(byte - b'0'))
            })
        else {
            skipped += 1;
            continue;
        };
        descriptors.push((fd, entry.path()));
    }
    descriptors.sort_unstable_by_key(|(fd, _)| *fd);

    let mut by_kind = BTreeMap::<String, u64>::new();
    let mut pipe_fds = BTreeMap::<u64, (Vec<u32>, usize)>::new();
    let mut socket_inodes = BTreeSet::new();
    let mut entries = Vec::new();
    let mut observed = 0_u64;
    let mut vanished = 0_u64;
    let mut denied = 0_u64;
    let mut fdinfo_failures = 0_u64;
    let mut fdinfo_truncated = false;
    let mut output_size = 2_usize;
    let mut output_truncated = descriptor_truncated;

    for (index, (fd, path)) in descriptors.into_iter().enumerate() {
        if index >= PROCESS_FD_MAX {
            break;
        }
        check_deadline(deadline)?;
        let target = match fs::read_link(&path) {
            Ok(target) => target,
            Err(error) => {
                match error.kind() {
                    io::ErrorKind::NotFound => vanished += 1,
                    io::ErrorKind::PermissionDenied => denied += 1,
                    _ => skipped += 1,
                }
                detail.partial = true;
                continue;
            }
        };
        observed += 1;
        detail.coverage.scanned += 1;
        let target_bytes = target.as_os_str().as_bytes();
        let (mut kind, inode, subtype) = process_fd_target(target_bytes);
        if let Some(inode) = inode {
            if kind == "pipe" {
                pipe_fds.entry(inode).or_default().0.push(fd);
            } else if kind == "socket" {
                socket_inodes.insert(inode);
            }
        }

        let mut entry = Map::new();
        entry.insert("fd".into(), json!(fd));
        if let Some(subtype) = subtype {
            entry.insert("subtype".into(), text(subtype));
        }
        let (target_value, target_truncated) =
            process_bounded_text(target_bytes, PROCESS_FD_TEXT_BYTES);
        entry.insert("target".into(), target_value);
        if target_truncated {
            detail.partial = true;
            output_truncated = true;
        }
        if let Some(inode) = inode {
            entry.insert("inode".into(), json!(inode));
        }

        if let Ok(file) = fs::metadata(&path) {
            let file_type = FileType::from_raw_mode(file.mode());
            if kind == "path" {
                kind = process_file_type(file_type);
            }
            entry.insert(
                "file".into(),
                json!({
                    "type":process_file_type(file_type),
                    "device":file.dev(),
                    "inode":file.ino(),
                    "mode":file.mode(),
                    "uid":file.uid(),
                    "gid":file.gid(),
                    "size_bytes":file.size(),
                }),
            );
        } else {
            skipped += 1;
            detail.partial = true;
        }
        *by_kind.entry(kind.to_owned()).or_default() += 1;
        entry.insert("kind".into(), json!(kind));

        let fdinfo_path = root.join("fdinfo").join(fd.to_string());
        match read_bounded(&fdinfo_path, PROCESS_FDINFO_SOURCE_BYTES) {
            Ok((bytes, truncated)) => {
                detail.coverage.scanned += bytes.len() as u64;
                if truncated {
                    fdinfo_failures += 1;
                    fdinfo_truncated = true;
                    skipped += 1;
                    detail.partial = true;
                } else if let Ok(info) = parse_process_fdinfo(&bytes) {
                    entry.insert("fdinfo".into(), info);
                } else {
                    fdinfo_failures += 1;
                    skipped += 1;
                    detail.partial = true;
                }
            }
            Err(error) => {
                fdinfo_failures += 1;
                detail.partial = true;
                if error.kind() == io::ErrorKind::PermissionDenied {
                    denied += 1;
                } else {
                    vanished += 1;
                }
            }
        }

        let value = Value::Object(entry);
        let added = json_bytes(&value).map_err(|error| {
            ProtocolError::Internal(format!("serialize process FD entry: {error}"))
        })?;
        if entries.len() < PROCESS_FD_ENTRY_MAX
            && output_size + added + usize::from(!entries.is_empty()) <= PROCESS_FD_VALUE_BYTES
        {
            output_size += added + usize::from(!entries.is_empty());
            entries.push(value);
        } else {
            output_truncated = true;
        }
    }

    if fdinfo_truncated {
        output_truncated = true;
        if !detail.limits_hit.contains(&"max_source_bytes") {
            detail.limits_hit.push("max_source_bytes");
        }
    }
    if fdinfo_failures > 0 {
        let availability = if fdinfo_truncated {
            "limit_reached"
        } else {
            "io_error"
        };
        detail.sources.insert(
            "fdinfo".into(),
            json!({"source":path_value(&root.join("fdinfo")), "availability":availability}),
        );
        if fdinfo_truncated {
            sink.diagnostic(
                CapabilityId::ProcessInspect.id(),
                "limit",
                "limit_reached",
                path_value(&root.join("fdinfo")),
                "one or more process fdinfo files exceeded the bounded read limit",
                1,
            )?;
        } else {
            source_failure(
                sink,
                CapabilityId::ProcessInspect,
                &root.join("fdinfo"),
                &io::Error::other(format!("{fdinfo_failures} fdinfo entries were unavailable")),
                &mut detail.coverage,
            )?;
        }
    } else {
        detail.sources.insert(
            "fdinfo".into(),
            json!({"source":path_value(&root.join("fdinfo")), "availability":"available"}),
        );
    }

    let sockets = process_socket_map(sink, deadline, root, socket_inodes, detail)?;
    for (fds, size) in pipe_fds.values_mut().filter(|(fds, _)| fds.len() > 1) {
        *size = json_bytes(fds).map_err(|error| {
            ProtocolError::Internal(format!("serialize process pipe descriptors: {error}"))
        })?;
    }
    let mut admit_relationship = |key: &str, value_size| {
        // The base entry is already counted. Add only the comma, quoted key, colon and value.
        let added = key.len() + 4 + value_size;
        if output_size + added > PROCESS_FD_VALUE_BYTES {
            output_truncated = true;
            return false;
        }
        output_size += added;
        true
    };
    for entry in &mut entries {
        let Some(object) = entry.as_object_mut() else {
            continue;
        };
        let Some(inode) = object.get("inode").and_then(Value::as_u64) else {
            continue;
        };
        let is_socket = object.get("kind").and_then(Value::as_str) == Some("socket");
        if is_socket && let Some(socket) = sockets.get(&inode) {
            let size = json_bytes(socket).map_err(|error| {
                ProtocolError::Internal(format!("serialize process socket metadata: {error}"))
            })?;
            if admit_relationship("socket", size) {
                object.insert("socket".into(), socket.clone());
            }
        }
        if object.get("kind").and_then(Value::as_str) == Some("pipe")
            && let Some((fds, size)) = pipe_fds.get(&inode)
            && *size > 0
            && admit_relationship("peer_fds", *size)
        {
            object.insert("peer_fds".into(), json!(fds));
        }
    }

    if output_truncated {
        detail.partial = true;
        detail.coverage.truncated = true;
        if !detail.limits_hit.contains(&"max_fd_inventory") {
            detail.limits_hit.push("max_fd_inventory");
        }
    }

    data.insert(
        "fds".into(),
        json!({
            "summary": {
                "observed":observed,
                "by_kind":by_kind,
                "skipped":skipped,
                "vanished":vanished,
                "denied":denied,
            },
            "entries":entries,
            "coverage": {
                "observed":observed,
                "skipped":skipped,
                "denied":denied,
                "vanished":vanished,
                "truncated":output_truncated,
            },
        }),
    );
    Ok(())
}

const PROCESS_FD_TEXT_BYTES: usize = 2048;

fn process_bounded_text(bytes: &[u8], maximum: usize) -> (Value, bool) {
    let length = bytes.len().min(maximum);
    (text(&bytes[..length]), length < bytes.len())
}

fn process_file_type(file_type: FileType) -> &'static str {
    if file_type.is_file() {
        "regular_file"
    } else if file_type.is_dir() {
        "directory"
    } else if file_type.is_symlink() {
        "symlink"
    } else if file_type.is_socket() {
        "socket"
    } else if file_type.is_fifo() {
        "fifo"
    } else if file_type.is_char_device() {
        "character_device"
    } else if file_type.is_block_device() {
        "block_device"
    } else {
        "other"
    }
}

fn process_fd_target(target: &[u8]) -> (&'static str, Option<u64>, Option<&[u8]>) {
    if let Some(inode) = procfs::socket_inode(target) {
        return ("socket", Some(inode), None);
    }
    if let Some(value) = target
        .strip_prefix(b"pipe:[")
        .and_then(|value| value.strip_suffix(b"]"))
        .and_then(|value| parse_u64(value).ok())
    {
        return ("pipe", Some(value), None);
    }
    if let Some(subtype) = target
        .strip_prefix(b"anon_inode:[")
        .and_then(|value| value.strip_suffix(b"]"))
    {
        return ("anon_inode", None, Some(subtype));
    }
    ("path", None, None)
}

fn parse_process_fdinfo(bytes: &[u8]) -> io::Result<Value> {
    let mut data = Map::new();
    let mut epoll_targets = Vec::new();
    for line in bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let Some(separator) = line.iter().position(|byte| *byte == b':') else {
            return Err(malformed("malformed process fdinfo line"));
        };
        let key = &line[..separator];
        let value = line[separator + 1..].trim_ascii();
        match key {
            b"pos" => {
                data.insert("position".into(), json!(parse_u64(value)?));
            }
            b"flags" => {
                data.insert("flags".into(), text(value));
            }
            b"mnt_id" => {
                data.insert("mount_id".into(), json!(parse_u64(value)?));
            }
            b"ino" => {
                data.insert("inode".into(), json!(parse_u64(value)?));
            }
            b"tfd" => {
                let fd = value
                    .split(|byte| byte.is_ascii_whitespace())
                    .next()
                    .ok_or_else(|| malformed("missing epoll target fd"))?;
                epoll_targets.push(parse_u64(fd)?);
            }
            _ => {}
        }
    }
    if !epoll_targets.is_empty() {
        data.insert("epoll_targets".into(), json!(epoll_targets));
    }
    Ok(Value::Object(data))
}

fn process_socket_map<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
    root: &Path,
    wanted: BTreeSet<u64>,
    detail: &mut ProcessDetailCoverage,
) -> Result<BTreeMap<u64, Value>, ProtocolError> {
    if wanted.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut sockets = BTreeMap::new();
    for (name, protocol, family) in [
        ("tcp", "tcp", "ipv4"),
        ("tcp6", "tcp", "ipv6"),
        ("udp", "udp", "ipv4"),
        ("udp6", "udp", "ipv6"),
    ] {
        check_deadline(deadline)?;
        let path = root.join("net").join(name);
        let bytes = match read_bounded(&path, PROCESS_SOURCE_BYTES) {
            Ok((bytes, truncated)) => {
                detail.coverage.scanned += bytes.len() as u64;
                if truncated {
                    process_detail_limit(
                        sink,
                        &format!("net.{name}"),
                        &path,
                        "max_source_bytes",
                        detail,
                    )?;
                    None
                } else {
                    process_source_result(sink, &format!("net.{name}"), &path, Ok(bytes), detail)?
                }
            }
            Err(error) => {
                process_source_result(sink, &format!("net.{name}"), &path, Err(error), detail)?
            }
        };
        let Some(bytes) = bytes else {
            continue;
        };
        for line in bytes.split(|byte| *byte == b'\n').skip(1) {
            if line.is_empty() {
                continue;
            }
            let socket = match procfs::parse_inet_socket(line, family == "ipv6") {
                Ok(socket) if wanted.contains(&socket.inode) => socket,
                Ok(_) => continue,
                Err(_) => {
                    detail.partial = true;
                    continue;
                }
            };
            sockets.insert(
                socket.inode,
                json!({
                    "protocol":protocol,
                    "family":family,
                    "local_address":socket.local.ip().to_string(),
                    "local_port":socket.local.port(),
                    "remote_address":socket.remote.ip().to_string(),
                    "remote_port":socket.remote.port(),
                    "state":procfs::socket_state(protocol, socket.state),
                    "uid":socket.uid,
                    "source":path_value(&path),
                }),
            );
        }
    }

    let path = root.join("net/unix");
    let bytes = match read_bounded(&path, PROCESS_SOURCE_BYTES) {
        Ok((bytes, truncated)) => {
            detail.coverage.scanned += bytes.len() as u64;
            if truncated {
                process_detail_limit(sink, "net.unix", &path, "max_source_bytes", detail)?;
                None
            } else {
                process_source_result(sink, "net.unix", &path, Ok(bytes), detail)?
            }
        }
        Err(error) => process_source_result(sink, "net.unix", &path, Err(error), detail)?,
    };
    if let Some(bytes) = bytes {
        for line in bytes.split(|byte| *byte == b'\n').skip(1) {
            let Some(socket) = procfs::parse_unix_socket(line) else {
                continue;
            };
            if wanted.contains(&socket.inode) {
                let mut value = Map::new();
                value.insert("protocol".into(), json!("unix"));
                value.insert("family".into(), json!("unix"));
                value.insert("state".into(), json!(format!("{:02x}", socket.state)));
                value.insert("socket_type".into(), json!(socket.socket_type));
                value.insert("listening".into(), json!(socket.listening()));
                value.insert("source".into(), path_value(&path));
                if let Some(path) = socket.path {
                    value.insert("path".into(), text(path));
                }
                sockets.insert(socket.inode, Value::Object(value));
            }
        }
    }
    Ok(sockets)
}

fn read_process_source<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
    name: &str,
    path: &Path,
    detail: &mut ProcessDetailCoverage,
) -> Result<Option<Vec<u8>>, ProtocolError> {
    check_deadline(deadline)?;
    match read_bounded(path, PROCESS_SOURCE_BYTES) {
        Ok((bytes, truncated)) => {
            detail.coverage.scanned += bytes.len() as u64;
            if truncated {
                process_detail_limit(sink, name, path, "max_source_bytes", detail)?;
                Ok(None)
            } else {
                process_source_result(sink, name, path, Ok(bytes), detail)
            }
        }
        Err(error) => process_source_result(sink, name, path, Err(error), detail),
    }
}

fn process_source_result<W: Write, T>(
    sink: &mut RecordSink<'_, W>,
    name: &str,
    path: &Path,
    result: io::Result<T>,
    detail: &mut ProcessDetailCoverage,
) -> Result<Option<T>, ProtocolError> {
    let availability = match &result {
        Ok(_) => "available",
        Err(error) => match error.kind() {
            io::ErrorKind::NotFound => "not_found",
            io::ErrorKind::PermissionDenied => "permission_denied",
            io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput => "malformed",
            _ => "io_error",
        },
    };
    detail.sources.insert(
        name.into(),
        json!({"source":path_value(path), "availability":availability}),
    );
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) => {
            source_failure(
                sink,
                CapabilityId::ProcessInspect,
                path,
                &error,
                &mut detail.coverage,
            )?;
            Ok(None)
        }
    }
}

fn process_detail_limit<W: Write>(
    sink: &mut RecordSink<'_, W>,
    name: &str,
    path: &Path,
    limit: &'static str,
    detail: &mut ProcessDetailCoverage,
) -> Result<(), ProtocolError> {
    detail.coverage.truncated = true;
    if !detail.limits_hit.contains(&limit) {
        detail.limits_hit.push(limit);
    }
    detail.sources.insert(
        name.into(),
        json!({"source":path_value(path), "availability":"limit_reached"}),
    );
    sink.diagnostic(
        CapabilityId::ProcessInspect.id(),
        "limit",
        "limit_reached",
        path_value(path),
        if limit == "max_source_bytes" {
            "process source exceeds its bounded read limit"
        } else {
            "process source was shortened to fit its JSONL line budget"
        },
        1,
    )
}

fn process_raced<W: Write>(
    sink: &mut RecordSink<'_, W>,
    path: &Path,
    mut detail: ProcessDetailCoverage,
) -> Result<CapabilityReport, ProtocolError> {
    detail.coverage.skipped += 1;
    sink.diagnostic(
        CapabilityId::ProcessInspect.id(),
        "source",
        "raced",
        path_value(path),
        "process changed while its sources were being read; snapshot discarded",
        1,
    )?;
    Ok(detail.report(Outcome::Unavailable))
}

fn process_detail_text(bytes: &[u8]) -> (Value, bool) {
    // A lossy display (up to six JSON bytes per control byte) plus base64 stays below eight
    // bytes per input byte.
    let maximum = PROCESS_DETAIL_VALUE_BYTES.saturating_sub(128) / 8;
    let length = bytes.len().min(maximum);
    (text(&bytes[..length]), length < bytes.len())
}

#[derive(Default)]
struct JsonBytes(usize);

impl Write for JsonBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn json_bytes(value: &(impl serde::Serialize + ?Sized)) -> io::Result<usize> {
    let mut writer = JsonBytes::default();
    serde_json::to_writer(&mut writer, value).map_err(io::Error::other)?;
    Ok(writer.0)
}

fn process_detail_cmdline(bytes: &[u8]) -> io::Result<(Value, bool)> {
    process_cmdline(bytes, PROCESS_DETAIL_VALUE_BYTES, process_detail_text)
}

fn process_cmdline(
    bytes: &[u8],
    budget: usize,
    encode_argument: impl Fn(&[u8]) -> (Value, bool),
) -> io::Result<(Value, bool)> {
    let mut values = Vec::new();
    let mut size = 2;
    let mut truncated = false;
    for argument in process_arguments(bytes) {
        let (value, shortened) = encode_argument(argument);
        let added = json_bytes(&value)? + usize::from(!values.is_empty());
        if size + added > budget {
            truncated = true;
            break;
        }
        size += added;
        values.push(value);
        truncated |= shortened;
        if shortened {
            break;
        }
    }
    Ok((Value::Array(values), truncated))
}

fn mount_list<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
    max_items: usize,
) -> Result<CapabilityReport, ProtocolError> {
    let capability = CapabilityId::MountList;
    let source = Path::new("/proc/self/mountinfo");
    let file = match File::open(source) {
        Ok(file) => file,
        Err(error) => {
            return unavailable(sink, capability, source, error, Coverage::default());
        }
    };

    let namespace = fs::read_link("/proc/self/ns/mnt")
        .ok()
        .map(|path| path_value(&path));

    mount_list_from_reader(
        sink,
        deadline,
        max_items,
        source,
        BufReader::new(file),
        namespace,
    )
}

fn mount_list_from_reader<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
    max_items: usize,
    source: &Path,
    mut reader: impl BufRead,
    namespace: Option<Value>,
) -> Result<CapabilityReport, ProtocolError> {
    let capability = CapabilityId::MountList;
    let mut coverage = Coverage::default();
    let mut line = Vec::new();
    let mut partial = false;

    loop {
        check_deadline(deadline)?;
        line.clear();
        let read = match reader.read_until(b'\n', &mut line) {
            Ok(read) => read,
            Err(error) => return source_read_failure(sink, capability, source, error, coverage),
        };
        if read == 0 {
            break;
        }

        coverage.scanned += read as u64;
        if coverage.scanned > MOUNT_SOURCE_BYTES {
            coverage.truncated = true;
            partial = true;
            break;
        }

        if line.len() > 128 << 10 {
            coverage.skipped += 1;
            partial = true;
            malformed_source(sink, capability, source, &mut coverage)?;
            continue;
        }

        while line
            .last()
            .is_some_and(|byte| *byte == b'\n' || *byte == b'\r')
        {
            line.pop();
        }

        let data = match parse_mountinfo(&line, namespace.clone()) {
            Ok(data) => data,
            Err(()) => {
                coverage.skipped += 1;
                partial = true;
                malformed_source(sink, capability, source, &mut coverage)?;
                continue;
            }
        };

        if coverage.observed as usize >= max_items {
            coverage.truncated = true;
            partial = true;
            break;
        }

        if !emit(sink, capability, data, &mut coverage)? {
            return Ok(output_limit(coverage));
        }
    }

    let limit = coverage
        .truncated
        .then_some(if coverage.scanned > MOUNT_SOURCE_BYTES {
            "max_source_bytes"
        } else {
            "max_items"
        });
    Ok(finish(coverage, partial, limit))
}

fn network_resolvers<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
) -> Result<CapabilityReport, ProtocolError> {
    let capability = CapabilityId::NetworkResolvers;
    let mut coverage = Coverage::default();
    let mut partial = false;
    let mut any_source = false;
    for path in [
        "/etc/resolv.conf",
        "/etc/hosts",
        "/etc/nsswitch.conf",
        "/etc/systemd/resolved.conf",
        "/run/systemd/resolve/resolv.conf",
        "/run/systemd/resolve/stub-resolv.conf",
    ] {
        check_deadline(deadline)?;
        let path = Path::new(path);
        let (bytes, truncated) = match read_bounded(path, RESOLVER_SOURCE_BYTES) {
            Ok(result) => result,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                coverage.vanished += 1;
                continue;
            }
            Err(error) => {
                partial = true;
                source_failure(sink, capability, path, &error, &mut coverage)?;
                continue;
            }
        };

        any_source = true;
        coverage.scanned += bytes.len() as u64;
        coverage.truncated |= truncated;
        partial |= truncated;

        for (line_number, raw) in bytes.split(|byte| *byte == b'\n').enumerate() {
            check_deadline(deadline)?;
            let line = raw
                .split(|byte| *byte == b'#' || *byte == b';')
                .next()
                .unwrap_or_default();
            let fields = line
                .split(|byte| byte.is_ascii_whitespace())
                .filter(|field| !field.is_empty())
                .collect::<Vec<_>>();

            if fields.is_empty() {
                continue;
            }
            let data = json!({
                "source":path_value(path),
                "line":line_number + 1,
                "name":text(fields[0]),
                "values":fields[1..].iter().map(|value| text(value)).collect::<Vec<_>>(),
            });

            if !emit(sink, capability, data, &mut coverage)? {
                return Ok(output_limit(coverage));
            }
        }
    }

    if !any_source {
        return unavailable(
            sink,
            capability,
            Path::new("/etc/resolv.conf"),
            io::Error::new(io::ErrorKind::NotFound, "no name-resolution source found"),
            coverage,
        );
    }

    let limit = coverage.truncated.then_some("max_source_bytes");
    Ok(finish(coverage, partial, limit))
}

fn file_stat<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
    path: &Path,
) -> Result<CapabilityReport, ProtocolError> {
    check_deadline(deadline)?;
    let capability = CapabilityId::FileStat;
    let mut coverage = Coverage::default();
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) => return unavailable(sink, capability, path, error, coverage),
    };

    coverage.scanned = 1;
    let kind = if metadata.file_type().is_symlink() {
        "symlink"
    } else if metadata.is_file() {
        "regular"
    } else if metadata.is_dir() {
        "directory"
    } else {
        "special"
    };

    let mut data = json!({
        "path":path_value(path),
        "type":kind,
        "size":metadata.len(),
        "mode":metadata.mode(),
        "uid":metadata.uid(),
        "gid":metadata.gid(),
        "device":metadata.dev(),
        "inode":metadata.ino(),
        "modified_seconds":metadata.mtime(),
        "modified_nanoseconds":metadata.mtime_nsec(),
    });

    if metadata.file_type().is_symlink()
        && let Ok(target) = fs::read_link(path)
    {
        data["link_target"] = path_value(&target);
    }

    if !emit(sink, capability, data, &mut coverage)? {
        return Ok(output_limit(coverage));
    }
    Ok(CapabilityReport::complete(coverage))
}

fn file_read<W: Write>(
    sink: &mut RecordSink<'_, W>,
    deadline: ExecutionContext<'_>,
    path: &Path,
    max_bytes: u64,
) -> Result<CapabilityReport, ProtocolError> {
    check_deadline(deadline)?;
    let capability = CapabilityId::FileRead;
    let mut coverage = Coverage::default();
    let mut file = match open_regular(path) {
        Ok(file) => file,
        Err(error) => return unavailable(sink, capability, path, error, coverage),
    };

    let mut offset = 0_u64;
    let mut buffer = vec![0_u8; FILE_CHUNK_BYTES];
    let mut eof = false;

    while offset < max_bytes {
        check_deadline(deadline)?;
        let remaining = usize::try_from((max_bytes - offset).min(FILE_CHUNK_BYTES as u64))
            .expect("chunk bound fits usize");
        let read = match file.read(&mut buffer[..remaining]) {
            Ok(read) => read,
            Err(error) => {
                return source_read_failure(sink, capability, path, error, coverage);
            }
        };

        if read == 0 {
            eof = true;
            break;
        }

        let bytes = &buffer[..read];
        let (encoding, content) = match std::str::from_utf8(bytes) {
            Ok(text) if file_chunk_text_fits(text)? => ("utf-8", text.to_owned()),
            _ => (
                "base64",
                base64::engine::general_purpose::STANDARD.encode(bytes),
            ),
        };

        let data = json!({
            "path":path_value(path),
            "offset":offset,
            "bytes":read,
            "encoding":encoding,
            "content":content,
            "eof":false,
        });

        if !emit(sink, capability, data, &mut coverage)? {
            return Ok(output_limit(coverage));
        }

        offset += read as u64;
        coverage.scanned += read as u64;
    }

    if !eof {
        let mut probe = [0_u8; 1];
        eof = match file.read(&mut probe) {
            Ok(0) => true,
            Ok(_) => false,
            Err(error) => {
                return source_read_failure(sink, capability, path, error, coverage);
            }
        };
    }

    if eof {
        let data = json!({
            "path":path_value(path),
            "offset":offset,
            "bytes":0,
            "encoding":"utf-8",
            "content":"",
            "eof":true,
        });
        if !emit(sink, capability, data, &mut coverage)? {
            return Ok(output_limit(coverage));
        }
    }

    Ok(finish(coverage, !eof, (!eof).then_some("max_bytes")))
}

fn file_chunk_text_fits(text: &str) -> Result<bool, ProtocolError> {
    if text.len() <= (FILE_CONTENT_JSON_BYTES - 2) / 6 {
        return Ok(true);
    }
    let size = json_bytes(text).map_err(|error| {
        ProtocolError::Internal(format!("serialize file chunk text: {error}"))
    })?;
    Ok(size <= FILE_CONTENT_JSON_BYTES)
}

fn open_regular(path: &Path) -> io::Result<File> {
    let path_fd = open(
        path,
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let stat = fstat(&path_fd)?;

    if !FileType::from_raw_mode(stat.st_mode).is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "file.read accepts only regular files",
        ));
    }

    let fd_path = format!("/proc/self/fd/{}", path_fd.as_raw_fd());
    let read_fd = open(
        fd_path,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?;

    Ok(File::from(read_fd))
}

#[allow(clippy::too_many_arguments)]
fn read_trimmed_field<W: Write>(
    sink: &mut RecordSink<'_, W>,
    capability: CapabilityId,
    deadline: ExecutionContext<'_>,
    path: &Path,
    field: &str,
    data: &mut Map<String, Value>,
    coverage: &mut Coverage,
    partial: &mut bool,
) -> Result<(), ProtocolError> {
    check_deadline(deadline)?;
    match read_bounded(path, FIXED_SOURCE_BYTES) {
        Ok((mut bytes, truncated)) => {
            while bytes.last().is_some_and(|byte| byte.is_ascii_whitespace()) {
                bytes.pop();
            }
            coverage.scanned += bytes.len() as u64;
            coverage.truncated |= truncated;
            *partial |= truncated;
            data.insert(field.into(), text(&bytes));
        }
        Err(error) => {
            *partial = true;
            source_failure(sink, capability, path, &error, coverage)?;
        }
    }
    Ok(())
}

fn parse_os_release(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut output = BTreeMap::new();
    for raw in bytes.split(|byte| *byte == b'\n') {
        let Some(separator) = raw.iter().position(|byte| *byte == b'=') else {
            continue;
        };
        let Ok(key) = std::str::from_utf8(&raw[..separator]) else {
            continue;
        };
        if !matches!(key, "PRETTY_NAME" | "ID" | "VERSION_ID") {
            continue;
        }

        let mut value = raw[separator + 1..].to_vec();
        if value.len() >= 2
            && ((value[0] == b'"' && value.last() == Some(&b'"'))
                || (value[0] == b'\'' && value.last() == Some(&b'\'')))
        {
            value.remove(0);
            value.pop();
        }

        let field = match key {
            "PRETTY_NAME" => "distribution",
            "ID" => "distribution_id",
            "VERSION_ID" => "distribution_version",
            _ => unreachable!(),
        };
        output.insert(field.into(), value);
    }

    output
}

fn parse_proc_stat(bytes: &[u8]) -> io::Result<(u32, &[u8], &[u8], u32)> {
    let (pid, name, fields) = proc_stat_parts(bytes)?;
    let mut fields = fields
        .split(|byte| byte.is_ascii_whitespace())
        .filter(|field| !field.is_empty());
    let state = fields.next().ok_or_else(invalid_data)?;
    let ppid = parse_ascii_u32(fields.next().ok_or_else(invalid_data)?)?;
    fields.next().ok_or_else(invalid_data)?;
    Ok((pid, name, state, ppid))
}

fn proc_stat_parts(bytes: &[u8]) -> io::Result<(u32, &[u8], &[u8])> {
    let head = procfs::parse_stat_head(bytes).ok_or_else(invalid_data)?;
    Ok((head.pid, head.comm, head.fields))
}

struct ProcessStat<'a> {
    pid: u32,
    name: &'a [u8],
    state: &'a [u8],
    ppid: u32,
    process_group_id: u32,
    session_id: u32,
    tty_number: i64,
    foreground_process_group_id: i64,
    start_ticks: u64,
    cpu_user_ticks: u64,
    cpu_system_ticks: u64,
    threads: u64,
    virtual_size_bytes: u64,
    rss_pages: u64,
}

fn parse_process_detail_stat(bytes: &[u8]) -> io::Result<ProcessStat<'_>> {
    let (pid, name, fields) = proc_stat_parts(bytes)?;
    let mut input = fields
        .split(|byte| byte.is_ascii_whitespace())
        .filter(|field| !field.is_empty());
    let mut fields = [b"".as_slice(); 22];
    for field in &mut fields {
        *field = input.next().ok_or_else(invalid_data)?;
    }
    if pid == 0 || fields[0].len() != 1 || !fields[0][0].is_ascii_alphabetic() {
        return Err(invalid_data());
    }
    Ok(ProcessStat {
        pid,
        name,
        state: fields[0],
        ppid: parse_ascii_u32(fields[1])?,
        process_group_id: parse_ascii_u32(fields[2])?,
        session_id: parse_ascii_u32(fields[3])?,
        tty_number: parse_ascii_i64(fields[4])?,
        foreground_process_group_id: parse_ascii_i64(fields[5])?,
        start_ticks: parse_u64(fields[19])?,
        cpu_user_ticks: parse_u64(fields[11])?,
        cpu_system_ticks: parse_u64(fields[12])?,
        threads: parse_u64(fields[17])?,
        virtual_size_bytes: parse_u64(fields[20])?,
        rss_pages: parse_u64(fields[21])?,
    })
}

fn process_resources(
    stat: &ProcessStat<'_>,
    page_size_bytes: u64,
    clock_ticks_per_second: u64,
) -> io::Result<Value> {
    if page_size_bytes == 0 || clock_ticks_per_second == 0 {
        return Err(invalid_data());
    }
    let rss_bytes = stat
        .rss_pages
        .checked_mul(page_size_bytes)
        .ok_or_else(invalid_data)?;
    Ok(json!({
        "rss_bytes":rss_bytes,
        "virtual_size_bytes":stat.virtual_size_bytes,
        "threads":stat.threads,
        "cpu_user_ticks":stat.cpu_user_ticks,
        "cpu_system_ticks":stat.cpu_system_ticks,
        "clock_ticks_per_second":clock_ticks_per_second,
    }))
}

fn process_cgroup_membership(bytes: &[u8], budget: usize) -> io::Result<(Value, bool)> {
    let entries = crate::environment::parse_cgroup_membership(bytes)?;
    let mut values = Vec::new();
    let mut size = 2;
    for entry in entries {
        let mut fields = Map::new();
        match entry.hierarchy {
            crate::environment::CgroupHierarchy::Unified => {
                fields.insert("hierarchy_kind".into(), Value::String("unified".into()));
            }
            crate::environment::CgroupHierarchy::Legacy {
                hierarchy_id,
                controllers,
            } => {
                fields.insert("hierarchy_kind".into(), Value::String("legacy".into()));
                fields.insert("hierarchy_id".into(), Value::from(hierarchy_id));
                fields.insert(
                    "controllers".into(),
                    Value::Array(controllers.into_iter().map(Value::String).collect()),
                );
            }
        }
        fields.insert(
            "namespace_relative_path".into(),
            text(entry.namespace_relative_path.as_bytes()),
        );
        let value = Value::Object(fields);
        if budget != usize::MAX {
            let added = json_bytes(&value)? + usize::from(!values.is_empty());
            if size + added > budget {
                return Ok((Value::Array(values), true));
            }
            size += added;
        }
        values.push(value);
    }
    Ok((Value::Array(values), false))
}

fn process_stat_matches(pid: u32, start_ticks: u64, bytes: &[u8]) -> io::Result<bool> {
    let current = parse_process_detail_stat(bytes)?;
    Ok(current.pid == pid && current.start_ticks == start_ticks)
}

fn validate_process_status(bytes: &[u8]) -> io::Result<()> {
    let mut uid = false;
    let mut gid = false;
    for line in bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let separator = line
            .iter()
            .position(|byte| *byte == b':')
            .ok_or_else(invalid_data)?;
        let key = &line[..separator];
        let value = line[separator + 1..].trim_ascii();
        match key {
            b"Uid" | b"Gid" => {
                let mut count = 0;
                for field in value
                    .split(|byte| byte.is_ascii_whitespace())
                    .filter(|field| !field.is_empty())
                {
                    parse_ascii_u32(field)?;
                    count += 1;
                }
                if count != 4 {
                    return Err(invalid_data());
                }
                uid |= key == b"Uid";
                gid |= key == b"Gid";
            }
            b"Groups" => {
                for field in value
                    .split(|byte| byte.is_ascii_whitespace())
                    .filter(|field| !field.is_empty())
                {
                    parse_ascii_u32(field)?;
                }
            }
            b"CapInh" | b"CapPrm" | b"CapEff" | b"CapBnd" | b"CapAmb" => {
                if value.len() > 16 {
                    return Err(invalid_data());
                }
                hex_u64(value)?;
            }
            b"NoNewPrivs" if !matches!(value, b"0" | b"1") => {
                return Err(invalid_data());
            }
            b"Seccomp" | b"Seccomp_filters" => {
                parse_ascii_u32(value)?;
            }
            b"Umask"
                if value.is_empty()
                    || value.len() > 4
                    || value.iter().any(|byte| !(b'0'..=b'7').contains(byte)) =>
            {
                return Err(invalid_data());
            }
            _ => {}
        }
    }
    if !uid || !gid {
        return Err(invalid_data());
    }
    Ok(())
}

fn parse_process_limits(bytes: &[u8]) -> io::Result<(Value, bool)> {
    let mut lines = bytes
        .split(|byte| *byte == b'\n')
        .map(<[u8]>::trim_ascii)
        .filter(|line| !line.is_empty());
    let header = lines.next().ok_or_else(invalid_data)?;
    let expected: &[&[u8]] = &[b"Limit", b"Soft", b"Limit", b"Hard", b"Limit", b"Units"];
    if !header
        .split(|byte| byte.is_ascii_whitespace())
        .filter(|field| !field.is_empty())
        .eq(expected.iter().copied())
    {
        return Err(invalid_data());
    }
    let mut values = Vec::new();
    let mut size = 2;
    let mut truncated = false;
    let mut output_full = false;
    let mut count = 0;
    for line in lines {
        let (before, last) = last_proc_field(line)?;
        let (before, hard, units) = if last == b"unlimited" || last.iter().all(u8::is_ascii_digit) {
            (before, last, None)
        } else {
            let (before, hard) = last_proc_field(before)?;
            (before, hard, Some(last))
        };
        let (name, soft) = last_proc_field(before)?;
        let soft = parse_process_limit_value(soft)?;
        let hard = parse_process_limit_value(hard)?;
        count += 1;
        if output_full {
            continue;
        }
        let (name, name_truncated) = process_detail_text(name);
        let mut value = Map::new();
        value.insert("name".into(), name);
        value.insert("soft".into(), soft);
        value.insert("hard".into(), hard);
        truncated |= name_truncated;
        if let Some(units) = units {
            let (units, units_truncated) = process_detail_text(units);
            value.insert("units".into(), units);
            truncated |= units_truncated;
        }
        let value = Value::Object(value);
        let added = json_bytes(&value)? + usize::from(!values.is_empty());
        if size + added > PROCESS_DETAIL_VALUE_BYTES {
            output_full = true;
            truncated = true;
            continue;
        }
        size += added;
        values.push(value);
    }
    if count == 0 {
        return Err(invalid_data());
    }
    Ok((Value::Array(values), truncated))
}

fn last_proc_field(bytes: &[u8]) -> io::Result<(&[u8], &[u8])> {
    let separator = bytes
        .iter()
        .rposition(|byte| byte.is_ascii_whitespace())
        .ok_or_else(invalid_data)?;
    let before = bytes[..separator].trim_ascii_end();
    let last = &bytes[separator + 1..];
    if before.is_empty() || last.is_empty() {
        return Err(invalid_data());
    }
    Ok((before, last))
}

fn parse_process_limit_value(bytes: &[u8]) -> io::Result<Value> {
    if bytes == b"unlimited" {
        Ok(json!("unlimited"))
    } else {
        parse_u64(bytes).map(Value::from)
    }
}

fn parse_process_io(bytes: &[u8]) -> io::Result<Value> {
    let mut data = Map::new();
    for line in bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let separator = line
            .iter()
            .position(|byte| *byte == b':')
            .ok_or_else(invalid_data)?;
        let key = match &line[..separator] {
            b"rchar" => "read_interface_bytes",
            b"wchar" => "write_interface_bytes",
            b"syscr" => "read_calls",
            b"syscw" => "write_calls",
            b"read_bytes" => "accounted_storage_read_bytes",
            b"write_bytes" => "accounted_storage_write_bytes",
            b"cancelled_write_bytes" => "accounted_cancelled_storage_write_bytes",
            _ => continue,
        };
        if data.contains_key(key) {
            return Err(invalid_data());
        }
        data.insert(key.into(), json!(parse_u64(&line[separator + 1..])?));
    }
    if data.len() != 7 {
        return Err(invalid_data());
    }
    Ok(Value::Object(data))
}

fn add_process_status(data: &mut Map<String, Value>, bytes: &[u8]) {
    add_process_status_limited(data, bytes, usize::MAX);
}

fn add_process_status_limited(
    data: &mut Map<String, Value>,
    bytes: &[u8],
    max_groups: usize,
) -> bool {
    let mut truncated = false;
    for line in bytes.split(|byte| *byte == b'\n') {
        let Some(separator) = line.iter().position(|byte| *byte == b':') else {
            continue;
        };
        let key = &line[..separator];
        let value = line[separator + 1..].trim_ascii();
        match key {
            b"Uid" | b"Gid" => {
                let values = value
                    .split(|byte| byte.is_ascii_whitespace())
                    .filter_map(|value| parse_ascii_u32(value).ok())
                    .collect::<Vec<_>>();
                if values.len() == 4 {
                    let name = if key == b"Uid" { "uids" } else { "gids" };
                    data.insert(
                        name.into(),
                        json!({
                            "real":values[0],
                            "effective":values[1],
                            "saved":values[2],
                            "filesystem":values[3],
                        }),
                    );
                }
            }
            b"Groups" => {
                let mut groups = value
                    .split(|byte| byte.is_ascii_whitespace())
                    .filter_map(|value| parse_ascii_u32(value).ok())
                    .map(Value::from);
                let values = groups.by_ref().take(max_groups).collect();
                truncated |= groups.next().is_some();
                data.insert("groups".into(), Value::Array(values));
            }
            b"CapInh" | b"CapPrm" | b"CapEff" | b"CapBnd" | b"CapAmb" => {
                let name = match key {
                    b"CapInh" => "cap_inheritable",
                    b"CapPrm" => "cap_permitted",
                    b"CapEff" => "cap_effective",
                    b"CapBnd" => "cap_bounding",
                    b"CapAmb" => "cap_ambient",
                    _ => unreachable!(),
                };
                data.insert(name.into(), text(value));
            }
            b"NoNewPrivs" => {
                data.insert("no_new_privs".into(), json!(value == b"1"));
            }
            b"Seccomp" => {
                data.insert(
                    "seccomp".into(),
                    parse_ascii_u32(value).map_or(Value::Null, Value::from),
                );
            }
            b"Seccomp_filters" => {
                data.insert(
                    "seccomp_filters".into(),
                    parse_ascii_u32(value).map_or(Value::Null, Value::from),
                );
            }
            b"Umask" => {
                data.insert("umask".into(), text(value));
            }
            _ => {}
        }
    }
    truncated
}

fn parse_mountinfo(line: &[u8], namespace: Option<Value>) -> Result<Value, ()> {
    let fields = line
        .split(|byte| *byte == b' ')
        .filter(|field| !field.is_empty())
        .collect::<Vec<_>>();
    let separator = fields.iter().position(|field| *field == b"-").ok_or(())?;

    if separator < 6 || fields.len().saturating_sub(separator) < 4 {
        return Err(());
    }

    let mount_id = parse_ascii_u32(fields[0]).map_err(|_| ())?;
    let parent_id = parse_ascii_u32(fields[1]).map_err(|_| ())?;
    let options = fields[5]
        .split(|byte| *byte == b',')
        .chain(fields[separator + 3].split(|byte| *byte == b','))
        .map(text)
        .collect::<Vec<_>>();

    Ok(json!({
        "mount_id":mount_id,
        "parent_id":parent_id,
        "device":text(fields[2]),
        "root":text(&procfs::unescape_mount(fields[3])),
        "target":text(&procfs::unescape_mount(fields[4])),
        "filesystem":text(fields[separator + 1]),
        "source":text(&procfs::unescape_mount(fields[separator + 2])),
        "options":options,
        "optional_fields":fields[6..separator].iter().map(|field| text(field)).collect::<Vec<_>>(),
        "read_only":fields[5].split(|byte| *byte == b',').any(|value| value == b"ro"),
        "namespace":namespace,
    }))
}

fn parse_ascii_u32(value: &[u8]) -> io::Result<u32> {
    if value.is_empty() || value.iter().any(|byte| !byte.is_ascii_digit()) {
        return Err(invalid_data());
    }

    value.iter().try_fold(0_u32, |current, byte| {
        current
            .checked_mul(10)
            .and_then(|number| number.checked_add(u32::from(byte - b'0')))
            .ok_or_else(invalid_data)
    })
}

fn parse_ascii_i64(value: &[u8]) -> io::Result<i64> {
    std::str::from_utf8(value)
        .map_err(|_| invalid_data())?
        .parse::<i64>()
        .map_err(|_| invalid_data())
}

fn parse_process_u32(value: &[u8]) -> io::Result<u32> {
    parse_ascii_u32(value.trim_ascii())
}

fn invalid_data() -> io::Error {
    malformed("malformed source")
}

fn malformed_source<W: Write>(
    sink: &mut RecordSink<'_, W>,
    capability: CapabilityId,
    path: &Path,
    coverage: &mut Coverage,
) -> Result<(), ProtocolError> {
    let error = malformed("source did not match its bounded parser");
    source_failure(sink, capability, path, &error, coverage)
}

fn source_read_failure<W: Write>(
    sink: &mut RecordSink<'_, W>,
    capability: CapabilityId,
    path: &Path,
    error: io::Error,
    mut coverage: Coverage,
) -> Result<CapabilityReport, ProtocolError> {
    let outcome = if coverage.observed == 0 {
        Outcome::Unavailable
    } else {
        Outcome::Partial
    };

    source_failure(sink, capability, path, &error, &mut coverage)?;

    Ok(CapabilityReport {
        outcome,
        coverage,
        limits_hit: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_stat_parser_preserves_parentheses_in_name() {
        let data = b"42 (worker ) name) S 7 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 99";
        let (pid, name, state, ppid) = parse_proc_stat(data).expect("parse stat");
        assert_eq!(
            (pid, name, state, ppid),
            (42, b"worker ) name".as_slice(), b"S".as_slice(), 7)
        );
    }

    fn process_detail_stat(pid: u32, start_ticks: u64, rss_pages: &str) -> Vec<u8> {
        format!(
            "{pid} (worker ) name) S 7 0 0 0 0 0 0 0 0 0 31 17 0 0 20 0 3 0 {start_ticks} 65536 {rss_pages}"
        )
        .into_bytes()
    }

    #[test]
    fn process_detail_parses_tick_counters_and_checked_memory_units() {
        let bytes = process_detail_stat(42, 99, "8");
        let stat = parse_process_detail_stat(&bytes).expect("parse process detail");
        assert_eq!(
            (stat.pid, stat.name, stat.state, stat.ppid),
            (42, b"worker ) name".as_slice(), b"S".as_slice(), 7),
        );
        assert_eq!(
            process_resources(&stat, 4096, 100).expect("resource units"),
            json!({
                "rss_bytes":32768,
                "virtual_size_bytes":65536,
                "threads":3,
                "cpu_user_ticks":31,
                "cpu_system_ticks":17,
                "clock_ticks_per_second":100,
            }),
        );
        assert!(parse_process_detail_stat(&process_detail_stat(42, 99, "-1")).is_err());
        assert!(parse_process_detail_stat(b"42 (gone) S 7").is_err());
        let bytes = process_detail_stat(42, 99, &u64::MAX.to_string());
        let stat = parse_process_detail_stat(&bytes).expect("parse large RSS");
        assert!(process_resources(&stat, 4096, 100).is_err());
    }

    #[test]
    fn process_detail_rejects_reused_pid_but_accepts_changed_counters() {
        assert!(
            process_stat_matches(42, 99, &process_detail_stat(42, 99, "12"))
                .expect("same process with changed RSS"),
        );
        assert!(
            !process_stat_matches(42, 99, &process_detail_stat(42, 100, "8")).expect("reused PID"),
        );
        assert!(
            !process_stat_matches(42, 99, &process_detail_stat(43, 99, "8"))
                .expect("different PID"),
        );
        assert!(process_stat_matches(42, 99, b"").is_err());
    }

    #[test]
    fn process_limits_preserve_unlimited_zero_and_unitless_priorities() {
        let (value, truncated) = parse_process_limits(
            b"Limit Soft Limit Hard Limit Units\n\
              Max cpu time unlimited unlimited seconds\n\
              Max open files 0 18446744073709551615 files\n\
              Max nice priority 0 0\n",
        )
        .expect("parse limits");
        assert!(!truncated);
        assert_eq!(
            value,
            json!([
                {"name":"Max cpu time", "soft":"unlimited", "hard":"unlimited", "units":"seconds"},
                {"name":"Max open files", "soft":0, "hard":u64::MAX, "units":"files"},
                {"name":"Max nice priority", "soft":0, "hard":0},
            ]),
        );
        for bytes in [
            b"Limit Soft Limit Hard Limit Units\n".as_slice(),
            b"wrong header\nMax open files 1 2 files\n",
            b"Limit Soft Limit Hard Limit Units\nMax open files -1 2 files\n",
            b"Limit Soft Limit Hard Limit Units\nMax open files 1 18446744073709551616 files\n",
            b"Limit Soft Limit Hard Limit Units\nMax open files 1 unknown files\n",
        ] {
            assert!(parse_process_limits(bytes).is_err(), "{bytes:?}");
        }
    }

    #[test]
    fn process_membership_budget_retains_only_complete_entries() {
        let first = json!([{
            "hierarchy_kind":"unified",
            "namespace_relative_path":"/visible:name",
        }]);
        let budget = serde_json::to_vec(&first)
            .expect("serialize expected membership")
            .len();
        let source = b"0::/visible:name\n2:cpu,cpuacct:/other\n";
        assert_eq!(
            process_cgroup_membership(source, budget).expect("bounded membership"),
            (first, true),
        );
        assert_eq!(
            process_cgroup_membership(source, budget - 1).expect("omit oversized entry"),
            (json!([]), true),
        );
        assert!(process_cgroup_membership(b"0::/visible:name\ninvalid\n", budget).is_err());
    }

    #[test]
    fn process_fdinfo_preserves_open_flags_and_epoll_targets() {
        let value = parse_process_fdinfo(
            b"pos: 7\nflags: 02000002\nmnt_id: 12\nino: 34\ntfd: 5 events: 19 data: 7\n",
        )
        .expect("valid fdinfo");
        assert_eq!(value["position"], 7);
        assert_eq!(value["flags"], "02000002");
        assert_eq!(value["mount_id"], 12);
        assert_eq!(value["inode"], 34);
        assert_eq!(value["epoll_targets"], json!([5]));
        assert!(parse_process_fdinfo(b"pos: nope\n").is_err());
    }

    #[test]
    fn process_io_rejects_missing_duplicate_negative_and_overflow_counters() {
        let bytes = b"rchar: 0\nwchar: 2\nsyscr: 3\nsyscw: 4\nread_bytes: 5\nwrite_bytes: 6\ncancelled_write_bytes: 18446744073709551615\n";
        assert_eq!(
            parse_process_io(bytes).expect("parse IO"),
            json!({
                "read_interface_bytes":0,
                "write_interface_bytes":2,
                "read_calls":3,
                "write_calls":4,
                "accounted_storage_read_bytes":5,
                "accounted_storage_write_bytes":6,
                "accounted_cancelled_storage_write_bytes":u64::MAX,
            }),
        );
        assert!(parse_process_io(b"rchar: 0\n").is_err());
        let valid = std::str::from_utf8(bytes).expect("ASCII IO fixture");
        for malformed in [
            format!("{valid}rchar: 1\n"),
            valid.replace("read_bytes: 5", "read_bytes: -1"),
            valid.replace("write_bytes: 6", "write_bytes: 18446744073709551616"),
        ] {
            assert!(
                parse_process_io(malformed.as_bytes()).is_err(),
                "{malformed:?}"
            );
        }
    }

    #[test]
    fn process_status_does_not_silently_drop_malformed_security_values() {
        let valid = b"Uid: 1 2 3 4\nGid: 5 6 7 8\nGroups: 5 9\nCapEff: 00000000000000ff\nNoNewPrivs: 1\nSeccomp: 2\nUmask: 0022\n";
        validate_process_status(valid).expect("valid process status");
        for suffix in [
            b"Uid: 1 invalid 3 4\n".as_slice(),
            b"Groups: 5 invalid\n",
            b"CapEff: not-hex\n",
            b"NoNewPrivs: 2\n",
            b"Seccomp: unknown\n",
            b"Umask: 0088\n",
        ] {
            let mut malformed = valid.to_vec();
            malformed.extend_from_slice(suffix);
            assert!(validate_process_status(&malformed).is_err(), "{suffix:?}");
        }
        assert!(validate_process_status(b"Name: worker\n").is_err());
    }

    #[test]
    fn process_detail_bounds_groups_without_losing_visible_credentials() {
        let status = format!(
            "Uid: 1 2 3 4\nGid: 5 6 7 8\nGroups: {}\n",
            "4294967295 ".repeat(4096),
        );
        validate_process_status(status.as_bytes()).expect("large but valid status");
        let mut data = Map::new();
        assert!(add_process_status_limited(
            &mut data,
            status.as_bytes(),
            PROCESS_DETAIL_VALUE_BYTES / 16,
        ));
        let value = Value::Object(data);
        assert!(json_bytes(&value).expect("encoded status length") <= PROCESS_DETAIL_VALUE_BYTES);
        assert_eq!(
            value["uids"],
            json!({"real":1, "effective":2, "saved":3, "filesystem":4}),
        );
        let groups = value["groups"].as_array().expect("bounded groups");
        assert!(!groups.is_empty());
        assert!(groups.len() < 4096);
        assert!(groups.iter().all(|group| group == &Value::from(u32::MAX)));
    }

    #[test]
    fn process_cmdline_only_drops_the_final_delimiter() {
        for (bytes, expected) in [
            (b"".as_slice(), json!([])),
            (b"\0", json!([""])),
            (b"command\0\0tail\0\0", json!(["command", "", "tail", ""])),
            (b"command\0\0tail", json!(["command", "", "tail"])),
        ] {
            assert_eq!(
                process_detail_cmdline(bytes).expect("decode process arguments"),
                (expected, false)
            );
        }
    }

    #[test]
    fn process_detail_bounds_encoded_arguments_and_binary_prefixes() {
        let bytes = vec![0xff; PROCESS_SOURCE_BYTES as usize];
        let (value, truncated) = process_detail_text(&bytes);
        assert!(truncated);
        assert!(json_bytes(&value).expect("encoded binary length") <= PROCESS_DETAIL_VALUE_BYTES);
        let raw = base64::engine::general_purpose::STANDARD
            .decode(value["base64"].as_str().expect("raw binary prefix"))
            .expect("decode binary prefix");
        assert!(!raw.is_empty());
        assert_eq!(raw, bytes[..raw.len()]);

        let bytes = b"x\0".repeat(PROCESS_SOURCE_BYTES as usize / 2);
        let (arguments, truncated) = process_detail_cmdline(&bytes).expect("bounded arguments");
        assert!(truncated);
        assert!(
            json_bytes(&arguments).expect("encoded argument length") <= PROCESS_DETAIL_VALUE_BYTES
        );
        let arguments = arguments.as_array().expect("argument array");
        assert!(!arguments.is_empty());
        assert!(arguments.len() < bytes.len() / 2);
        assert!(arguments.iter().all(|argument| argument == "x"));

        let mut limits = b"Limit Soft Limit Hard Limit Units\n".to_vec();
        limits.extend_from_slice(&b"Max open files 1 2 files\n".repeat(1024));
        let (value, truncated) = parse_process_limits(&limits).expect("bounded limits");
        assert!(truncated);
        assert!(json_bytes(&value).expect("encoded limits length") <= PROCESS_DETAIL_VALUE_BYTES);
        assert!(!value.as_array().expect("limit array").is_empty());
    }

    #[test]
    fn mountinfo_read_error_preserves_mounts_and_closes_the_stream() {
        use std::ffi::OsString;

        use crate::cli::{self, Action};
        use crate::protocol::execute_with;

        let args = ["vzik", "mount", "list"].map(OsString::from).to_vec();
        let Action::Execute(execution) = cli::parse(args).expect("parse mount list") else {
            panic!("mount list must execute");
        };
        let mut output = Vec::new();
        let completion = execute_with(&mut output, execution, None, |_, sink, context| {
            let row = b"36 29 0:32 / /mnt rw - tmpfs tmpfs rw\n";
            let directory = File::open("/proc/self").expect("open directory as the fault source");
            mount_list_from_reader(
                sink,
                context,
                10,
                Path::new("/proc/self/mountinfo"),
                BufReader::new(row.as_slice().chain(directory)),
                None,
            )
        })
        .expect("a source read failure must not abort the stream");
        assert_eq!(completion.exit_code(), 3);
        assert!(output.ends_with(b"\n"));
        let records = output
            .split_inclusive(|byte| *byte == b'\n')
            .map(|line| serde_json::from_slice::<Value>(line).expect("JSON record"))
            .collect::<Vec<_>>();
        let [start, begin, data, diagnostic, end, terminal] = records.as_slice() else {
            panic!("unexpected collection records: {records:?}");
        };
        assert_eq!(start["type"], "stream_start");
        assert_eq!(begin["type"], "capability_start");
        assert_eq!(data["data"]["target"], "/mnt");
        assert_eq!(diagnostic["diagnostic"]["code"], "io_error");
        assert_eq!(diagnostic["diagnostic"]["source"], "/proc/self/mountinfo");
        assert_eq!(end["type"], "capability_end");
        assert_eq!(end["outcome"], "partial");
        assert_eq!(end["coverage"]["observed"], 1);
        assert_eq!(end["coverage"]["skipped"], 1);
        assert_eq!(terminal["type"], "stream_end");
        assert_eq!(terminal["collection_outcome"], "degraded");
        assert_eq!(terminal["truncated"], false);
    }

    #[test]
    fn mountinfo_parser_decodes_kernel_escapes() {
        let value = parse_mountinfo(
            b"36 29 0:32 / /path\\040with\\040spaces rw,nosuid shared:7 - tmpfs tmpfs ro,size=1",
            None,
        )
        .expect("parse mountinfo");
        assert_eq!(value["target"], "/path with spaces");
        assert_eq!(value["read_only"], false);
    }

    #[test]
    fn regular_open_rejects_fifo_without_blocking() {
        use rustix::fs::{CWD, Mode, mkfifoat};
        let path = std::env::temp_dir().join(format!("vzik-fifo-{}", std::process::id()));
        let _ = fs::remove_file(&path);
        mkfifoat(CWD, &path, Mode::RUSR | Mode::WUSR).expect("create fifo");
        let error = open_regular(&path).expect_err("fifo must be rejected");
        fs::remove_file(&path).expect("remove fifo");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}
