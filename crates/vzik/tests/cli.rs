#![cfg(target_os = "linux")]

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::net::TcpListener;
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::Value;

fn vzik() -> Command {
    Command::new(env!("CARGO_BIN_EXE_vzik"))
}

fn json_lines(bytes: &[u8]) -> Vec<Value> {
    bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).expect("JSON line"))
        .collect()
}

#[test]
fn invalid_request_has_structured_process_error() {
    let output = vzik().arg("not-a-command").output().expect("run vzik");

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let diagnostics = json_lines(&output.stderr);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["schema"], "raskop/vzik-error");
    assert_eq!(diagnostics[0]["schema_version"], 5);
    assert_eq!(diagnostics[0]["code"], "cli_invalid");
    assert_eq!(diagnostics[0]["operation"], "parse_request");
    assert_eq!(diagnostics[0]["retryable"], false);
    assert_eq!(diagnostics[0]["details"]["kind"], "invalid_subcommand");
}

#[test]
fn bare_monitor_prints_help_without_collecting() {
    let output = vzik().arg("monitor").output().expect("run monitor help");

    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let help = String::from_utf8(output.stdout).expect("UTF-8 monitor help");
    assert!(help.contains("Usage: vzik monitor <COMMAND>"));
    assert!(help.contains("Commands:"));
    assert!(help.contains("files"));
}

#[test]
fn capture_help_uses_generated_option_layout() {
    let output = vzik()
        .args(["capture", "--help"])
        .output()
        .expect("run capture help");

    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("UTF-8 capture help");
    assert!(help.contains("Usage:"));
    assert!(help.contains("Options:"));
    assert!(help.contains("--output-dir <DIR>"));
    assert!(help.contains("Output options may appear before or after"));
}

