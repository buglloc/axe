#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "axe-linux-diagnostics-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create scratch directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(scratch: &Scratch, applet: &str, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", scratch.path())
        .env("PATH", "/nonexistent")
        .env("AXE_STORE_DIR", scratch.path().join("store"))
        .env("AXE_STORE_URL", "http://127.0.0.1:9")
        .env("AXE_STORE_ADDRESSES", "127.0.0.1")
        .args(["--applet", applet, "--"])
        .args(args)
        .output()
        .expect("run AXE applet")
}

#[cfg(target_arch = "x86_64")]
fn write_wtmp<const N: usize>(path: &Path, entries: [(i16, &[u8], &[u8], i32); N]) {
    // The x86-64 Linux wtmp format uses 384-byte records and 32-bit timestamps.
    let mut records = [[0_u8; 384]; N];
    for (record, (kind, tty, user, timestamp)) in records.iter_mut().zip(entries) {
        record[..2].copy_from_slice(&kind.to_ne_bytes());
        record[8..8 + tty.len()].copy_from_slice(tty);
        record[44..44 + user.len()].copy_from_slice(user);
        record[340..344].copy_from_slice(&timestamp.to_ne_bytes());
    }
    fs::write(path, records.as_flattened()).expect("write wtmp records");
}

#[cfg(target_arch = "x86_64")]
#[test]
fn last_reads_wtmp_in_reverse_order_and_pairs_logout_with_login() {
    let scratch = Scratch::new("last-wtmp");
    let wtmp = scratch.path().join("wtmp");
    write_wtmp(
        &wtmp,
        [
            (7, b"pts/1", b"alice", 1_700_000_000),
            (8, b"pts/1", b"", 1_700_000_120),
            (7, b"pts/2", b"bob", 1_700_000_180),
        ],
    );

    let output = run(
        &scratch,
        "last",
        &["-f", wtmp.to_str().expect("UTF-8 path")],
    );
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).expect("last output is UTF-8");
    let mut lines = stdout.lines();
    let latest = lines.next().expect("newest login");
    let previous = lines.next().expect("previous login");
    assert!(latest.starts_with("bob      pts/2"), "{stdout}");
    assert!(latest.ends_with("    gone - no logout"), "{stdout}");
    assert!(previous.starts_with("alice    pts/1"), "{stdout}");
    assert!(previous.ends_with("  (00:02)"), "{stdout}");
}

#[cfg(target_arch = "x86_64")]
#[test]
fn last_pairs_only_in_range_events_before_filtering_users() {
    let scratch = Scratch::new("last-reuse");
    let wtmp = scratch.path().join("wtmp");
    write_wtmp(
        &wtmp,
        [
            (7, b"pts/1", b"alice", 1_700_000_000),
            (7, b"pts/1", b"bob", 1_700_000_060),
            (8, b"pts/1", b"", 1_700_000_180),
            (8, b"pts/1", b"", 1_700_000_360),
        ],
    );
    let last = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_axe"))
            .env_clear()
            .env("HOME", scratch.path())
            .env("AXE_STORE_MODE", "off")
            .env("TZ", "UTC")
            .args(["last", "-R", "-f"])
            .arg(&wtmp)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(
        last(&["--time-format=notime", "alice"]),
        "alice    pts/1           (00:01)\n"
    );
    assert_eq!(
        last(&["--time-format=notime", "bob"]),
        "bob      pts/1           (00:02)\n"
    );
    assert_eq!(
        last(&["--until", "2023-11-14 22:14:20"]),
        "bob      pts/1        Tue Nov 14 22:14    gone - no logout\n\
         alice    pts/1        Tue Nov 14 22:13 - 22:14  (00:01)\n\
         \nwtmp begins Tue Nov 14 22:13:20 2023\n"
    );
}

