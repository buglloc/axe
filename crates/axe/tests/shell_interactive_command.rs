#![cfg(target_os = "linux")]

use std::fs::{self, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::fd::AsRawFd as _;
use std::os::unix::{fs::OpenOptionsExt as _, process::CommandExt as _};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use nix::fcntl::OFlag;
use nix::pty::{PtyMaster, grantpt, posix_openpt, ptsname_r, unlockpt};
use nix::sys::stat::Mode;
use nix::sys::termios::{LocalFlags, SetArg, tcgetattr, tcsetattr};
use nix::unistd::{mkfifo, tcgetpgrp};

#[test]
fn interactive_command_hands_the_terminal_to_an_external_process_and_takes_it_back() {
    let (status, transcript) = run_at_terminal(
        "foreground",
        &[],
        r#"
        printf 'before\n'
        /bin/sh -c 'IFS= read -r line && [ "$line" = child ]' || exit
        tty || exit
        IFS= read -r line || exit
        printf 'after=%s\n' "$line"
        "#,
        b"child\nshell\n",
    );
    assert!(status.success(), "{status}: {transcript:?}");
    let mut lines = transcript.lines();
    assert!(
        matches!(
            (lines.next(), lines.next(), lines.next(), lines.next()),
            (Some("before"), Some(tty), Some("after=shell"), None) if tty.starts_with("/dev/pts/")
        ),
        "{transcript:?}"
    );
}

#[test]
fn refusing_to_suspend_an_interactive_login_shell_returns_one() {
    let (status, transcript) = run_at_terminal(
        "login-suspend",
        &["-l"],
        r#"suspend; rc=$?; printf 'suspend=%s\n' "$rc"; exit "$rc""#,
        b"",
    );
    assert_eq!(status.code(), Some(1), "{transcript:?}");
    assert!(transcript.lines().any(|line| line == "suspend=1"));
}

#[test]
fn background_terminal_reader_keeps_its_input_without_taking_the_prompt() {
    let mut terminal = Terminal::start("foreground-background-reader", &[], None);
    let gate_path = terminal.scratch.0.join("gate");
    mkfifo(&gate_path, Mode::S_IRUSR | Mode::S_IWUSR).expect("create reader gate");
    let mut gate = OpenOptions::new()
        .read(true)
        .write(true)
        .open(gate_path)
        .expect("open private reader gate");

    terminal.expect_prompt();
    terminal.send(b"exec 3<&0\r");
    terminal.expect_prompt();
    let shell_group = terminal.foreground_group();
    assert_eq!(shell_group.try_into(), Ok(terminal.child.0.id()));

    for redirect in ["", " <&3"] {
        terminal.send(
            format!(
                "/bin/sh -c 'IFS= read -r gate < gate && IFS= read -r line && [ \"$line\" = payload ]'{redirect} &\r"
            )
            .as_bytes(),
        );
        terminal.expect_prompt();
        assert_eq!(terminal.foreground_group(), shell_group);

        terminal.send(b"fg; printf '\\nfg=%s\\n' \"$?\"\r");
        terminal.expect(b"/bin/sh -c ");
        assert_ne!(terminal.foreground_group(), shell_group);
        gate.write_all(b"go\n").expect("release background reader");
        terminal.send(b"payload\r");
        terminal.expect(b"\r\nfg=");
        let status_start = terminal.cursor;
        terminal.expect(b"\r\n");
        assert_eq!(
            &terminal.transcript[status_start..terminal.cursor],
            b"0\r\n",
            "fg with redirect {redirect:?}"
        );
        terminal.expect_prompt();
        assert_eq!(terminal.foreground_group(), shell_group);
    }

    terminal.send(b"exit 0\r");
    let (status, transcript) = terminal.finish();
    assert!(status.success(), "{status}: {transcript:?}");
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct ShellChild(Child);

impl Drop for ShellChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn run_at_terminal(
    label: &str,
    flags: &[&str],
    script: &str,
    input: &[u8],
) -> (ExitStatus, String) {
    let mut terminal = Terminal::start(label, flags, Some(script));
    terminal.send(input);
    terminal.finish()
}

struct Terminal {
    master: PtyMaster,
    child: ShellChild,
    scratch: Scratch,
    deadline: Instant,
    transcript: Vec<u8>,
    cursor: usize,
}

impl Terminal {
    fn start(label: &str, flags: &[&str], script: Option<&str>) -> Self {
        let path = std::env::temp_dir().join(format!("axe-shell-{label}-{}", std::process::id()));
        fs::create_dir(&path).expect("create scratch directory");
        let scratch = Scratch(path);

        let master =
            posix_openpt(OFlag::O_RDWR | OFlag::O_NOCTTY | OFlag::O_CLOEXEC | OFlag::O_NONBLOCK)
                .expect("open private PTY");
        grantpt(&master).expect("grant access to private PTY");
        unlockpt(&master).expect("unlock private PTY");
        let slave = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOCTTY)
            .open(ptsname_r(&master).expect("find private PTY slave"))
            .expect("open private PTY slave");
        let mut settings = tcgetattr(&slave).expect("read private PTY settings");
        settings.local_flags.remove(LocalFlags::ECHO);
        tcsetattr(&slave, SetArg::TCSANOW, &settings).expect("disable input echo on private PTY");

        if script.is_none() {
            let size = libc::winsize {
                ws_row: 24,
                ws_col: 80,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            // SAFETY: master owns the private PTY and size is valid for this ioctl.
            let result = unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &size) };
            assert_ne!(result, -1, "set PTY size: {}", io::Error::last_os_error());
        }

        let executable =
            std::env::var_os("AXE_TEST_BINARY").unwrap_or_else(|| env!("CARGO_BIN_EXE_axe").into());
        let mut command = Command::new(executable);
        command
            .env_clear()
            .env("HOME", &scratch.0)
            .env("TMPDIR", &scratch.0)
            .env("AXE_STORE_MODE", "off")
            .env("PATH", "/nonexistent")
            .env("LC_ALL", "C")
            .current_dir(&scratch.0)
            .args(["--no-config", "--norc", "--noprofile", "-i"])
            .args(flags)
            .stdin(slave.try_clone().expect("clone PTY slave"))
            .stdout(slave.try_clone().expect("clone PTY slave"))
            .stderr(slave);
        if let Some(script) = script {
            command.env("TERM", "dumb").args(["-c", script]);
        } else {
            command
                .env("TERM", "xterm-256color")
                .env("PS1", "axe-test> ");
        }
        // SAFETY: In the child, setsid isolates the session and TIOCSCTTY uses
        // only its own PTY slave on fd 0. Both operations are syscalls.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = ShellChild(command.spawn().expect("start AXE on private PTY"));
        Self {
            master,
            child,
            scratch,
            deadline: Instant::now() + Duration::from_secs(5),
            transcript: Vec::new(),
            cursor: 0,
        }
    }

    fn send(&mut self, input: &[u8]) {
        self.master.write_all(input).expect("send PTY input");
    }

    fn foreground_group(&self) -> i32 {
        tcgetpgrp(&self.master)
            .expect("read foreground group")
            .as_raw()
    }

    fn expect_prompt(&mut self) {
        self.expect(b"\x1b[6n");
        self.send(b"\x1b[1;1R");
        self.expect(b"axe-test> ");
        self.expect(b"\x1b[?25h\x1b[?2026l");
    }

    fn expect(&mut self, output: &[u8]) {
        loop {
            self.read_output();
            if let Some(start) = self.transcript[self.cursor..]
                .windows(output.len())
                .position(|window| window == output)
            {
                self.cursor += start + output.len();
                return;
            }
            assert!(
                Instant::now() < self.deadline,
                "missing {:?} in {:?}",
                String::from_utf8_lossy(output),
                String::from_utf8_lossy(&self.transcript)
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn read_output(&mut self) {
        let mut buffer = [0; 4096];
        match self.master.read(&mut buffer) {
            Ok(size) => self.transcript.extend_from_slice(&buffer[..size]),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => (),
            Err(err) if err.raw_os_error() == Some(libc::EIO) => (),
            Err(err) => panic!("read private PTY: {err}"),
        }
    }

    fn finish(mut self) -> (ExitStatus, String) {
        loop {
            self.read_output();
            if let Some(status) = self.child.0.try_wait().expect("query AXE status") {
                match self.master.read_to_end(&mut self.transcript) {
                    Ok(_) => (),
                    Err(err) if err.raw_os_error() == Some(libc::EIO) => (),
                    Err(err) => panic!("finish reading private PTY: {err}"),
                }
                return (
                    status,
                    String::from_utf8(self.transcript).expect("UTF-8 PTY output"),
                );
            }
            assert!(
                Instant::now() < self.deadline,
                "AXE did not exit: {:?}",
                String::from_utf8_lossy(&self.transcript)
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