#[test]
fn monitor_emits_versioned_stream_and_file_events() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let directory = std::env::temp_dir().join(format!("vzik-monitor-{nonce}"));
    fs::create_dir(&directory).expect("create monitor directory");

    let child = vzik()
        .args([
            "monitor",
            "files",
            directory.to_str().expect("UTF-8 temporary path"),
            "--duration",
            "1500ms",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn monitor");
    std::thread::sleep(std::time::Duration::from_millis(250));
    fs::write(directory.join("changed"), b"changed").expect("write monitored file");
    let output = child.wait_with_output().expect("wait for monitor");
    fs::remove_dir_all(&directory).expect("remove monitor directory");

    assert!(
        matches!(output.status.code(), Some(0 | 3)),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let records = json_lines(&output.stdout);
    assert!(records.iter().all(|record| {
        record["schema"] == "raskop/vzik-monitor" && record["schema_version"] == 2
    }));
    for (seq, record) in records.iter().enumerate() {
        assert_eq!(record["seq"], seq as u64, "{record}");
    }
    assert_eq!(records[0]["type"], "stream_start");
    assert_eq!(records[0]["classes"]["files"]["detection"], "exact");
    assert!(records.iter().any(|record| {
        record["type"] == "event"
            && record["class"] == "files"
            && record["event"] == "content_modified"
            && record["provider"] == records[0]["classes"]["files"]["provider"]
    }));
    assert_eq!(records.last().expect("stream end")["type"], "stream_end");
}

#[test]
fn monitor_process_and_socket_subcommands_exclude_other_backends() {
    for (selection, expected) in [("process", "process"), ("sockets", "sockets")] {
        let output = vzik()
            .args(["monitor", selection, "--duration", "100ms"])
            .output()
            .expect("run selected monitor");
        assert!(
            matches!(output.status.code(), Some(0 | 3)),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let records = json_lines(&output.stdout);
        let start = &records[0];
        assert_eq!(start["type"], "stream_start");
        assert!(start["classes"].get(expected).is_some());
        assert!(start["classes"].get("files").is_none());
        for record in &records {
            if record["type"] == "snapshot_state" {
                assert_eq!(record["class"], expected);
            }
        }
        if expected == "process" {
            let process_snapshot = records
                .iter()
                .find(|record| record["type"] == "snapshot_state" && record["class"] == "process")
                .expect("process snapshot");
            let process = process_snapshot["items"]
                .as_array()
                .and_then(|items| items.first())
                .expect("process snapshot item");
            assert!(process["executable"].is_string());
            assert!(process["argv"].is_array());
            assert!(process.get("environment").is_none());
        }
        let end = records.last().expect("stream end");
        assert_eq!(end["type"], "stream_end");
        assert!(end["classes"].get("files").is_none());
        assert!(end["classes"].get(expected).is_some());
        let excluded = if expected == "process" {
            "sockets"
        } else {
            "process"
        };
        assert!(end["classes"].get(excluded).is_none());
    }
}

#[test]
fn monitor_all_subcommand_includes_all_backends() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let directory = std::env::temp_dir().join(format!("vzik-monitor-all-{nonce}"));
    fs::create_dir(&directory).expect("create monitor directory");

    let output = vzik()
        .args([
            "monitor",
            "all",
            "--files",
            directory.to_str().expect("UTF-8 temporary path"),
            "--duration",
            "100ms",
        ])
        .output()
        .expect("run all monitor");
    fs::remove_dir_all(&directory).expect("remove monitor directory");

    assert!(
        matches!(output.status.code(), Some(0 | 3)),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let records = json_lines(&output.stdout);
    let start = &records[0];
    assert_eq!(start["type"], "stream_start");
    for class in ["process", "files", "sockets"] {
        assert!(start["classes"].get(class).is_some());
    }
    let end = records.last().expect("stream end");
    assert_eq!(end["type"], "stream_end");
    for class in ["process", "files", "sockets"] {
        assert!(end["classes"].get(class).is_some());
    }
}

#[test]
fn monitor_rejects_root_and_file_only_options_in_wrong_positions() {
    for arguments in [
        vec!["monitor", "--filter", "/tmp"],
        vec!["monitor", "--only", "process"],
        vec!["monitor", "process", "--glob", "*.log"],
        vec!["monitor", "sockets", "--files", "/tmp"],
        vec!["monitor", "all", "/tmp"],
        vec!["monitor", "files", "--files", "/tmp"],
    ] {
        let output = vzik()
            .args(arguments)
            .output()
            .expect("run invalid monitor");
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn network_socket_owners_include_open_fd_numbers() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind listener");
    let port = listener.local_addr().expect("listener address").port();
    let fd = listener.as_raw_fd() as u64;
    let pid = std::process::id() as u64;

    let output = vzik()
        .args(["network", "sockets", "--max-items", "32768"])
        .output()
        .expect("run socket inventory");
    assert!(
        matches!(output.status.code(), Some(0 | 3)),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let records = json_lines(&output.stdout);
    let socket = records
        .iter()
        .find(|record| {
            record["type"] == "data"
                && record["data_kind"] == "network_socket"
                && record["data"]["local_port"] == port
        })
        .expect("listener socket record");
    let owners = socket["data"]["processes"]
        .as_array()
        .expect("socket owners");
    assert!(
        owners.iter().any(|owner| {
            owner["pid"].as_u64() == Some(pid)
                && owner["fds"]
                    .as_array()
                    .is_some_and(|fds| fds.iter().any(|value| value.as_u64() == Some(fd)))
        }),
        "owners: {owners:?}"
    );
}

#[test]
fn network_listeners_require_listen_on_the_unix_socket() {
    use nix::sys::socket::{
        AddressFamily, Backlog, SockFlag, SockType, UnixAddr, bind, listen, socket,
    };

    let name = format!("vzik-listen-{}", std::process::id());
    let socket = socket(
        AddressFamily::Unix,
        SockType::Stream,
        SockFlag::SOCK_CLOEXEC,
        None,
    )
    .expect("create Unix stream socket");
    let addr = UnixAddr::new_abstract(name.as_bytes()).expect("abstract Unix socket address");
    bind(socket.as_raw_fd(), &addr).expect("bind Unix socket");
    let expected_path = format!("@{name}");

    let find_socket = |command| {
        let output = vzik()
            .args(["network", command, "--max-items", "32768"])
            .output()
            .expect("run network inventory");
        assert!(
            matches!(output.status.code(), Some(0 | 3)),
            "{:?}",
            output.stderr
        );
        json_lines(&output.stdout).into_iter().find(|record| {
            record["type"] == "data"
                && record["data"]["protocol"] == "unix"
                && record["data"]["path"] == expected_path
        })
    };

    let bound = find_socket("sockets").expect("bound socket");
    assert_eq!(bound["data"]["listening"], false);
    assert!(find_socket("listeners").is_none());

    listen(&socket, Backlog::new(1).expect("one pending connection")).expect("listen");
    let listening = find_socket("listeners").expect("listening socket");
    assert_eq!(listening["data"]["listening"], true);
    assert_eq!(listening["data"]["inode"], bound["data"]["inode"]);
}

#[test]
fn capability_discovery_separates_compact_index_from_detail() {
    let index = vzik().arg("capabilities").output().expect("run index");
    assert!(index.status.success());
    let index: Value = serde_json::from_slice(&index.stdout).expect("capability index JSON");

    assert_eq!(index["schema"], "raskop/vzik-capabilities");
    assert_eq!(index["schema_version"], 5);
    assert_eq!(index["protocol"]["schema"], "raskop/vzik-collection");
    assert_eq!(index["protocol"]["schema_version"], 5);
    assert_eq!(index["exit_status"]["degraded"], 3);
    assert!(index["capabilities"][0].get("request").is_none());

    let detail = vzik()
        .args(["capabilities", "porto.list"])
        .output()
        .expect("run detail");
    assert!(detail.status.success());
    let detail: Value = serde_json::from_slice(&detail.stdout).expect("capability detail JSON");

    assert_eq!(detail["capability"]["id"], "porto.list");
    assert!(detail["capability"]["request"].is_object());
    assert!(detail["capability"]["outcomes"].is_array());

    let unknown = vzik()
        .args(["capabilities", "porto.unknown"])
        .output()
        .expect("run unknown capability lookup");
    assert_eq!(unknown.status.code(), Some(2));
    let diagnostics = json_lines(&unknown.stderr);
    assert_eq!(diagnostics[0]["details"]["kind"], "unknown_capability");
    assert_eq!(diagnostics[0]["details"]["capability"], "porto.unknown");
}

#[test]
fn degraded_collection_status_agrees_with_terminal_and_summary() {
    let output = vzik()
        .args(["collect", "--max-records", "32"])
        .output()
        .expect("run bounded collection");

    assert_eq!(
        output.status.code(),
        Some(3),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let records = json_lines(&output.stdout);
    assert!(records.iter().all(|record| record["schema_version"] == 5));
    let terminal = records.last().expect("terminal record");
    assert_eq!(terminal["type"], "stream_end");
    assert_eq!(terminal["collection_outcome"], "degraded");
    assert_eq!(terminal["truncated"], true);
    assert!(terminal["not_started_capabilities"].is_array());

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let path = std::env::temp_dir().join(format!("vzik-protocol-v5-{nonce}.jsonl"));
    fs::write(&path, &output.stdout).expect("write captured stream");
    let summary = vzik()
        .arg("summarize")
        .arg(&path)
        .output()
        .expect("summarize degraded stream");
    fs::remove_file(&path).expect("remove captured stream");

    assert!(summary.status.success());
    let summary: Value = serde_json::from_slice(&summary.stdout).expect("summary JSON");
    assert_eq!(summary["schema"], "raskop/vzik-summary");
    assert_eq!(summary["schema_version"], 5);
    assert_eq!(summary["stream"]["collection_outcome"], "degraded");
    assert_eq!(summary["stream"]["truncated"], true);

    let capture_path = std::env::temp_dir().join(format!("vzik-capture-v5-{nonce}.jsonl"));
    let receipt_path = std::env::temp_dir().join(format!("vzik-capture-v5-{nonce}.receipt.json"));
    let stderr_path = std::env::temp_dir().join(format!("vzik-capture-v5-{nonce}.stderr.jsonl"));
    let captured = vzik()
        .args(["capture", "collect", "--max-records", "32", "--output"])
        .arg(&capture_path)
        .arg("--receipt")
        .arg(&receipt_path)
        .arg("--stderr")
        .arg(&stderr_path)
        .output()
        .expect("capture degraded stream");

    assert_eq!(
        captured.status.code(),
        Some(3),
        "stderr: {}",
        String::from_utf8_lossy(&captured.stderr)
    );
    let capture_result: Value =
        serde_json::from_slice(&captured.stdout).expect("capture result JSON");
    assert_eq!(capture_result["collection_outcome"], "degraded");
    assert_eq!(capture_result["artifact_status"], "sealed");
    let receipt: Value = serde_json::from_slice(&fs::read(&receipt_path).expect("read receipt"))
        .expect("receipt JSON");

    assert_eq!(receipt["schema_version"], 5);
    assert_eq!(receipt["capture"]["collection_outcome"], "degraded");
    assert_eq!(receipt["capture"]["stream_truncated"], true);

    fs::remove_file(capture_path).expect("remove capture");
    fs::remove_file(receipt_path).expect("remove receipt");
    fs::remove_file(stderr_path).expect("remove saved stderr");
}

#[test]
fn filesystem_entry_limit_drains_the_admitted_socket() {
    use std::os::unix::net::UnixListener;

    let scratch = CaptureScratch::new();
    let first = scratch.0.join("first");
    let second = scratch.0.join("second");
    let _first = UnixListener::bind(&first).expect("bind first socket");
    let _second = UnixListener::bind(&second).expect("bind second socket");

    let output = vzik()
        .args(["filesystem", "unix-sockets", "--max-entries", "2"])
        .arg(&scratch.0)
        .output()
        .expect("collect with entry limit");
    assert_eq!(output.status.code(), Some(3), "{:?}", output.stderr);

    let records = json_lines(&output.stdout);
    let selected = records
        .iter()
        .filter(|record| record["type"] == "data")
        .collect::<Vec<_>>();
    assert_eq!(selected.len(), 1);
    let path = selected[0]["data"]["path"].as_str();
    assert!(path == first.to_str() || path == second.to_str());
    let capability = records
        .iter()
        .find(|record| record["type"] == "capability_end")
        .expect("end capability");
    assert_eq!(capability["coverage"]["observed"], 1);
    assert_eq!(capability["coverage"]["truncated"], true);
    assert_eq!(capability["limits_hit"], serde_json::json!(["max_entries"]));
    let terminal = records.last().expect("end stream");
    assert_eq!(terminal["type"], "stream_end");
    assert_eq!(terminal["truncated"], true);

    let exact = vzik()
        .args(["filesystem", "unix-sockets", "--max-entries", "3"])
        .arg(&scratch.0)
        .output()
        .expect("collect at exact entry count");
    assert!(exact.status.success(), "{:?}", exact.stderr);
    let records = json_lines(&exact.stdout);
    assert_eq!(
        records
            .iter()
            .filter(|record| record["type"] == "data")
            .count(),
        2
    );
    assert_eq!(
        records.last().expect("end exact stream")["truncated"],
        false
    );
}

#[test]
fn sigterm_emits_abort_record_without_success_terminal() {
    let mut child = vzik()
        .args([
            "filesystem",
            "privilege-surfaces",
            "--max-items",
            "1000000",
            "--max-entries",
            "10000000",
            "--max-depth",
            "128",
            "--deadline-seconds",
            "600",
            "--",
            "/",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn vzik");

    let stderr = child.stderr.take().expect("stderr pipe");
    let stderr_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        BufReader::new(stderr)
            .read_to_end(&mut bytes)
            .expect("read stderr");
        bytes
    });

    let mut stdout = BufReader::new(child.stdout.take().expect("stdout pipe"));
    let mut first_line = String::new();
    stdout
        .read_line(&mut first_line)
        .expect("read stream start");
    let first: Value = serde_json::from_str(&first_line).expect("stream-start JSON");
    assert_eq!(first["type"], "stream_start");

    kill(Pid::from_raw(child.id() as i32), Signal::SIGTERM).expect("send SIGTERM");

    let mut remaining = Vec::new();
    stdout.read_to_end(&mut remaining).expect("read stdout");
    let status = child.wait().expect("wait for vzik");
    let stderr = stderr_reader.join().expect("join stderr reader");

    assert_eq!(status.code(), Some(128 + Signal::SIGTERM as i32));
    let mut stream = serde_json::from_str::<Value>(&first_line)
        .into_iter()
        .chain(json_lines(&remaining))
        .collect::<Vec<_>>();
    assert_eq!(
        stream.pop().expect("terminal record")["type"],
        "stream_abort"
    );
    assert!(!stream.iter().any(|record| record["type"] == "stream_end"));

    let diagnostics = json_lines(&stderr);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["code"], "collection_interrupted");
    assert_eq!(diagnostics[0]["operation"], "collect");
    assert_eq!(diagnostics[0]["retryable"], true);
    assert_eq!(diagnostics[0]["details"]["signal"], Signal::SIGTERM as i32);
}

#[test]
fn process_list_self_only_limit_reports_other_visible_processes_as_truncated() {
    let output = vzik()
        .args(["process", "list", "--max-items", "1"])
        .output()
        .expect("list only the collector");
    assert_eq!(
        output.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&output.stderr),
    );
    let records = json_lines(&output.stdout);
    let data: Vec<_> = records
        .iter()
        .filter(|record| record["type"] == "data")
        .collect();
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["data"]["is_self"], true);
    let end = &records[records.len() - 2];
    assert_eq!(end["type"], "capability_end");
    assert_eq!(end["outcome"], "partial");
    assert_eq!(end["coverage"]["truncated"], true);
    assert_eq!(end["limits_hit"], serde_json::json!(["max_items"]));
    let terminal = records.last().expect("stream end");
    assert_eq!(terminal["type"], "stream_end");
    assert_eq!(terminal["collection_outcome"], "degraded");
    assert_eq!(terminal["truncated"], true);

    let scratch = CaptureScratch::new();
    let path = scratch.0.join("process.jsonl");
    fs::write(&path, &output.stdout).expect("save process list");
    let summary = vzik()
        .arg("summarize")
        .arg(&path)
        .output()
        .expect("summarize process list");
    assert!(summary.status.success());
    let summary: Value = serde_json::from_slice(&summary.stdout).expect("summary JSON");
    assert_eq!(summary["stream"]["collection_outcome"], "degraded");
    assert_eq!(summary["stream"]["truncated"], true);
}

struct ProcessInspectChild {
    child: std::process::Child,
    stdout: BufReader<std::process::ChildStdout>,
}

impl Drop for ProcessInspectChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn process_inspect_child(skip: Option<&str>, pipe_copies: usize) -> ProcessInspectChild {
    let mut command = Command::new(std::env::current_exe().expect("test executable"));
    command
        .args(["--exact", "process_inspect_live_child", "--nocapture"])
        .env("VZIK_PROCESS_INSPECT_CHILD", "1")
        .env("VZIK_PROCESS_INSPECT_PIPE_COPIES", pipe_copies.to_string());
    if let Some(skip) = skip {
        command.args(["--skip", skip]);
    }
    spawn_inspect_child(command)
}

fn spawn_inspect_child(mut command: Command) -> ProcessInspectChild {
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = command.spawn().expect("spawn inspectable child");
    let stdout = BufReader::new(child.stdout.take().expect("child stdout"));
    let mut child = ProcessInspectChild { child, stdout };
    let mut line = String::new();
    loop {
        line.clear();
        assert!(
            child.stdout.read_line(&mut line).expect("read readiness") > 0,
            "child exited before becoming inspectable",
        );
        if line.trim() == "vzik-process-inspect-ready" {
            break;
        }
    }
    child
}

fn process_detail_record(records: &[Value]) -> &Value {
    let mut details = records
        .iter()
        .filter(|record| record["type"] == "data" && record["data_kind"] == "process_detail");
    let detail = details.next().expect("process detail record");
    assert!(details.next().is_none(), "{records:?}");
    &detail["data"]
}

#[test]
fn process_inspect_live_child() {
    if std::env::var_os("VZIK_PROCESS_INSPECT_CHILD").as_deref() == Some(std::ffi::OsStr::new("1"))
    {
        let pipe_copies: usize = std::env::var("VZIK_PROCESS_INSPECT_PIPE_COPIES")
            .expect("fixture pipe copy count")
            .parse()
            .expect("numeric pipe copy count");
        let pipe = (pipe_copies > 0).then(|| {
            let (reader, writer) = std::io::pipe().expect("create shared pipe");
            let copies: Vec<_> = (0..pipe_copies)
                .map(|_| reader.try_clone().expect("duplicate pipe reader"))
                .collect();
            (reader, writer, copies)
        });
        println!("vzik-process-inspect-ready");
        let mut byte = [0];
        std::io::stdin()
            .read_exact(&mut byte)
            .expect("release child");
        drop(pipe);
        return;
    }

    let child = process_inspect_child(None, 0);
    let pid = child.child.id();
    let root = std::path::PathBuf::from(format!("/proc/{pid}"));
    let status = fs::read_to_string(root.join("status")).expect("child status");
    let status_field = |key: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .expect("child status field")
            .trim()
    };
    let uid = status_field("Uid:")
        .split_whitespace()
        .next()
        .expect("real UID")
        .parse::<u32>()
        .expect("numeric UID");
    let threads = status_field("Threads:")
        .parse::<u64>()
        .expect("thread count");
    let stat = fs::read_to_string(root.join("stat")).expect("child stat");
    let stat_fields = stat
        .rsplit_once(") ")
        .expect("stat command terminator")
        .1
        .split_whitespace()
        .collect::<Vec<_>>();
    let user_ticks = stat_fields[11].parse::<u64>().expect("user ticks");
    let system_ticks = stat_fields[12].parse::<u64>().expect("system ticks");

    let output = vzik()
        .args(["process", "inspect"])
        .arg(pid.to_string())
        .output()
        .expect("inspect child");
    assert!(
        matches!(output.status.code(), Some(0 | 3)),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr),
    );
    let records = json_lines(&output.stdout);
    let detail = process_detail_record(&records);
    assert_eq!(detail["pid"], pid);
    assert_eq!(detail["ppid"], std::process::id());
    assert_eq!(detail["is_self"], false);
    assert_eq!(detail["scope"], "collector_visible");
    assert_eq!(detail["uids"]["real"], uid);
    assert_eq!(detail["cap_effective"], status_field("CapEff:"));
    assert_eq!(
        detail["seccomp"],
        status_field("Seccomp:")
            .parse::<u32>()
            .expect("seccomp mode"),
    );
    assert_eq!(detail["resources"]["threads"], threads);
    assert_eq!(
        detail["resources"]["clock_ticks_per_second"],
        rustix::param::clock_ticks_per_second(),
    );
    assert!(
        detail["resources"]["cpu_user_ticks"]
            .as_u64()
            .expect("user ticks")
            >= user_ticks
    );
    assert!(
        detail["resources"]["cpu_system_ticks"]
            .as_u64()
            .expect("system ticks")
            >= system_ticks,
    );
    let executable = std::env::current_exe().expect("test executable");
    assert_eq!(
        detail["cmdline"][0],
        executable.to_str().expect("UTF-8 test executable"),
    );
    assert_eq!(
        detail["exe"],
        fs::read_link(root.join("exe"))
            .expect("child executable link")
            .to_str()
            .expect("UTF-8 executable link"),
    );
    let limits = fs::read_to_string(root.join("limits")).expect("child limits");
    let open_files = limits
        .lines()
        .find(|line| line.starts_with("Max open files"))
        .expect("open-files limit")
        .split_whitespace()
        .collect::<Vec<_>>();
    let limit = detail["rlimits"]
        .as_array()
        .expect("rlimits")
        .iter()
        .find(|limit| limit["name"] == "Max open files")
        .expect("serialized open-files limit");
    for (field, raw) in [("soft", open_files[3]), ("hard", open_files[4])] {
        let expected = if raw == "unlimited" {
            Value::from("unlimited")
        } else {
            Value::from(raw.parse::<u64>().expect("numeric open-files limit"))
        };
        assert_eq!(limit[field], expected);
    }
    assert_eq!(limit["units"], "files");
    assert!(detail["session"]["session_id"].is_u64());
    assert_eq!(
        detail["ancestry"][0]["pid"],
        Value::from(std::process::id()),
    );
    assert!(detail["exec_metadata"]["file"]["inode"].is_u64());
    assert_eq!(detail["fds"]["coverage"]["truncated"], false,);
    assert!(detail["fds"]["summary"]["observed"].as_u64().unwrap_or(0) >= 2);
    assert!(
        detail["fds"]["entries"]
            .as_array()
            .expect("fd entries")
            .iter()
            .any(|entry| entry["fdinfo"].is_object()),
    );
    for source in ["stat", "status", "cmdline", "limits", "io", "fd", "fdinfo"] {
        assert_eq!(detail["sources"][source]["availability"], "available");
        assert_eq!(
            detail["sources"][source]["source"],
            root.join(source).to_str().expect("proc source path"),
        );
    }
    assert_eq!(
        detail["sources"]["exe_metadata"]["availability"],
        "available"
    );
    assert_eq!(records.last().expect("terminal")["type"], "stream_end");
}

#[test]
fn process_inspect_bounds_fd_relationships_without_losing_the_process() {
    for copies in [4, 128, 512] {
        let child = process_inspect_child(None, copies);
        let pid = child.child.id();
        let output = vzik()
            .args(["process", "inspect"])
            .arg(pid.to_string())
            .output()
            .expect("inspect process with shared pipe");
        assert!(
            matches!(output.status.code(), Some(0 | 3)),
            "{}",
            String::from_utf8_lossy(&output.stderr),
        );
        assert!(output.stdout.ends_with(b"\n"));
        let records = json_lines(&output.stdout);
        let detail = process_detail_record(&records);
        assert_eq!(detail["pid"], pid);
        assert!(detail["resources"].is_object());
        let fds = &detail["fds"];
        let entries = fds["entries"].as_array().expect("FD entries");
        assert!(!entries.is_empty());
        assert!(serde_json::to_vec(entries).expect("encoded entries").len() <= 48 << 10);
        assert!(
            fds["summary"]["by_kind"]["pipe"]
                .as_u64()
                .expect("pipe count")
                >= copies as u64
        );

        let end = &records[records.len() - 2];
        assert_eq!(end["type"], "capability_end");
        let terminal = records.last().expect("stream end");
        assert_eq!(terminal["type"], "stream_end");
        if copies < 512 {
            assert!(entries.iter().any(|entry| {
                entry["peer_fds"]
                    .as_array()
                    .is_some_and(|peers| peers.len() == copies + 2)
            }));
        }
        assert_eq!(fds["coverage"]["truncated"], copies > 4);
        if copies > 4 {
            assert_eq!(output.status.code(), Some(3));
            assert_eq!(end["outcome"], "partial");
            assert_eq!(end["coverage"]["truncated"], true);
            assert!(
                end["limits_hit"]
                    .as_array()
                    .expect("limits")
                    .iter()
                    .any(|limit| limit == "max_fd_inventory")
            );
            assert_eq!(terminal["collection_outcome"], "degraded");
            assert_eq!(terminal["truncated"], true);
        }
    }
}

#[test]
fn process_inspect_large_command_line_is_explicitly_partial_and_bounded() {
    for (length, limit) in [(32 << 10, "max_line_bytes"), (96 << 10, "max_source_bytes")] {
        let skip = "x".repeat(length);
        let child = process_inspect_child(Some(&skip), 0);
        let output = vzik()
            .args(["process", "inspect"])
            .arg(child.child.id().to_string())
            .output()
            .expect("inspect long command line");
        assert_eq!(
            output.status.code(),
            Some(3),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr),
        );
        assert!(
            output
                .stdout
                .split(|byte| *byte == b'\n')
                .all(|line| (line.len() as u64) < vzik::GlobalLimits::targeted().max_line_bytes),
        );
        let records = json_lines(&output.stdout);
        let detail = process_detail_record(&records);
        assert_eq!(detail["pid"], child.child.id());
        assert_eq!(
            detail["sources"]["cmdline"]["availability"],
            "limit_reached"
        );
        assert_eq!(detail["sources"]["stat"]["availability"], "available");
        assert_eq!(detail["security_context_complete"], false);
        if limit == "max_line_bytes" {
            let cmdline = detail["cmdline"].as_array().expect("bounded command line");
            assert!(!cmdline.is_empty());
            assert!(
                cmdline
                    .last()
                    .expect("last argument")
                    .as_str()
                    .expect("argument")
                    .len()
                    < skip.len(),
            );
        } else {
            assert!(detail.get("cmdline").is_none());
        }
        let capability = records
            .iter()
            .find(|record| record["type"] == "capability_end")
            .expect("capability end");
        assert_eq!(capability["outcome"], "partial");
        assert_eq!(capability["coverage"]["truncated"], true);
        assert!(
            capability["limits_hit"]
                .as_array()
                .expect("limits")
                .iter()
                .any(|value| value == limit),
        );
        assert!(records.iter().any(|record| {
            record["type"] == "diagnostic"
                && record["diagnostic"]["code"] == "limit_reached"
                && record["diagnostic"]["source"] == detail["sources"]["cmdline"]["source"]
        }));
        assert_eq!(
            records.last().expect("terminal")["collection_outcome"],
            "degraded"
        );
    }
}

