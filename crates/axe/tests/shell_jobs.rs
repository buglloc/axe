#![cfg(unix)]

use std::fs;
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
    let scratch = Scratch(
        std::env::temp_dir().join(format!("axe-shell-{label}-{}", std::process::id())),
    );
    fs::create_dir(&scratch.0).expect("create scratch directory");
    let mut child = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("PATH", "/nonexistent")
        .env("HOME", &scratch.0)
        .env("AXE_STORE_MODE", "off")
        .current_dir(&scratch.0)
        .args(["--no-config", "--norc", "--noprofile", "-c", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start noninteractive AXE shell");

    let deadline = Instant::now() + Duration::from_secs(5);
    let timed_out = loop {
        if child.try_wait().expect("poll AXE shell").is_some() {
            break false;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            break true;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let output = child.wait_with_output().expect("collect shell output");
    assert!(!timed_out, "{label} exceeded its deadline: {output:?}");
    output
}

#[test]
fn blocking_read_allows_process_substitution_to_finish_external_commands() {
    let output = run_shell(
        "read-process-substitution",
        r#"
        read -r value < <(/bin/true; printf 'ok\n')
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
            /bin/true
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
