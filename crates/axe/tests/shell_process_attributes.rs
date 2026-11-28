#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn shell() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_axe"));
    command
        .env("PATH", "/nonexistent")
        .env("AXE_STORE_MODE", "off")
        .env("AXE_TEST_EXEC_ENV", "exported")
        .args(["--no-config", "--norc", "--noprofile", "-c"]);
    command
}

fn assert_output(output: &Output, expected: &[u8]) {
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, expected, "{output:?}");
}

#[test]
fn subshell_exec_ends_only_the_subshell() {
    let output = shell()
        .arg(r#"
(exec -c -a replacement /bin/sh -c 'printf "%s:%s\n" "$0" "${AXE_TEST_EXEC_ENV-unset}"; exit 7'; echo unexpected)
printf 'child:%s\n' "$?"
(exec /nonexistent/no-such-command; echo unexpected)
printf 'failed:%s\n' "$?"
printf 'parent:%s\n' "$AXE_TEST_EXEC_ENV"
"#)
        .output()
        .unwrap();
    assert_output(
        &output,
        b"replacement:unset\nchild:7\nfailed:127\nparent:exported\n",
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("no-such-command"));
}

#[test]
fn top_level_exec_keeps_the_pid_and_applies_launch_attributes() {
    let output = shell()
        .arg(
            r#"
        printf '%s\n' "$$"
        umask 077
        ulimit -S -n 64 || exit 1
        exec /bin/sh -c 'printf "%s\n" "$$"; printf "%04o\n" "$(umask)"; ulimit -S -n'
        "#,
        )
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines = stdout.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0], lines[1]);
    assert_eq!(&lines[2..], ["0077", "64"]);
}

#[test]
fn mask_and_limits_are_inherited_without_leaking_from_subshells() {
    let root = Scratch(
        std::env::temp_dir().join(format!("axe-process-attributes-{}", std::process::id())),
    );
    fs::create_dir(&root.0).unwrap();
    let output = shell()
        .current_dir(&root.0)
        .arg(
            r#"
umask 077
ulimit -S -n 64 || exit 1
: > parent-redirection
touch parent-applet
(
    umask 002
    ulimit -n 48 || exit 1
    : > child-redirection
    touch child-applet
    printf 'child\n' &> child-combined
    printf 'continued\n' >> child-append
    exec 3<>child-readwrite
    /bin/sh -c 'printf "%04o\n" "$(umask)"; ulimit -S -n; ulimit -H -n'
) || exit 1
umask
ulimit -S -n
/bin/sh -c 'printf "%04o\n" "$(umask)"; ulimit -S -n'
: > parent-after
"#,
        )
        .output()
        .unwrap();
    assert_output(&output, b"0002\n48\n48\n0077\n64\n0077\n64\n");
    assert_eq!(output.stderr, b"");
    for (filename, expected) in [
        ("parent-redirection", 0o600),
        ("parent-applet", 0o600),
        ("parent-after", 0o600),
        ("child-redirection", 0o664),
        ("child-applet", 0o664),
        ("child-combined", 0o664),
        ("child-append", 0o664),
        ("child-readwrite", 0o664),
    ] {
        let mode = fs::metadata(root.0.join(filename))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, expected, "{filename}");
    }
}