#[test]
fn process_inspect_zombie_retains_stat_and_reports_independent_missing_sources() {
    use nix::sys::wait::{Id, WaitPidFlag, WaitStatus, waitid};

    let mut child = process_inspect_child(None, 0);
    let pid = child.child.id();
    std::io::Write::write_all(
        child.child.stdin.as_mut().expect("child control pipe"),
        &[1],
    )
    .expect("let child exit");
    assert!(matches!(
        waitid(
            Id::Pid(Pid::from_raw(pid as i32)),
            WaitPidFlag::WEXITED | WaitPidFlag::WNOWAIT,
        )
        .expect("wait without reaping"),
        WaitStatus::Exited(_, 0),
    ));

    let output = vzik()
        .args(["process", "inspect"])
        .arg(pid.to_string())
        .output()
        .expect("inspect zombie");
    assert_eq!(output.status.code(), Some(3));
    let records = json_lines(&output.stdout);
    let detail = process_detail_record(&records);
    assert_eq!(detail["pid"], pid);
    assert_eq!(detail["state"], "Z");
    assert_eq!(detail["resources"]["rss_bytes"], 0);
    assert_eq!(detail["sources"]["stat"]["availability"], "available");
    assert_eq!(detail["security_context_complete"], false);
    for source in ["exe", "cwd", "root"] {
        assert_eq!(detail["sources"][source]["availability"], "not_found");
        assert!(detail.get(source).is_none());
        assert!(records.iter().any(|record| {
            record["type"] == "diagnostic"
                && record["diagnostic"]["code"] == "not_found"
                && record["diagnostic"]["source"] == format!("/proc/{pid}/{source}")
                && record["diagnostic"]["source"] == detail["sources"][source]["source"]
        }));
    }
    let capability = records
        .iter()
        .find(|record| record["type"] == "capability_end")
        .expect("capability end");
    assert_eq!(capability["outcome"], "partial");
    assert!(
        capability["coverage"]["vanished"]
            .as_u64()
            .expect("vanished")
            >= 3
    );
    assert_eq!(
        records.last().expect("terminal")["collection_outcome"],
        "degraded"
    );
}

