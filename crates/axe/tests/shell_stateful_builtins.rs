#![cfg(unix)]

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("axe-shell-{name}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let scratch = Self(root);
        fs::create_dir(scratch.0.join("home")).unwrap();
        scratch
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn shell(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_axe"));
    command
        .env_clear()
        .env("HOME", root.join("home"))
        .env("PATH", "/nonexistent")
        .env("LC_ALL", "C")
        .env("AXE_STORE_MODE", "off")
        .current_dir(root)
        .args(["--no-config", "--norc", "--noprofile"]);
    command
}

fn run_shell(root: &Path, script: &str, input: &[u8]) -> Vec<u8> {
    run_shell_with_input(shell(root).args(["-c", script]), input)
}

fn run_shell_with_input(command: &mut Command, input: &[u8]) -> Vec<u8> {
    let output = shell_output_with_input(command, input);
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    output.stdout
}

fn shell_output_with_input(command: &mut Command, input: &[u8]) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn readonly_assignment_in_function_discards_only_the_current_command_list() {
    let scratch = Scratch::new("readonly-flow");
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", scratch.0.join("home"))
        .env("PATH", "/nonexistent")
        .env("AXE_STORE_MODE", "off")
        .args([
            "--no-config",
            "-c",
            "readonly x=1; f(){ x=2; }; g(){ f; echo unreachable; }; g; echo unreachable\n\
             echo next:$?:$x\n\
             g; echo unreachable",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"next:1:1\n");
    assert!(!output.stderr.is_empty());
}

#[test]
fn caller_reports_command_string_boundary_only_for_unnumbered_queries() {
    let scratch = Scratch::new("caller");
    let output = run_shell(
        &scratch.0,
        "caller; echo top:$?\nf(){ caller; caller 0; echo named:$?; }\nf",
        b"",
    );
    assert_eq!(output, b"top:1\n3 NULL\nnamed:1\n");
}

#[test]
fn history_and_fc_use_explicit_entries_in_noninteractive_shells() {
    let root = Scratch::new("history");
    let output = run_shell(
        &root.0,
        r#"
fc -ln -1 || exit 1
set -o history
history -s first || exit 2
fc -ln -1 || exit 3
set +o history
history -s second || exit 4
fc -lnr -2 -1 || exit 5
history
"#,
        b"",
    );
    assert_eq!(
        output,
        b"\t first\n\t second\n\t first\n    1  first\n    2  second\n"
    );
}

#[test]
fn fc_replays_the_latest_script_entry_without_discarding_it() {
    let root = Scratch::new("fc-replay");
    let output = run_shell(
        &root.0,
        r#"
set -o history
history -s 'echo FIRST'
history -s 'echo SECOND'
fc -s SECOND=REPLAY 2>diagnostic || exit 1
history
"#,
        b"",
    );
    assert_eq!(output, b"REPLAY\n    1  echo FIRST\n    2  echo SECOND\n");
    assert_eq!(
        fs::read(root.0.join("diagnostic")).unwrap(),
        b"echo REPLAY\n"
    );
}

#[test]
fn history_files_start_private_and_rewrites_preserve_the_existing_mode() {
    let root = Scratch::new("history-privacy");
    let directory = root.0.join("home");
    let existing = directory.join("existing");
    fs::write(&existing, b"old history\n").unwrap();
    fs::set_permissions(&existing, fs::Permissions::from_mode(0o600)).unwrap();

    run_shell(
        &root.0,
        r#"
cd home || exit 6
umask 022
history -s 'printf sample' || exit 1
history -w written || exit 2
history -a appended || exit 3
umask 222
HISTFILE=masked
history -w || exit 4
umask 000
history -w existing || exit 5
"#,
        b"",
    );
    for (name, mode) in [
        ("written", 0o600),
        ("appended", 0o600),
        ("masked", 0o400),
        ("existing", 0o600),
    ] {
        let path = directory.join(name);
        assert_eq!(fs::read(&path).unwrap(), b"printf sample\n", "{name}");
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            mode,
            "{name}"
        );
    }
}

#[test]
fn automatic_history_creation_is_private() {
    let root = Scratch::new("history-autosave");
    let path = root.0.join("home/automatic");
    run_shell_with_input(
        shell(&root.0).args(["-o", "history", "-s"]),
        b"cd home && HISTFILE=automatic && umask 222 && history -c && history -s 'printf sample' || exit 1\n",
    );
    assert_eq!(fs::read(&path).unwrap(), b"printf sample\n");
    assert_eq!(
        fs::metadata(path).unwrap().permissions().mode() & 0o777,
        0o400
    );
}

#[test]
fn interactive_command_string_lists_and_replays_its_only_explicit_history_entry() {
    let root = Scratch::new("fc-command-string");
    let output = run_shell_with_input(
        shell(&root.0).args([
            "-i",
            "-c",
            r#"history -c; history -s 'echo old'; fc -ln -1 -1; fc -s old=new echo 2>diagnostic"#,
        ]),
        b"",
    );
    assert_eq!(output, b"\t echo old\nnew\n");
    assert_eq!(fs::read(root.0.join("diagnostic")).unwrap(), b"echo new\n");
}

#[test]
fn fc_skips_its_input_line_but_not_explicit_entries_added_after_it() {
    let root = Scratch::new("fc-input-history");
    let output = shell_output_with_input(
        shell(&root.0)
            .env("PS1", "")
            .env("HISTFILE", "")
            .env("HISTCONTROL", "ignorespace")
            .args(["-i", "-s"]),
        b"history -c\n\
          history -s 'echo old'; fc -l -1 -1; fc -ln 2 2; fc -s old=new echo 2>diagnostic\n\
          \x20fc -ln -1 -1\n\
          \x20history\n\
          \x20exit 0\n",
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"2\t echo old\n\t echo old\nnew\n\t echo new\n    1  echo old\n    2  echo new\n"
    );
    assert_eq!(fs::read(root.0.join("diagnostic")).unwrap(), b"echo new\n");
}

#[test]
fn interactive_bind_queries_the_real_keymap_and_rejects_unsupported_sequences() {
    let root = Scratch::new("bind-query");
    let pty = nix::pty::openpty(None, None).unwrap();
    let output = shell(&root.0)
        .env("TERM", "xterm")
        .env("HISTFILE", "")
        .stdin(Stdio::from(pty.slave))
        .args([
            "-i",
            "-c",
            r#"
bind '"\C-]": beginning-of-line' || exit 11
bind -q beginning-of-line || exit 12
if bind '"\C-x\C-q": beginning-of-line' 2>unsupported; then exit 13; fi
bind -r '\C-]' || exit 14
bind -q beginning-of-line || exit 15
bind -u beginning-of-line || exit 16
bind -q beginning-of-line
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = std::str::from_utf8(&output.stdout).unwrap();
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 3, "{output:?}");
    assert!(lines[0].starts_with("beginning-of-line can be invoked via "));
    assert!(lines[0].contains(r#""\C-]""#));
    assert!(lines[1].starts_with("beginning-of-line can be invoked via "));
    assert!(!lines[1].contains(r#""\C-]""#));
    assert_eq!(lines[2], "beginning-of-line is not bound to any keys.");
    assert!(
        fs::read_to_string(root.0.join("unsupported"))
            .unwrap()
            .contains(r"unsupported key sequence: \C-x\C-q")
    );
}

#[test]
fn logout_only_exits_a_top_level_login_shell() {
    let root = Scratch::new("logout");
    for (mode, script, code, stdout) in [
        ("-lc", "false; logout; echo unreachable", 1, ""),
        ("-lc", "logout -1; echo unreachable", 255, ""),
        ("-c", "logout 17; echo continued:$?", 0, "continued:1\n"),
        ("-lc", "(logout 17); echo inner:$?", 0, "inner:1\n"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_axe"))
            .env_clear()
            .env("AXE_STORE_MODE", "off")
            .env("HOME", &root.0)
            .env("PATH", "/nonexistent")
            .args(["--no-config", "--noprofile", mode, script])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert_eq!(output.stdout, stdout.as_bytes());
    }
}

#[test]
fn shift_past_the_end_preserves_arguments_and_reports_only_in_verbose_mode() {
    let root = Scratch::new("shift");
    let output = run_shell(
        &root.0,
        r#"
set -- first second
shift 3
printf '%s:<%s>\n' "$?" "$*"
shopt -s shift_verbose
shift 4294967296 2>diagnostic
printf '%s:<%s>\n' "$?" "$*"
shift 2
printf '%s:<%s>\n' "$?" "$*"
"#,
        b"",
    );
    assert_eq!(output, b"1:<first second>\n1:<first second>\n0:<>\n");
    let diagnostic = fs::read_to_string(root.0.join("diagnostic")).unwrap();
    assert!(diagnostic.contains("4294967296: shift count out of range"));
}

#[test]
fn read_probes_without_assignment_and_zero_counts_without_consuming() {
    let root = Scratch::new("read-probe");
    let output = run_shell(
        &root.0,
        r#"
line=old
REPLY=reply
parts=(keep this)
read -t 0 line && read -t 0 && read -t 0 -a parts || exit 1
printf '<%s><%s><%s><%s>\n' "$line" "$REPLY" "${parts[0]}" "${parts[1]}"
read -r -n 0 line || exit 2
read -r -N 0 -a parts || exit 3
printf '<%s><%s>\n' "$line" "${#parts[@]}"
IFS= read -r line || exit 4
printf '<%s>\n' "$line"
"#,
        b"untouched\n",
    );
    assert_eq!(output, b"<old><reply><keep><this>\n<><0>\n<untouched>\n");
}

#[test]
fn read_preserves_escaped_ifs_and_splits_mixed_delimiters() {
    let root = Scratch::new("read-fields");
    let output = run_shell(
        &root.0,
        r#"
read first rest || exit 1
printf '<%s><%s>\n' "$first" "$rest"
IFS=': ' read -a parts || exit 2
printf '<%s>' "${parts[@]}"; printf '\n'
IFS=: read -r first rest || exit 3
printf '<%s><%s>\n' "$first" "$rest"
IFS=: read -r first rest || exit 4
printf '<%s><%s>\n' "$first" "$rest"
read word || exit 5
printf '<%s>\n' "$word"
read || exit 6
printf '<%s>\n' "$REPLY"
"#,
        b"a\\ b c\nx\\:y : z :: tail : \na:b:\na:b::   \n\\ a\\  \n  raw   reply  \n",
    );
    assert_eq!(
        output,
        b"<a b><c>\n<x:y><z><><tail>\n<a><b>\n<a><b::   >\n< a >\n<  raw   reply  >\n"
    );
}

#[test]
fn read_keeps_control_bytes_and_honors_escaped_delimiters() {
    let root = Scratch::new("read-bytes");
    let output = run_shell(
        &root.0,
        r#"
IFS= read -r line || exit 1
printf '<%s>\n' "$line"
IFS= read -rd '' line || exit 2
printf '<%s>\n' "$line"
IFS= read -d : line || exit 3
printf '<%s>\n' "$line"
IFS= read -d : line || exit 4
printf '<%s>\n' "$line"
read -N 3 line || exit 5
printf '<%s>\n' "$line"
IFS= read -r line || exit 6
printf '<%s>\n' "$line"
"#,
        b"a\x01b\x03c\x04d\x1be\x7ff\r\x00g\nname with spaces\x00a\\:b:x\\\ny:a\\\nbc!\n",
    );
    assert_eq!(
        output,
        b"<a\x01b\x03c\x04d\x1be\x7ff\rg>\n<name with spaces>\n<a:b>\n<xy>\n<abc>\n<!>\n"
    );
}

#[test]
fn read_assigns_array_elements_and_rejects_invalid_identifiers() {
    let root = Scratch::new("read-targets");
    let output = run_shell(
        &root.0,
        r#"
items=(keep old)
IFS= read -r 'items[1]' || exit 1
printf '<%s><%s>\n' "${items[0]}" "${items[1]}"
read first invalid-name last 2>/dev/null
printf '%s <%s><%s>\n' "$?" "$first" "${last-unset}"
IFS= read -r next || exit 2
printf '<%s>\n' "$next"
"#,
        b"new value\none two three\nnext line\n",
    );
    assert_eq!(output, b"<keep><new value>\n1 <one><unset>\n<next line>\n");
}

#[test]
fn cd_searches_cdpath_and_respects_explicit_logical_mode() {
    let root = Scratch::new("cd-path");
    for directory in ["dest", "search/dest", "real/sub"] {
        fs::create_dir_all(root.0.join(directory)).unwrap();
    }
    symlink("real/sub", root.0.join("link")).unwrap();
    let output = run_shell(
        &root.0,
        r#"
root=$PWD
CDPATH=missing:search
cd dest || exit 1
[[ $PWD == "$root/search/dest" && $OLDPWD == "$root" ]] || exit 2
cd - || exit 3
cd ./dest || exit 4
[[ $PWD == "$root/dest" ]] || exit 5
cd "$root" || exit 6
set -P
cd -L link/../dest || exit 7
[[ $PWD == "$root/dest" ]] || exit 8
cd "$root" || exit 9
cd -Pe link/.. || exit 10
[[ $PWD == "$root/real" ]] || exit 11
OLDPWD=../dest
cd - || exit 12
[[ $PWD == "$root/dest" ]] || exit 13
"#,
        b"",
    );
    assert_eq!(
        output,
        format!("{0}/search/dest\n{0}\n../dest\n", root.0.display()).into_bytes()
    );
}

#[test]
fn cd_updates_the_working_directory_with_readonly_pwd_variables() {
    let root = Scratch::new("cd-readonly");
    fs::create_dir(root.0.join("child")).unwrap();
    let output = run_shell(
        &root.0,
        r#"
root=$PWD
(
    readonly PWD
    cd child 2>/dev/null
    printf 'readonly PWD: %s\n' "$?"
    [[ $PWD == "$root" && $OLDPWD == "$root" && $(pwd -P) == "$root/child" ]]
) || exit 1
(
    OLDPWD=unchanged
    readonly OLDPWD
    cd child 2>/dev/null
    printf 'readonly OLDPWD: %s\n' "$?"
    [[ $PWD == "$root/child" && $OLDPWD == unchanged && $(pwd -P) == "$root/child" ]]
) || exit 2
"#,
        b"",
    );
    assert_eq!(output, b"readonly PWD: 1\nreadonly OLDPWD: 1\n");
}

#[test]
fn export_lists_functions_and_rejects_function_assignments() {
    let root = Scratch::new("export-functions");
    let output = run_shell(
        &root.0,
        r#"
export export_sentinel=variable
exported_probe() { printf 'restored\n'; }
plain_probe() { :; }
export -f exported_probe || exit 1
saved=$(export -fp) || exit 3
[[ $saved == *'declare -fx exported_probe'* ]] || exit 4
[[ $saved != *plain_probe* && $saved != *export_sentinel* ]] || exit 5
unset -f exported_probe || exit 6
eval "$saved" || exit 7
exported_probe || exit 8
export -fn exported_probe || exit 9
[[ -z $(export -fp) ]] || exit 10
export -f export_sentinel=incorrect 2>/dev/null
printf '%s <%s>\n' "$?" "$export_sentinel"
"#,
        b"",
    );
    assert_eq!(output, b"restored\n1 <variable>\n");
}

#[test]
fn unset_handles_subscripts_without_losing_array_type_or_evaluating_missing_indices() {
    let root = Scratch::new("unset-indices");
    let output = run_shell(
        &root.0,
        r#"
arr=(one two)
unset 'arr[@]' || exit 1
declare -p arr
arr=(three four)
unset 'arr[*]' || exit 2
declare -p arr
declare -A map=([@]=one [*]=two [other]=keep [drop]=discard)
key=drop
unset 'map[@]' 'map[*]' 'map[$key]' || exit 3
printf '<%s><%s>\n' "${#map[@]}" "${map[other]}"
scalar=value
i=0
unset 'missing[i++]' 'scalar[i++]' || exit 4
printf '<%s><%s>\n' "${scalar-unset}" "$i"
"#,
        b"",
    );
    assert_eq!(
        output,
        b"declare -a arr=()\ndeclare -a arr=()\n<1><keep>\n<unset><1>\n"
    );
}

#[test]
fn directory_stack_indexes_rotate_and_remove_without_losing_state() {
    let root = Scratch::new("directory-stack");
    for path in ["one dir", "two", "three"] {
        fs::create_dir(root.0.join(path)).unwrap();
    }

    let output = run_shell(
        &root.0,
        r#"
start=$PWD
pushd 'one dir' >/dev/null && pushd ../two >/dev/null && pushd ../three >/dev/null || exit 1
[[ $(dirs -l +0) == "$start/three" && $(dirs -l -0) == "$start" ]] || exit 2
pushd -1 >/dev/null || exit 3
[[ $PWD == "$start/one dir" && $(dirs -l +1) == "$start" &&
   $(dirs -l +2) == "$start/three" && $(dirs -l +3) == "$start/two" ]] || exit 4
pushd -n +2 || exit 5
[[ $PWD == "$start/one dir" && $(dirs -l +1) == "$start/two" &&
   $(dirs -l +2) == "$start/one dir" && $(dirs -l +3) == "$start" ]] || exit 6
popd -n -0 >/dev/null || exit 7
[[ $PWD == "$start/one dir" && $(dirs -l -0) == "$start/one dir" ]] || exit 8
before=$(dirs -l -p)
pushd +8 >/dev/null 2>&1
printf 'out-of-range:%s\n' "$?"
[[ $(dirs -l -p) == "$before" ]] || exit 9
rmdir "$start/two" || exit 10
popd +0 >/dev/null 2>&1
printf 'missing-directory:%s\n' "$?"
[[ $PWD == "$start/one dir" && $(dirs -l -p) == "$before" ]] || exit 11
popd -n +0 >/dev/null || exit 12
[[ $PWD == "$start/one dir" && $(dirs -l +1) == "$start/one dir" ]] || exit 13
dirs -c && [[ $(dirs -l) == "$PWD" ]] || exit 14
popd >/dev/null 2>&1
printf 'empty:%s\n' "$?"
"#,
        b"",
    );
    assert_eq!(output, b"out-of-range:1\nmissing-directory:1\nempty:1\n");
}

#[test]
fn mapfile_preserves_control_bytes_in_redirected_input() {
    let root = Scratch::new("mapfile-bytes");
    let output = run_shell(
        &root.0,
        r#"mapfile -t lines && printf '<%s>' "${lines[@]}""#,
        b"a\x03b\n\x04c\nlast\n",
    );
    assert_eq!(output, b"<a\x03b><\x04c><last>");
}

#[test]
fn integer_array_assignments_see_previous_elements_and_evaluate_defaults_once() {
    let root = Scratch::new("integer-array-order");
    let output = run_shell(
        &root.0,
        r#"
i=1
declare -ia a=([i-1]=3 [a+1]='a[0]*2') || exit 1
declare -i n
printf '%s %s %s %s %s\n' "${a[0]}" "${a[4]}" "${n:=i++}" "$n" "$i"
"#,
        b"",
    );
    assert_eq!(output, b"3 6 1 1 2\n");
}

#[test]
fn integer_assignments_evaluate_expanded_expressions_in_shell_scope() {
    let root = Scratch::new("integer-assignments");
    let output = run_shell(
        &root.0,
        r#"
offset=3
declare -i n=010+offset && n+=offset*2 || exit 1
printf 'assigned:%s\n' "$n"
fn() {
    typeset -i n=n+4 || return
    printf 'local:%s\n' "$n"
}
fn && printf 'outer:%s\n' "$n" || exit 2
declare -ia array=('offset+1' [3]='2*offset') || exit 3
array[3]+='1+2' || exit 4
printf 'array:%s\n' "${array[*]}"
declare -i input default
read -r input <<< 'offset+10' && export n='2*offset' || exit 5
mapfile -t -O 1 array <<< 'offset+2' || exit 6
printf 'write:%s:%s:%s:%s\n' "$input" "${default:=offset+1}" "$n" "${array[1]}"
declare -i bad='1/0' 2>/dev/null
printf 'invalid:%s\n' "$?"
declare +i n=offset+1
printf 'untyped:%s\n' "$n"
"#,
        b"",
    );
    assert_eq!(
        output,
        b"assigned:17\nlocal:4\nouter:17\narray:4 9\nwrite:13:4:6:5\ninvalid:1\nuntyped:offset+1\n"
    );
}
