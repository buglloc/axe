#![cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]

use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const RECORD_SIZE: usize = if cfg!(target_arch = "x86_64") {
    384
} else {
    400
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "axe-login-records-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn record(user: &[u8], tty: &[u8], seconds: i64) -> [u8; RECORD_SIZE] {
    let mut bytes = [0; RECORD_SIZE];
    bytes[..2].copy_from_slice(&7_i16.to_ne_bytes()); // USER_PROCESS
    bytes[4..8].copy_from_slice(&4321_i32.to_ne_bytes());
    bytes[8..8 + tty.len()].copy_from_slice(tty);
    bytes[44..44 + user.len()].copy_from_slice(user);
    if cfg!(target_arch = "x86_64") {
        bytes[340..344].copy_from_slice(&i32::try_from(seconds).unwrap().to_ne_bytes());
    } else {
        bytes[344..352].copy_from_slice(&seconds.to_ne_bytes());
    }
    bytes
}

fn run(applet: &str, path: &Path) -> String {
    let exe =
        std::env::var_os("AXE_TEST_BINARY").unwrap_or_else(|| env!("CARGO_BIN_EXE_axe").into());
    let output = Command::new(exe)
        .args(["--applet", applet, "--"])
        .arg(path)
        .env_clear()
        .env("AXE_STORE_MODE", "off")
        .env("HOME", "/nonexistent")
        .env("PATH", "/nonexistent")
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{applet}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn who_and_users_read_complete_native_login_records() {
    let scratch = Scratch::new();
    let path = scratch.0.join("utmp");
    let mut fixture = record(b"zeta", b"pts/5", 1_700_000_000).to_vec();
    let (seconds, day, time) = if cfg!(target_arch = "aarch64") {
        (10_000_000_000, "20", "17:46")
    } else {
        (1_700_000_120, "14", "22:15")
    };
    fixture.extend_from_slice(&record(b"alpha", b"tty8", seconds));
    fixture.extend_from_slice(&record(b"torn", b"pts/9", 1_700_000_240)[..80]);
    fs::write(&path, fixture).unwrap();

    assert_eq!(run("users", &path), "alpha zeta\n");
    let who = run("who", &path);
    let rows: Vec<_> = who
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .collect();
    assert_eq!(
        rows,
        [
            ["zeta", "pts/5", "Nov", "14", "22:13"],
            ["alpha", "tty8", "Nov", day, time],
        ]
    );
}

#[cfg(target_arch = "aarch64")]
#[test]
fn unrepresentable_login_time_does_not_hide_the_session() {
    let scratch = Scratch::new();
    let path = scratch.0.join("utmp");
    fs::write(&path, record(b"alpha", b"tty8", i64::MAX)).unwrap();

    let who = run("who", &path);
    assert_eq!(
        who.split_whitespace().collect::<Vec<_>>(),
        ["alpha", "tty8", "Jan", "1", "00:00"]
    );
}