#[test]
fn process_list_and_inspect_keep_empty_arguments_between_and_after_nonempty_ones() {
    let mut command = Command::new("sh");
    command.args([
        "-c",
        "printf 'vzik-process-inspect-ready\\n'; read -r release",
        "vzik-argv-fixture",
        "",
        "tail",
        "",
    ]);
    let child = spawn_inspect_child(command);
    let pid = child.child.id();
    let inspect = vzik()
        .args(["process", "inspect"])
        .arg(pid.to_string())
        .output()
        .expect("inspect fixture command line");
    let list = vzik()
        .args(["process", "list", "--max-items", "32768"])
        .output()
        .expect("list fixture command line");

    for output in [inspect, list] {
        assert!(
            matches!(output.status.code(), Some(0 | 3)),
            "{}",
            String::from_utf8_lossy(&output.stderr),
        );
        let records = json_lines(&output.stdout);
        let process = records
            .iter()
            .find(|record| record["type"] == "data" && record["data"]["pid"] == pid)
            .expect("fixture process data");
        assert_eq!(
            &process["data"]["cmdline"].as_array().expect("cmdline")[3..],
            &["vzik-argv-fixture", "", "tail", ""].map(Value::from),
        );
        assert_eq!(records[records.len() - 2]["type"], "capability_end");
        assert_eq!(records.last().expect("stream end")["type"], "stream_end");
    }
}

