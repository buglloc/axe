#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd as _;
use std::process::{Command, Stdio};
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
        let fd = reader.as_raw_fd();
        // SAFETY: fd is a live descriptor; these fcntl operations use no pointers.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        assert_ne!(flags, -1);
        // SAFETY: fd remains live; the flags are the existing flags plus O_NONBLOCK.
        assert_eq!(
            unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) },
            0
        );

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

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut status = 0;
        // SAFETY: the zero representation is valid for all fields of libc::rusage.
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        let pid = i32::try_from(child.id()).unwrap();
        loop {
            // SAFETY: both output pointers refer to writable data of the expected libc types.
            let result = unsafe { libc::wait4(pid, &mut status, libc::WNOHANG, &mut usage) };
            if result == pid {
                break;
            }
            if result == -1 || Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{command} did not finish after receiving input");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0);
        let cpu = Duration::from_secs(
            u64::try_from(usage.ru_utime.tv_sec + usage.ru_stime.tv_sec).unwrap(),
        ) + Duration::from_micros(
            u64::try_from(usage.ru_utime.tv_usec + usage.ru_stime.tv_usec).unwrap(),
        );
        assert!(
            cpu < Duration::from_millis(225),
            "{command} used {cpu:?} of CPU while waiting"
        );
        let mut actual = String::new();
        stdout.read_to_string(&mut actual).unwrap();
        assert_eq!(actual, output);
    }
}
