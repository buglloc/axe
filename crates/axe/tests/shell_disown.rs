#![cfg(unix)]

use std::fs;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!("axe-disown-{label}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn run_shell(&self, options: &[&str], script: &str) -> Output {
        let axe = env!("CARGO_BIN_EXE_axe");
        let mut child = Command::new(axe)
            .env_clear()
            .env("AXE_TEST_EXE", axe)
            .env("AXE_STORE_MODE", "off")
            .env("PATH", "/nonexistent")
            .env("HOME", &self.0)
            .current_dir(&self.0)
            .args(["--no-config", "--norc", "--noprofile"])
            .args(options)
            .args(["-c", script])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let timed_out = loop {
            if child.try_wait().unwrap().is_some() {
                break false;
            }
            if Instant::now() >= deadline {
                let group = nix::unistd::Pid::from_raw(i32::try_from(child.id()).unwrap());
                let _ = nix::sys::signal::killpg(group, nix::sys::signal::Signal::SIGKILL);
                break true;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let output = child.wait_with_output().unwrap();
        assert!(!timed_out && output.status.success(), "{output:?}");
        output
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn disown_removes_selected_jobs_and_updates_current_and_previous() {
    let scratch = Scratch::new("operands");
    let output = scratch.run_shell(
        &[],
        r#"
"$AXE_TEST_EXE" sleep 4.1 >/dev/null 2>&1 & a=$!
"$AXE_TEST_EXE" sleep 4.2 >/dev/null 2>&1 & b=$!
"$AXE_TEST_EXE" sleep 4.3 >/dev/null 2>&1 & c=$!
"$AXE_TEST_EXE" sleep 4.4 >/dev/null 2>&1 & d=$!
trap 'kill "$a" "$b" "$c" "$d" 2>/dev/null || :' EXIT
check_jobs() {
    jobs -p > listing || return
    mapfile -t remaining < listing || return
    [[ ${remaining[*]} == "$*" ]]
}
check_jobs "$a" "$b" "$c" "$d" || exit 1
disown -ah || exit 2
check_jobs "$a" "$b" "$c" "$d" || exit 3
disown -a %not_a_job "$c" 2>/dev/null
[[ $? == 1 ]] || exit 4
check_jobs "$a" "$b" "$d" || exit 5
disown %- || exit 6
check_jobs "$a" "$d" || exit 7
disown '%?4.1' || exit 8
check_jobs "$d" || exit 9
disown || exit 10
check_jobs || exit 11
disown 2>/dev/null
[[ $? == 1 ]] || exit 12
"$AXE_TEST_EXE" sleep 4.5 >/dev/null 2>&1 & e=$!
disown -a || exit 13
check_jobs || exit 14
kill "$e" 2>/dev/null || :
"#,
    );
    assert!(output.stdout.is_empty(), "{output:?}");
}

#[test]
fn disown_running_only_keeps_stopped_jobs_unless_explicitly_named() {
    let scratch = Scratch::new("running");
    scratch.run_shell(
        &[],
        r#"
set -m
/bin/sh -c '
    ( "$1" sleep 2; kill -CONT "$$" ) >/dev/null 2>&1 &
    printf "%s\n" "$$" > stopped.pid
    kill -STOP "$$"
' child "$AXE_TEST_EXE" >/dev/null 2>&1
IFS= read -r stopped < stopped.pid || exit 1
"$AXE_TEST_EXE" sleep 4 >/dev/null 2>&1 & running=$!
trap 'kill -KILL "$stopped" "$running" 2>/dev/null || :' EXIT
jobs -s -p > listing
IFS= read -r pid < listing && [[ $pid == "$stopped" ]] || exit 2
disown -r || exit 3
jobs -p > listing
mapfile -t remaining < listing
[[ ${remaining[*]} == "$stopped" ]] || exit 4
disown -ar "$stopped" || exit 5
jobs -p > listing
[[ ! -s listing ]] || exit 6
"#,
    );
}

#[test]
fn disown_protects_native_jobs_from_login_shell_huponexit() {
    let scratch = Scratch::new("hangup");
    fs::write(
        scratch.0.join("worker.sh"),
        r#"
trap 'printf hup > "$1.result"; exit' HUP
printf ready > "$1.ready"
i=0
while [ ! -e release ] && [ "$i" -lt 250 ]; do
    "$2" sleep .01
    i=$((i + 1))
done
if [ -e release ]; then
    printf alive > "$1.result"
else
    printf timeout > "$1.result"
fi
"#,
    )
    .unwrap();
    scratch.run_shell(
        &["-i", "-l"],
        r#"
set -m
shopt -s huponexit
/bin/sh worker.sh managed "$AXE_TEST_EXE" >/dev/null 2>&1 & managed=$!
/bin/sh worker.sh marked "$AXE_TEST_EXE" >/dev/null 2>&1 & marked=$!
/bin/sh worker.sh detached "$AXE_TEST_EXE" >/dev/null 2>&1 & detached=$!
while [[ ! -s managed.ready || ! -s marked.ready || ! -s detached.ready ]]; do
    "$AXE_TEST_EXE" sleep .01
done
disown -h "$marked" || exit 1
disown "$detached" || exit 2
jobs -p > listing
mapfile -t remaining < listing
[[ ${remaining[*]} == "$managed $marked" ]] || exit 3
exit 0
"#,
    );
    fs::write(scratch.0.join("release"), b"").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    for (name, expected) in [
        ("managed", "hup"),
        ("marked", "alive"),
        ("detached", "alive"),
    ] {
        let path = scratch.0.join(format!("{name}.result"));
        loop {
            if let Ok(actual) = fs::read_to_string(&path)
                && !actual.is_empty()
            {
                assert_eq!(actual, expected, "{name}");
                break;
            }
            assert!(Instant::now() < deadline, "{name} never finished");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