#[test]
fn process_inspect_missing_pid_returns_a_valid_unavailable_stream() {
    let pid = i32::MAX;
    let output = vzik()
        .args(["process", "inspect"])
        .arg(pid.to_string())
        .output()
        .expect("inspect missing PID");
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stderr.is_empty());
    let records = json_lines(&output.stdout);
    assert!(!records.iter().any(|record| record["type"] == "data"));
    assert!(records.iter().any(|record| {
        record["type"] == "diagnostic"
            && record["diagnostic"]["code"] == "not_found"
            && record["diagnostic"]["source"] == format!("/proc/{pid}/stat")
    }));
    let capability = records
        .iter()
        .find(|record| record["type"] == "capability_end")
        .expect("capability end");
    assert_eq!(capability["capability"], "process.inspect");
    assert_eq!(capability["outcome"], "unavailable");
    assert_eq!(capability["coverage"]["observed"], 0);
    assert_eq!(capability["coverage"]["vanished"], 1);
    assert_eq!(
        records.last().expect("terminal")["collection_outcome"],
        "degraded"
    );

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let path = std::env::temp_dir().join(format!("vzik-missing-pid-{nonce}.jsonl"));
    fs::write(&path, &output.stdout).expect("write unavailable stream");
    let validation = vzik()
        .arg("validate")
        .arg(&path)
        .output()
        .expect("validate unavailable stream");
    fs::remove_file(&path).expect("remove unavailable stream");
    assert!(
        validation.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&validation.stderr),
    );
}

