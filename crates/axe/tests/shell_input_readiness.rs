#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn read_and_mapfile_wait_for_nonblocking_input() {
    for (command, output) in [
        ("IFS= read -r line; printf '%s\\n' \"$line\"", "alpha\n"),
        (
            "mapfile -t lines; printf '%s\\n' \"${lines[@]}\"",
            "alpha\nbeta\n",
        ),
    ] {
        let (reader, mut writer) = std::io::pipe().expect("create input pipe");
        set_nonblocking(&reader);

        let script = format!("printf 'ready\\n'; {command}");
        let mut child = Command::new(env!("CARGO_BIN_EXE_axe"))
            .env("PATH", "/nonexistent")
            .env("AXE_STORE_MODE", "off")
            .args(["--no-config", "--norc", "--noprofile", "-c", &script])
            .stdin(Stdio::from(reader))
            .stdout(Stdio::piped())
            .spawn()
            .expect("start AXE");
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut ready = String::new();
        stdout.read_line(&mut ready).unwrap();
        assert_eq!(ready, "ready\n");
        std::thread::sleep(Duration::from_millis(450));
        writer.write_all(b"alpha\nbeta\n").unwrap();
        drop(writer);

        let cpu = wait_for_cpu_usage(child);
        assert!(
            cpu < Duration::from_millis(225),
            "{command} used {cpu:?} of CPU while waiting"
        );
        let mut actual = String::new();
        stdout.read_to_string(&mut actual).unwrap();
        assert_eq!(actual, output);
    }
}

#[test]
fn worker_read_dispatches_traps_and_preserves_input_boundaries() {
    for (posix, nonblocking) in [(false, false), (false, true), (true, false)] {
        let (mode, prefix, suffix, expected): (&str, &[u8], &[u8], &str) = if posix {
            (
                "set -o posix",
                b"prefix-",
                b"suffix\n",
                "read=138:previous\nnext=0:suffix\n",
            )
        } else {
            (
                ":",
                b"prefix-\xc3",
                b"\xa9suffix\nnext\n",
                "read=0:prefix-\u{e9}suffix\nnext=0:next\n",
            )
        };
        let (reader, writer) = std::io::pipe().expect("create input pipe");
        if nonblocking {
            set_nonblocking(&reader);
        }
        let observe = reader.try_clone().expect("observe the worker's input pipe");
        let (events, output) = UnixStream::pair().expect("create output stream");
        events
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut events = BufReader::new(events);
        let script = format!(
            r#"
            exec 3<&0
            (
                {mode}
                trap 'printf "trapped\n"' USR1
                printf '%s\n' "$BASHPID"
                line=previous
                IFS= read -r line <&3
                printf 'read=%s:%s\n' "$?" "$line"
                IFS= read -r line <&3
                printf 'next=%s:%s\n' "$?" "$line"
            ) &
            wait "$!"
            "#
        );
        let child = Command::new(env!("CARGO_BIN_EXE_axe"))
            .env("PATH", "/nonexistent")
            .env("AXE_STORE_MODE", "off")
            .args(["--no-config", "--norc", "--noprofile", "-c", &script])
            .stdin(Stdio::from(reader))
            .stdout(Stdio::from(OwnedFd::from(output)))
            .spawn()
            .expect("start AXE");
        let mut child = ReapShell(child);
        let mut writer = writer;
        let mut event = String::new();
        events.read_line(&mut event).unwrap();
        let worker: libc::pid_t = event.trim_end().parse().expect("worker PID");
        assert!(worker > 0);

        writer.write_all(prefix).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let mut unread: libc::c_int = -1;
            // SAFETY: observe is a live pipe; FIONREAD writes an int to unread.
            assert_eq!(
                unsafe { libc::ioctl(observe.as_raw_fd(), libc::FIONREAD, &mut unread) },
                0
            );
            if unread == 0 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "worker did not consume the prefix"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        // SAFETY: worker is the positive PID published by the fixture shell.
        assert_eq!(unsafe { libc::kill(worker, libc::SIGUSR1) }, 0);
        event.clear();
        events.read_line(&mut event).unwrap();
        assert_eq!(event, "trapped\n");
        event.clear();
        if posix {
            events.read_line(&mut event).unwrap();
        }
        writer.write_all(suffix).unwrap();
        drop(writer);
        events.read_to_string(&mut event).unwrap();
        assert_eq!(event, expected);
        assert!(child.0.wait().unwrap().success());
    }
}

struct ReapShell(Child);

impl Drop for ReapShell {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn set_nonblocking(reader: &std::io::PipeReader) {
    let fd = reader.as_raw_fd();
    // SAFETY: fd is a live descriptor; these fcntl operations use no pointers.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    assert_ne!(flags, -1);
    // SAFETY: fd remains live; the flags are the existing flags plus O_NONBLOCK.
    assert_eq!(
        unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) },
        0
    );
}

fn wait_for_cpu_usage(mut child: Child) -> Duration {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut status = 0;
    // SAFETY: the zero representation is valid for all fields of libc::rusage.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    let pid = i32::try_from(child.id()).unwrap();
    loop {
        // SAFETY: wait4 reaps our child and writes to live output arguments.
        let result = unsafe { libc::wait4(pid, &mut status, libc::WNOHANG, &mut usage) };
        if result == pid {
            break;
        }
        if result == -1 || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("child {pid} did not finish after receiving input");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0);
    Duration::from_secs(u64::try_from(usage.ru_utime.tv_sec + usage.ru_stime.tv_sec).unwrap())
        + Duration::from_micros(
            u64::try_from(usage.ru_utime.tv_usec + usage.ru_stime.tv_usec).unwrap(),
        )
}
