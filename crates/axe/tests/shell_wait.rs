#![cfg(unix)]

use std::fs;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::Duration;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_shell(label: &str, script: &str) -> Output {
    let scratch =
        std::env::temp_dir().join(format!("axe-shell-wait-{label}-{}", std::process::id()));
    fs::create_dir(&scratch).expect("create scratch directory");
    let scratch = Scratch(scratch);
    let child = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("PATH", "/nonexistent")
        .env("HOME", &scratch.0)
        .env("AXE_STORE_MODE", "off")
        .current_dir(&scratch.0)
        .args(["--no-config", "--norc", "--noprofile", "-c", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .expect("start AXE shell");

    let group = i32::try_from(child.id()).expect("fixture process group");
    let (done, completion) = mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let output = child.wait_with_output();
        let _ = done.send(());
        output
    });
    let timed_out = completion.recv_timeout(Duration::from_secs(5)).is_err();
    if timed_out {
        // SAFETY: the test launched the child and its descendants in a separate group.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    let output = waiter
        .join()
        .expect("join shell output collector")
        .expect("collect shell output");
    assert!(!timed_out, "{label} exceeded its deadline: {output:?}");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    output
}

#[test]
fn wait_next_selects_a_finishing_operand_without_consuming_the_others() {
    let output = run_shell(
        "restricted",
        r#"
        mkfifo hold || exit
        /bin/sh -c 'read -r ignored <hold; exit 11' & slow=$!
        (exit 31) & omitted=$!
        /bin/sh -c 'printf "%s\n" "$$" >actual.pid; exit 7' & fast=$!

        wait -n -p done "$slow" "$fast"
        status=$?
        read -r actual <actual.pid || exit
        test "$done" = "$fast" && test "$fast" = "$actual" || exit 99
        printf 'first=%s\n' "$status"
        wait "$omitted"
        printf 'omitted=%s\n' "$?"
        printf '\n' >hold
        wait "$slow"
        printf 'slow=%s\n' "$?"
        "#,
    );
    assert_eq!(output.stdout, b"first=7\nomitted=31\nslow=11\n");
}

#[test]
fn wait_next_preserves_shell_job_references_and_unsets_the_variable_without_a_match() {
    let output = run_shell(
        "shell-local",
        r#"
        (exit 19) & ref=$!
        case "$ref" in %*) ;; *) exit 99 ;; esac

        done=stale
        wait -n -p done %999999 2>missing
        printf 'missing=%s:%s\n' "$?" "${done-unset}"
        test -s missing || exit 98

        wait -n -p done
        status=$?
        test "$done" = "$ref" || exit 97
        printf 'job=%s\n' "$status"
        wait -n -p done
        printf 'exhausted=%s:%s\n' "$?" "${done-unset}"
        "#,
    );
    assert_eq!(
        output.stdout,
        b"missing=127:unset\njob=19\nexhausted=127:unset\n"
    );
}

#[test]
fn wait_reports_the_pid_of_a_signalable_external_trap_worker() {
    let output = run_shell(
        "external-trap",
        r#"
        mkfifo ready hold || exit
        /bin/sh -c '
            exec 3<>hold
            trap "exit 23" USR1
            printf "%s\n" "$$" >ready
            read -r ignored <&3
        ' & pid=$!
        read -r actual <ready || exit
        test "$pid" = "$actual" || exit 99

        readonly locked=unchanged
        wait -n -p locked "$pid" 2>readonly-error
        printf 'readonly=%s:%s\n' "$?" "$locked"
        test -s readonly-error || exit 98

        /bin/sh -c 'kill -USR1 "$1"' sh "$pid" || exit
        wait -p done "$pid"
        status=$?
        test "$done" = "$pid" || exit 97
        printf 'trap=%s\n' "$status"
        wait -p done
        printf 'all=%s:%s\n' "$?" "${done-unset}"
        "#,
    );
    assert_eq!(
        output.stdout,
        b"readonly=1:unchanged\ntrap=23\nall=0:unset\n"
    );
}