#[test]
fn file_read_round_trips_json_expanding_utf8_and_binary_chunks() {
    use base64::Engine as _;

    let scratch = CaptureScratch::new();
    let path = scratch.0.join("mixed");
    let mut expected = vec![0_u8; 24 << 10];
    expected.extend(std::iter::repeat_n(b'x', 72 << 10));
    expected.extend_from_slice(b"\xff\x01");
    fs::write(&path, &expected).expect("write mixed file");
    let output = vzik()
        .args(["file", "read"])
        .arg(path)
        .output()
        .expect("read mixed file");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(output.stdout.ends_with(b"\n"));
    assert!(
        output
            .stdout
            .split_inclusive(|byte| *byte == b'\n')
            .all(|line| line.len() as u64 <= vzik::GlobalLimits::targeted().max_line_bytes)
    );
    let records = json_lines(&output.stdout);
    let mut chunks = records
        .iter()
        .filter(|record| record["data_kind"] == "file_chunk")
        .map(|record| &record["data"])
        .peekable();
    let mut actual = Vec::new();
    let mut saw_eof = false;
    let mut encodings = std::collections::BTreeSet::new();
    while let Some(chunk) = chunks.next() {
        assert_eq!(chunk["offset"], actual.len());
        let content = chunk["content"].as_str().expect("chunk content");
        if chunk["eof"] == true {
            assert!(content.is_empty());
            assert_eq!(chunk["bytes"], 0);
            assert!(chunks.peek().is_none());
            saw_eof = true;
            break;
        }
        let start = actual.len();
        let encoding = chunk["encoding"].as_str().expect("encoding");
        match encoding {
            "utf-8" => actual.extend_from_slice(content.as_bytes()),
            "base64" => {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(content)
                    .expect("base64 chunk");
                actual.extend_from_slice(&bytes);
            }
            _ => panic!("unexpected encoding: {encoding}"),
        }
        assert_eq!(chunk["bytes"], actual.len() - start);
        encodings.insert(encoding);
    }
    assert_eq!(actual, expected);
    assert_eq!(encodings, ["base64", "utf-8"].into());
    assert!(saw_eof);
    let end = &records[records.len() - 2];
    assert_eq!(end["type"], "capability_end");
    assert_eq!(end["outcome"], "complete");
    let terminal = records.last().expect("stream end");
    assert_eq!(terminal["type"], "stream_end");
    assert_eq!(terminal["collection_outcome"], "complete");
    assert_eq!(terminal["truncated"], false);
}

#[test]
fn source_failure_at_record_budget_preserves_coverage_and_closes_the_stream() {
    use std::os::unix::net::UnixListener;

    let scratch = CaptureScratch::new();
    let root = scratch.0.join("tree");
    fs::create_dir_all(root.join("a/too-long-for-the-probe")).expect("nested directory");
    let sockets: Vec<_> = (0..14)
        .map(|index| UnixListener::bind(root.join(format!("s{index:02}"))).expect("bind socket"))
        .collect();

    // The root and sockets fit PATH_MAX; the nested entry does not, even as root.
    let probe = format!("{}tree", "./".repeat(2042));
    let bundle = scratch.0.join("bounded");
    let output = vzik()
        .current_dir(&scratch.0)
        .args([
            "capture",
            "filesystem",
            "unix-sockets",
            &probe,
            "--max-records",
            "32",
        ])
        .arg("--output-dir")
        .arg(&bundle)
        .output()
        .expect("capture bounded filesystem inventory");
    assert_eq!(output.status.code(), Some(3), "{:?}", output.stderr);
    assert!(output.stderr.is_empty());

    let receipt = verify_bundle(&bundle, &output.stdout, "degraded");
    let capability = &receipt["capture"]["capabilities"][0];
    assert_eq!(capability["outcome"], "partial");
    assert_eq!(capability["coverage"]["observed"], sockets.len() as u64);
    assert_eq!(capability["coverage"]["skipped"], 1);
    assert_eq!(capability["coverage"]["truncated"], true);
    assert_eq!(
        capability["limits_hit"],
        serde_json::json!(["max_output_bytes_or_records"])
    );
    assert_eq!(receipt["capture"]["stream_truncated"], true);
    assert_eq!(
        receipt["capture"]["diagnostics"]["by_code"]["limit_reached"],
        1
    );
}

struct CaptureScratch(std::path::PathBuf);

impl CaptureScratch {
    fn new() -> Self {
        use std::os::unix::fs::DirBuilderExt as _;

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("vzik-bundle-{}-{nonce}", std::process::id()));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .expect("private fixture");
        Self(path)
    }
}