#[cfg(target_arch = "x86_64")]
#[test]
fn last_stops_terminal_matching_at_shutdown_and_reboot() {
    let scratch = Scratch::new("last-boot");
    let wtmp = scratch.path().join("wtmp");
    write_wtmp(
        &wtmp,
        [
            (2, b"~", b"reboot", 1_700_000_000),
            (7, b"pts/1", b"alice", 1_700_000_060),
            (1, b"~", b"shutdown", 1_700_000_180),
            (2, b"~", b"reboot", 1_700_000_240),
            (7, b"pts/1", b"bob", 1_700_000_360),
            (2, b"~", b"reboot", 1_700_000_600),
            (8, b"pts/1", b"", 1_700_000_660),
        ],
    );
    let output = run(&scratch, "last", &["-xR", "-f", wtmp.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines();
    for ending in [
        "still running",
        "- crash  (00:04)",
        "still running",
        "  (00:01)",
        "- down   (00:02)",
        "  (00:03)",
    ] {
        assert!(lines.next().unwrap().ends_with(ending), "{stdout}");
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn last_checks_boot_and_account_before_accepting_display_sessions() {
    let scratch = Scratch::new("last-active");
    let wtmp = scratch.path().join("wtmp");
    write_wtmp(
        &wtmp,
        [
            (7, b":0", b"root", 1),
            (7, b":1", b"root", i32::MAX - 2),
            (7, b":2", b"no-such-axe-account", i32::MAX - 1),
            (7, b"../etc/passwd", b"root", i32::MAX),
        ],
    );
    let output = run(&scratch, "last", &["-R", "-f", wtmp.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines();
    for ending in [
        "gone - no logout",
        "gone - no logout",
        "still logged in",
        "gone - no logout",
    ] {
        assert!(lines.next().unwrap().ends_with(ending), "{stdout}");
    }
}

#[cfg(target_arch = "x86_64")]
#[test]
fn last_distinguishes_the_two_local_hours_at_the_end_of_dst() {
    let scratch = Scratch::new("last-dst");
    let wtmp = scratch.path().join("wtmp");
    write_wtmp(
        &wtmp,
        [
            (7, b"pts/1", b"alice", 1_730_611_800),
            (8, b"pts/1", b"", 1_730_615_400),
        ],
    );

    let last = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_axe"))
            .env_clear()
            .env("HOME", scratch.path())
            .env("AXE_STORE_MODE", "off")
            .env("PATH", "/nonexistent")
            .env("TZ", "EST5EDT,M3.2.0,M11.1.0")
            .args(["last", "-f"])
            .arg(&wtmp)
            .args(args)
            .output()
            .unwrap()
    };
    let output = last(&["--time-format=iso", "--since", "2024-11-03T01:30:00-04:00"]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("2024-11-03T01:30:00-04:00 - 2024-11-03T01:30:00-05:00  (01:00)"),
        "{text}"
    );
    let later = last(&["--since", "2024-11-03T01:30:00-05:00"]);
    assert!(later.status.success(), "{later:?}");
    assert!(!String::from_utf8_lossy(&later.stdout).contains("alice"));
}

#[test]
fn last_rejects_an_unknown_time_format() {
    let scratch = Scratch::new("last-format");
    let bad_format = run(&scratch, "last", &["--time-format=invalid"]);
    assert!(!bad_format.status.success());
    assert!(bad_format.stderr.starts_with(b"last: unknown time format"));
}

#[test]
fn explicit_applet_help_names_the_command_not_the_launcher() {
    let scratch = Scratch::new("applet-help");
    for applet in ["dmesg", "hexdump", "last", "mountpoint"] {
        let output = run(&scratch, applet, &["--help"]);
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains(&format!("Usage: {applet} ")), "{text}");
    }
}

#[test]
fn lsusb_rejects_malformed_hex_filters_before_enumerating_devices() {
    let scratch = Scratch::new("lsusb-filter");
    for selector in ["not-an-id", "1d6b:xyz", "10000:2", "1d6b:2:3"] {
        let output = run(&scratch, "lsusb", &["-d", selector]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!("lsusb: invalid USB ID selector '{selector}'")),
            "{stderr}"
        );
    }
}

#[test]
fn namei_reports_symlink_and_nosym_link_modes() {
    let scratch = Scratch::new("namei");
    let target = scratch.path().join("target");
    let link = scratch.path().join("link");
    fs::create_dir(&target).expect("create target");
    fs::write(target.join("file"), b"data").expect("write target file");
    std::os::unix::fs::symlink("target", &link).expect("create symlink");

    let followed = run(
        &scratch,
        "namei",
        &["-m", &format!("{}/file", link.display())],
    );
    assert!(followed.status.success());
    let followed = String::from_utf8(followed.stdout).expect("namei output is UTF-8");
    assert!(followed.contains("link -> target"));
    assert!(followed.contains("file"));

    let not_followed = run(
        &scratch,
        "namei",
        &["-n", &format!("{}/file", link.display())],
    );
    assert!(not_followed.status.success());
    let not_followed = String::from_utf8(not_followed.stdout).expect("namei output is UTF-8");
    assert!(not_followed.contains("link -> target"));
    assert!(not_followed.lines().any(|line| line.ends_with(" file")));
    let followed_target_lines = followed
        .lines()
        .filter(|line| line.trim_end().ends_with("target"))
        .count();
    let not_followed_target_lines = not_followed
        .lines()
        .filter(|line| line.trim_end().ends_with("target"))
        .count();
    assert_eq!(followed_target_lines, not_followed_target_lines + 1);
}

#[test]
fn fuser_silent_no_match_has_status_one() {
    let scratch = Scratch::new("fuser");
    let path = scratch.path().join("unused");
    fs::write(&path, b"data").expect("write unused file");

    let output = run(
        &scratch,
        "fuser",
        &["-s", path.to_str().expect("UTF-8 path")],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

#[test]
fn fuser_inode_matching_finds_hard_links_and_preserves_mount_matching() {
    let scratch = Scratch::new("fuser-inode");
    let original = scratch.path().join("open");
    let alias = scratch.path().join("hard-link");
    let _open = fs::File::create(&original).expect("open original");
    fs::hard_link(&original, &alias).expect("create hard link");

    let pid = std::process::id().to_string();
    for (flag, path) in [("-I", alias.as_path()), ("-Im", scratch.path())] {
        let output = run(
            &scratch,
            "fuser",
            &[flag, path.to_str().expect("UTF-8 path")],
        );
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(&format!("{}:", path.display())));
        assert!(!output.stdout.ends_with(b"\n"));
        let pids = String::from_utf8(output.stdout).expect("fuser PIDs are ASCII");
        assert!(
            pids.split_whitespace().any(|entry| entry == pid.as_str()),
            "{pids}"
        );
    }
}

#[test]
fn fuser_inode_matching_ignores_equal_inodes_on_other_devices() {
    use std::os::unix::fs::MetadataExt;

    let open = fs::File::open("/proc").expect("open procfs root");
    let proc = open.metadata().expect("stat procfs root");
    let dev = fs::metadata("/dev").expect("stat /dev root");
    if proc.dev() == dev.dev() || proc.ino() != dev.ino() {
        // The mount layout may not supply this collision; the matcher unit test does.
        return;
    }

    let scratch = Scratch::new("fuser-inode-collision");
    let pid = std::process::id().to_string();
    for (path, expected) in [("/proc", true), ("/dev", false)] {
        let output = run(&scratch, "fuser", &["-I", path]);
        let pids = String::from_utf8(output.stdout).expect("fuser PIDs are ASCII");
        assert_eq!(
            pids.split_whitespace().any(|entry| entry == pid.as_str()),
            expected,
            "{path}: {pids}"
        );
    }
}

#[test]
fn lslocks_json_has_typed_root() {
    let scratch = Scratch::new("lslocks");
    let output = run(&scratch, "lslocks", &["-J", "-n", "-o", "PID,TYPE,MODE"]);
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("lslocks JSON");
    assert!(json["locks"].is_array());
}

#[test]
fn pstree_can_render_pid_tree_without_path_lookup() {
    let scratch = Scratch::new("pstree");
    let output = run(&scratch, "pstree", &["-A", "-p", "-T", "1"]);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).expect("pstree output is UTF-8");
    assert!(text.contains("(1)"));
}

#[test]
fn lsblk_lists_supported_columns_without_store_or_path() {
    let scratch = Scratch::new("lsblk");
    let output = run(&scratch, "lsblk", &["-H"]);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).expect("lsblk output is UTF-8");
    assert!(
        text.lines()
            .any(|line| line.trim_start().starts_with("NAME "))
    );
}

#[test]
fn fuser_verbose_escapes_process_names() {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::CommandExt;

    let scratch = Scratch::new("fuser-names");
    let link = scratch
        .path()
        .join(std::ffi::OsStr::from_bytes(b"bad\xff\xfe"));
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_axe"), &link).expect("link AXE");
    let mut sleeper = Command::new(&link)
        .arg0("sleep")
        .arg("60")
        .current_dir(scratch.path())
        .spawn()
        .expect("spawn named sleeper");
    let pid = sleeper.id().to_string();

    let output = run(
        &scratch,
        "fuser",
        &["-v", scratch.path().to_str().expect("UTF-8 path")],
    );
    let _ = sleeper.kill();
    let _ = sleeper.wait();

    assert!(output.status.success());
    let rows = String::from_utf8(output.stderr).expect("escaped fuser rows are ASCII");
    assert!(
        rows.lines()
            .any(|row| row.contains(&pid) && row.ends_with(r"bad\377\376")),
        "{rows}"
    );
}
