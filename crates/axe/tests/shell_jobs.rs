#![cfg(unix)]

use std::fs;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_shell(label: &str, script: &str) -> Output {
    let scratch = std::env::temp_dir().join(format!("axe-shell-{label}-{}", std::process::id()));
    fs::create_dir(&scratch).expect("create scratch directory");
    let scratch = Scratch(scratch);
    let mut child = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("PATH", "/nonexistent")
        .env("HOME", &scratch.0)
        .env("AXE_STORE_MODE", "off")
        .current_dir(&scratch.0)
        .args(["--no-config", "--norc", "--noprofile", "-c", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .process_group(0)
        .stderr(Stdio::piped())
        .spawn()
        .expect("start noninteractive AXE shell");

    let deadline = Instant::now() + Duration::from_secs(5);
    let timed_out = loop {
        if child.try_wait().expect("poll AXE shell").is_some() {
            break false;
        }
        if Instant::now() >= deadline {
            let group = i32::try_from(child.id()).expect("fixture process group");
            // SAFETY: the fixture started this child and its descendants in their own group.
            unsafe { libc::kill(-group, libc::SIGKILL) };
            break true;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let output = child.wait_with_output().expect("collect shell output");
    assert!(!timed_out, "{label} exceeded its deadline: {output:?}");
    output
}

#[test]
fn resumed_background_job_returns_its_exit_status_not_the_stop_status() {
    let output = run_shell(
        "resumed-background-job",
        r#"
        set -m
        /bin/sh -c 'kill -STOP $$; exit 17' &
        wait %1
        test "$?" -gt 128 || exit 99
        fg %1 >/dev/null
        printf 'resumed=%s\n' "$?"
        "#,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"resumed=17\n");
}

#[test]
fn resuming_a_background_pipeline_preserves_pipefail() {
    let output = run_shell(
        "resumed-background-pipefail",
        r#"
        set -m -o pipefail
        /bin/sh -c 'exit 41' | /bin/sh -c 'kill -STOP $$; exit 0' &
        wait %1
        test "$?" -gt 128 || exit 99
        bg %1 || exit 98
        wait %1
        printf 'pipeline=%s\n' "$?"
        "#,
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"pipeline=41\n");
}

#[test]
fn blocking_read_allows_process_substitution_to_finish_external_commands() {
    let output = run_shell(
        "read-process-substitution",
        r#"
        read -r value < <(/bin/sh -c :; printf 'ok\n')
        printf '%s\n' "$value"
        "#,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"ok\n");
}

#[test]
fn blocking_read_coproc_exchange_observes_input_eof() {
    let output = run_shell(
        "coproc-exchange",
        r#"
        coproc {
            read -r name
            while read -r extra; do :; done
            /bin/sh -c :
            printf 'answer:%s\n' "$name"
        }
        from=${COPROC[0]} to=${COPROC[1]}
        printf 'hi\n' >&"$to"
        eval "exec $to>&-"
        read -r result <&"$from"
        printf '%s\n' "$result"
        "#,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"answer:hi\n");
}

#[test]
fn wait_synchronizes_completed_commands_output_process_substitutions() {
    let output = run_shell(
        "wait-process-substitution",
        r#"
        echo direct > >(cat >direct)
        printf 'piped\n' | cat > >(cat >piped)
        wait
        cat direct piped
        "#,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"direct\npiped\n");
}

#[test]
fn wait_does_not_join_process_substitution_with_an_open_writer() {
    let output = run_shell(
        "wait-open-process-substitution",
        r#"
        exec 3> >(cat >out)
        wait
        printf 'still open\n' >&3
        exec 3>&-
        wait
        cat out
        "#,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"still open\n");
}

#[test]
fn background_fifo_redirection_does_not_delay_its_writer() {
    let output = run_shell(
        "background-fifo",
        r#"
        mkfifo queue || exit
        cat <queue >out &
        reader=$!
        printf 'token\n' >queue
        wait "$reader" || exit
        cat out
        mkfifo reply || exit
        printf 'reply\n' >reply &
        writer=$!
        read -r value <reply || exit
        wait "$writer" || exit
        printf '%s\n' "$value"
        "#,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"token\nreply\n");
}

#[test]
fn background_pipeline_publishes_the_last_pid_and_pending_status() {
    let output = run_shell(
        "background-pipeline-pid",
        r#"
        false
        /bin/sh -c 'exit 9' | /bin/sh -c 'printf "%s\n" "$$" >right.pid; exit 7' &
        launched=$? pid=$!
        wait "$pid"
        status=$?
        read -r actual <right.pid
        test "$pid" = "$actual" || exit 99
        printf 'launch=%s wait=%s\n' "$launched" "$status"
        "#,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"launch=0 wait=7\n");
}

#[test]
fn redirected_background_pipeline_reports_pid_for_external_kill() {
    let output = run_shell(
        "background-redirected-pipeline-pid",
        r#"
        mkfifo ready hold || exit
        /bin/sh -c 'exit 9' | /bin/sh -c '
            printf "%s\n" "$$"
            printf "ready\n" >ready
            read -r ignored <hold
        ' >right.pid &
        pid=$!
        read -r signal <ready
        read -r actual <right.pid
        if ! test "$pid" = "$actual"; then
            /bin/sh -c 'kill -TERM "$1"' sh "$actual"
            exit 99
        fi
        /bin/sh -c 'kill -TERM "$1"' sh "$pid" || exit
        wait "$pid"
        printf 'wait=%s\n' "$?"
        "#,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"wait=143\n");
}

#[test]
fn background_function_uses_a_real_child_pid_and_inherits_shell_state() {
    let output = run_shell(
        "background-function-pid",
        r#"
        private_value=not-exported
        exec 9>function.out
        worker() {
            trap 'exit 42' TERM
            printf '%s|%s|%s\n' "$$" "$BASHPID" "$private_value" >&9
            printf 'ready\n' >ready
            while :; do read -r ignored <hold; done
        }

        parent=$$
        mkfifo ready hold || exit
        worker &
        pid=$!
        read -r signal <ready
        IFS='|' read -r child_shell child_bash private <function.out
        test "$pid" = "$child_bash" || exit 99
        test "$parent" = "$child_shell" || exit 98
        test "$private" = "$private_value" || exit 97
        /bin/sh -c 'kill -TERM "$1"' sh "$pid" || exit
        wait "$pid"
        status=$?
        /bin/sh -c 'kill -0 "$1"' sh "$pid" 2>/dev/null
        dead=$?
        printf 'pid=%s status=%s dead=%s\n' "$pid" "$status" "$dead"
        "#,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let line = String::from_utf8_lossy(&output.stdout);
    let fields = line.split_whitespace().collect::<Vec<_>>();
    assert_eq!(fields.len(), 3, "{output:?}");
    assert!(
        fields[0]
            .strip_prefix("pid=")
            .unwrap()
            .parse::<u32>()
            .is_ok()
    );
    assert_eq!(&fields[1..], ["status=42", "dead=1"]);
}

#[test]
fn background_compound_uses_a_signalable_process_pid() {
    let output = run_shell(
        "background-compound-pid",
        r#"
        mkfifo ready hold || exit
        parent=$$
        (
            printf '%s|%s\n' "$$" "$BASHPID" >compound.out
            printf 'ready\n' >ready
            read -r ignored <hold
        ) >compound.stdout &
        pid=$!
        read -r signal <ready
        IFS='|' read -r child_shell child_bash <compound.out
        test "$pid" = "$child_bash" || exit 99
        test "$parent" = "$child_shell" || exit 98
        /bin/sh -c 'kill -TERM "$1"' sh "$pid" || exit
        wait "$pid"
        printf 'wait=%s\n' "$?"
        "#,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"wait=143\n");
}

#[test]
fn coprocess_pid_is_the_waitable_background_identifier() {
    let output = run_shell(
        "coproc-wait-status",
        r#"
        coproc WORK { printf '%s\n' "$BASHPID"; exit 7; }
        read -r actual <&"${WORK[0]}" || exit 98
        test "$WORK_PID" = "$actual" && test "$WORK_PID" = "$!" || exit 99
        wait "$WORK_PID"
        printf '%s\n' "$?"
        "#,
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"7\n");
}