impl Drop for CaptureScratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn filesystem_privilege_surfaces_preserve_the_actual_capability_xattr() {
    use base64::Engine as _;
    use rustix::fs::{XattrFlags, lgetxattr, lsetxattr};
    use rustix::io::Errno;
    use std::os::unix::fs::OpenOptionsExt as _;

    const VFS_CAP_REVISION_2: u32 = 0x0200_0000;
    const CAP_NET_BIND_SERVICE: u32 = 10;

    let scratch = CaptureScratch::new();
    let path = scratch.0.join("capability-only");
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .expect("create capability fixture");
    let attribute = "security.capability";
    let mut value = [0_u8; 20];
    value[..4].copy_from_slice(&VFS_CAP_REVISION_2.to_le_bytes());
    value[4..8].copy_from_slice(&(1_u32 << CAP_NET_BIND_SERVICE).to_le_bytes());
    match lsetxattr(&path, attribute, &value, XattrFlags::CREATE) {
        Ok(()) => {}
        Err(Errno::PERM | Errno::ACCESS | Errno::NOTSUP) => {
            eprintln!("security.capability unavailable on the fixture filesystem");
            return;
        }
        Err(error) => panic!("set fixture capability: {error}"),
    }
    let mut actual = [0; 64];
    let length = lgetxattr(&path, attribute, &mut actual).expect("read fixture capability");
    assert_ne!(length, 0);

    let output = vzik()
        .args(["filesystem", "privilege-surfaces"])
        .arg(&path)
        .output()
        .expect("collect capability-only file");
    assert!(output.status.success(), "{:?}", output.stderr);
    let records = json_lines(&output.stdout);
    let record = records
        .iter()
        .find(|record| record["type"] == "data")
        .expect("capability-only data");
    assert_eq!(
        record["data"]["reasons"],
        serde_json::json!(["file_capability"])
    );
    let encoded = record["data"]["file_capability_base64"]
        .as_str()
        .expect("base64 capability");
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("decode capability"),
        actual[..length]
    );
    assert_eq!(records.last().expect("end stream")["type"], "stream_end");
}

fn verify_bundle(directory: &std::path::Path, output: &[u8], outcome: &str) -> Value {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    use std::os::unix::fs::PermissionsExt as _;

    assert_eq!(
        fs::metadata(directory)
            .expect("directory metadata")
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    let summary: Value = serde_json::from_slice(output).expect("capture summary");
    assert_eq!(summary["artifact_status"], "sealed");
    assert_eq!(summary["collection_outcome"], outcome);
    let receipt: Value =
        serde_json::from_slice(&fs::read(directory.join("receipt.json")).expect("receipt"))
            .expect("receipt JSON");
    for (filename, section) in [("capture.jsonl", "capture"), ("stderr.jsonl", "stderr")] {
        let path = directory.join(filename);
        assert_eq!(
            fs::metadata(&path)
                .expect("file metadata")
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        let bytes = fs::read(&path).expect("artifact");
        assert_eq!(receipt[section]["bytes"], bytes.len() as u64);
        let mut expected_sha256 = String::with_capacity(64);
        for byte in Sha256::digest(&bytes) {
            write!(expected_sha256, "{byte:02x}").expect("write SHA-256");
        }
        assert_eq!(receipt[section]["sha256"], expected_sha256);
    }
    assert_eq!(
        fs::metadata(directory.join("receipt.json"))
            .expect("receipt metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let capture = fs::read(directory.join("capture.jsonl")).expect("capture");
    let records = json_lines(&capture);
    assert_eq!(
        records.last().expect("terminal")["collection_outcome"],
        outcome
    );
    let validated = vzik()
        .arg("validate")
        .arg(directory.join("capture.jsonl"))
        .output()
        .expect("validate");
    assert!(validated.status.success(), "{:?}", validated.stderr);
    let summarized = vzik()
        .arg("summarize")
        .arg(directory.join("capture.jsonl"))
        .output()
        .expect("summarize");
    assert!(summarized.status.success(), "{:?}", summarized.stderr);
    let summarized: Value = serde_json::from_slice(&summarized.stdout).expect("summary JSON");
    assert_eq!(summarized["stream"]["collection_outcome"], outcome);
    receipt
}

#[test]
fn capture_directory_seals_complete_evidence_and_keeps_literal_option_paths() {
    let scratch = CaptureScratch::new();
    fs::write(scratch.0.join("--output-dir"), b"owned evidence").expect("fixture file");
    let directory = scratch.0.join("evidence");
    let output = vzik()
        .current_dir(&scratch.0)
        .args(["capture", "--output-dir"])
        .arg(&directory)
        .args(["file", "stat", "--", "--output-dir"])
        .output()
        .expect("capture literal option path");
    assert_eq!(output.status.code(), Some(0), "{:?}", output.stderr);
    let receipt = verify_bundle(&directory, &output.stdout, "complete");
    assert_eq!(
        receipt["capture"]["started_capabilities"],
        serde_json::json!(["file.stat"])
    );
}

#[test]
fn capture_relative_file_destinations_report_the_sealed_paths() {
    let scratch = CaptureScratch::new();
    fs::write(scratch.0.join("input"), b"evidence").expect("fixture file");
    let output = vzik()
        .current_dir(&scratch.0)
        .args([
            "capture",
            "--output",
            "a",
            "--receipt",
            "r",
            "file",
            "stat",
            "input",
        ])
        .output()
        .expect("capture to relative files");
    assert_eq!(output.status.code(), Some(0), "{:?}", output.stderr);
    let summary: Value = serde_json::from_slice(&output.stdout).expect("capture summary");
    let canonical = fs::canonicalize(&scratch.0).expect("canonical directory");
    let receipt_path = canonical.join("r");
    let receipt: Value =
        serde_json::from_slice(&fs::read(&receipt_path).expect("read receipt")).expect("receipt");
    assert_eq!(
        summary["receipt"],
        receipt_path.to_str().expect("UTF-8 path")
    );
    for (section, filename) in [("capture", "a"), ("stderr", "a.stderr")] {
        assert_eq!(summary[section], receipt[section]["path"]);
        assert_eq!(
            summary[section],
            canonical.join(filename).to_str().expect("UTF-8 path")
        );
    }
}

#[test]
fn capture_directory_preserves_byte_paths_and_seals_degraded_evidence() {
    use base64::Engine as _;
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};

    let scratch = CaptureScratch::new();
    let directory = scratch
        .0
        .join(OsString::from_vec(b"evidence-\xff".to_vec()));
    let output = vzik()
        .args([
            "capture",
            "dbus",
            "list",
            "--socket",
            "/definitely/missing/vzik-bus",
            "--output-dir",
        ])
        .arg(&directory)
        .output()
        .expect("capture byte directory");
    assert_eq!(output.status.code(), Some(3), "{:?}", output.stderr);
    let receipt = verify_bundle(&directory, &output.stdout, "degraded");
    let path = &receipt["capture"]["path"];
    assert!(
        path["display"]
            .as_str()
            .expect("lossy display path")
            .contains("evidence-\u{fffd}")
    );
    let raw = path["base64"].as_str().expect("lossless byte path");
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(raw)
            .expect("base64 path"),
        fs::canonicalize(directory.join("capture.jsonl"))
            .expect("canonical artifact path")
            .as_os_str()
            .as_bytes()
    );
    assert_eq!(
        receipt["capture"]["capabilities"][0]["outcome"],
        "unavailable"
    );
}

#[test]
fn capture_artifact_write_failure_has_its_own_status_and_path() {
    use std::os::unix::process::CommandExt as _;

    let scratch = CaptureScratch::new();
    let input = scratch.0.join("input");
    fs::write(&input, vec![b'x'; 4096]).expect("fixture file");
    let bundle = scratch.0.join("too-small");
    let mut cmd = vzik();
    cmd.args(["capture", "file", "read"])
        .arg(&input)
        .arg("--output-dir")
        .arg(&bundle);
    // SAFETY: Both functions are async-signal-safe and modify only the child.
    unsafe {
        cmd.pre_exec(|| {
            if libc::signal(libc::SIGXFSZ, libc::SIG_IGN) == libc::SIG_ERR {
                return Err(std::io::Error::last_os_error());
            }
            let limit = libc::rlimit {
                rlim_cur: 1024,
                rlim_max: 1024,
            };
            if libc::setrlimit(libc::RLIMIT_FSIZE, &limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let output = cmd.output().expect("capture with file size limit");
    assert_eq!(output.status.code(), Some(4), "{:?}", output.stderr);
    assert!(output.stdout.is_empty());
    assert!(!bundle.join("receipt.json").exists());
    let diagnostic = &json_lines(&output.stderr)[0];
    assert_eq!(diagnostic["code"], "capture_io_failed");
    assert_eq!(diagnostic["details"]["io_operation"], "write capture");
    let capture = fs::canonicalize(bundle.join("capture.jsonl")).expect("partial capture");
    assert_eq!(
        diagnostic["details"]["path"],
        capture.to_str().expect("UTF-8 path")
    );
    let saved = fs::read(bundle.join("stderr.jsonl")).expect("saved diagnostic");
    let diagnostic = &json_lines(&saved)[0];
    assert_eq!(diagnostic["code"], "capture_io_failed");
    assert_eq!(
        diagnostic["details"]["path"],
        capture.to_str().expect("UTF-8 path")
    );
}

#[test]
fn real_stdout_write_failure_remains_status_five_and_preserves_sealed_capture() {
    let scratch = CaptureScratch::new();
    let input = scratch.0.join("input");
    fs::write(&input, b"data").expect("fixture file");
    let bundle = scratch.0.join("sealed");

    for capture in [false, true] {
        let mut cmd = vzik();
        if capture {
            cmd.arg("capture").arg("--output-dir").arg(&bundle);
        }
        let full = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .expect("open failing stdout");
        let output = cmd
            .args(["file", "stat"])
            .arg(&input)
            .stdout(Stdio::from(full))
            .output()
            .expect("run with failing stdout");
        assert_eq!(output.status.code(), Some(5), "{:?}", output.stderr);
        assert_eq!(json_lines(&output.stderr)[0]["code"], "stdout_write_failed");
    }

    assert!(bundle.join("receipt.json").is_file());
    let validated = vzik()
        .arg("validate")
        .arg(bundle.join("capture.jsonl"))
        .output()
        .expect("validate sealed capture");
    assert!(validated.status.success(), "{:?}", validated.stderr);
}

#[test]
fn capture_directory_refuses_existing_directories_files_and_symlinks() {
    use std::os::unix::fs::symlink;

    let scratch = CaptureScratch::new();
    let existing = scratch.0.join("existing");
    fs::create_dir(&existing).expect("existing directory");
    fs::write(existing.join("marker"), b"keep").expect("marker");
    let file = scratch.0.join("file");
    fs::write(&file, b"keep file").expect("existing file");
    let link = scratch.0.join("link");
    symlink(&existing, &link).expect("symlink");
    let dangling = scratch.0.join("dangling");
    symlink(scratch.0.join("absent"), &dangling).expect("dangling symlink");
    for path in [&existing, &file, &link, &dangling] {
        let output = vzik()
            .args(["capture", "overview", "--output-dir"])
            .arg(path)
            .output()
            .expect("existing destination");
        assert_eq!(output.status.code(), Some(4), "{:?}", output.stderr);
        assert!(output.stdout.is_empty());
        assert_eq!(json_lines(&output.stderr)[0]["code"], "capture_path_exists");
    }
    assert_eq!(fs::read(existing.join("marker")).expect("marker"), b"keep");
    assert_eq!(fs::read(&file).expect("existing file"), b"keep file");
    assert_eq!(fs::read_dir(&existing).expect("directory").count(), 1);
    assert!(!scratch.0.join("absent").exists());
}

#[test]
fn capture_directory_rejects_invalid_requests_before_creating_artifacts() {
    let scratch = CaptureScratch::new();
    let directory = scratch.0.join("must-not-exist");
    for flag in ["--output", "--receipt", "--stderr"] {
        let output = vzik()
            .args(["capture", "overview", "--output-dir"])
            .arg(&directory)
            .arg(flag)
            .arg(scratch.0.join("unused"))
            .output()
            .expect("conflicting destination");
        assert_eq!(output.status.code(), Some(2), "{:?}", output.stderr);
        assert!(!directory.exists());
        assert!(!scratch.0.join("unused").exists());
    }
    for args in [&["capabilities"][..], &["process", "inspect", "0"][..]] {
        let output = vzik()
            .args(["capture", "--output-dir"])
            .arg(&directory)
            .args(args)
            .output()
            .expect("invalid nested command");
        assert_eq!(output.status.code(), Some(2), "{:?}", output.stderr);
        assert!(!directory.exists());
    }
    let output = vzik()
        .args(["capture", "overview", "--output-dir"])
        .arg(scratch.0.join("missing-parent/evidence"))
        .output()
        .expect("missing parent");
    assert_eq!(output.status.code(), Some(4), "{:?}", output.stderr);
    assert!(!scratch.0.join("missing-parent").exists());
}
