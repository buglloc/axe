use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let parent = Path::new(env!("CARGO_BIN_EXE_axe"))
            .parent()
            .expect("AXE executable has a parent directory");
        Self::new_in(parent, label)
    }

    fn new_in(parent: &Path, label: &str) -> Self {
        let path = parent.join(format!(
            "axe-{label}-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create scratch directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_with_input(command: &mut Command, input: &[u8]) -> std::process::Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn command");
    child
        .stdin
        .take()
        .expect("command stdin is piped")
        .write_all(input)
        .expect("write command input");
    child.wait_with_output().expect("wait for command")
}

fn run_with_input_before_deadline(
    command: &mut Command,
    input: &[u8],
    timeout: std::time::Duration,
) -> std::process::Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn command");
    child
        .stdin
        .take()
        .expect("command stdin is piped")
        .write_all(input)
        .expect("write command input");

    let deadline = std::time::Instant::now() + timeout;
    let timed_out = loop {
        if child.try_wait().expect("poll command").is_some() {
            break false;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            break true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let output = child.wait_with_output().expect("wait for command");
    assert!(
        !timed_out,
        "command exceeded {timeout:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn offline_axe(scratch: &Scratch) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_axe"));
    command
        .env_clear()
        .env("HOME", scratch.path())
        .env("PATH", "/nonexistent")
        .env("AXE_STORE_DIR", scratch.path().join("store"))
        .env("AXE_STORE_URL", "http://127.0.0.1:9")
        .env("AXE_STORE_ADDRESSES", "127.0.0.1");
    command
}

#[test]
fn axe_version_reports_embedded_brush_product_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .arg("--version")
        .output()
        .expect("read AXE version");
    assert!(output.status.success(), "{output:?}");
    let version = std::str::from_utf8(&output.stdout).expect("AXE version is UTF-8");
    assert!(version.ends_with(&format!("; Brush {})\n", brush_shell::PRODUCT_VERSION)));
}

#[test]
fn shell_skips_user_rc_files() {
    let scratch = Scratch::new("prompt-without-rc");
    fs::write(scratch.path().join(".bashrc"), "AXE_RC_GUARD=bashrc\n")
        .expect("write bash rc fixture");
    fs::write(scratch.path().join(".brushrc"), "AXE_RC_GUARD=brushrc\n")
        .expect("write brush rc fixture");

    let output = run_with_input(
        offline_axe(&scratch)
            .env("TERM", "dumb")
            .args(["--no-config", "-is", "--", "--norc"]),
        b"printf 'rc=<%s> arg=<%s>\\n' \"${AXE_RC_GUARD-unset}\" \"$1\"; exit\n",
    );

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("rc=<unset> arg=<--norc>"),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn shell_script_open_errors_have_distinct_statuses() {
    let scratch = Scratch::new("script-open");
    for (script, status) in [("./missing", 127), ("./", 126)] {
        let output = offline_axe(&scratch)
            .env("AXE_STORE_MODE", "off")
            .current_dir(scratch.path())
            .args(["--no-config", script])
            .output()
            .expect("invoke script");
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains(script));
    }
}

#[cfg(unix)]
#[test]
fn shell_handles_non_utf8_at_startup_without_rewriting_bytes() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};

    let scratch = Scratch::new("shell-bytes");
    let bytes = OsStr::from_bytes(b"bad\xff");
    let output = offline_axe(&scratch)
        .env("AXE_STORE_MODE", "off")
        .args(["-c", "echo should-not-run", "name"])
        .arg(bytes)
        .output()
        .expect("pass non-UTF-8 argument");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("UTF-8"));

    let output = offline_axe(&scratch)
        .env("AXE_STORE_MODE", "off")
        .args(["--applet", "printf", "%s"])
        .arg(bytes)
        .output()
        .expect("pass non-UTF-8 argument directly to an applet");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, bytes.as_bytes());

    let output = offline_axe(&scratch)
        .env("AXE_STORE_MODE", "off")
        .env(bytes, "ignored")
        .env("BAD_VALUE", bytes)
        .env("GOOD_VALUE", "intact")
        .args([
            "-c",
            "printf '%s:%s' \"${BAD_VALUE-unset}\" \"$GOOD_VALUE\"",
        ])
        .output()
        .expect("inherit environment");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"unset:intact");
}

#[test]
fn positional_applet_dispatch_accepts_optional_separator() {
    for args in [
        &["printf", "--", "%s\\n", "positional"][..],
        &["printf", "%s\\n", "positional"][..],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_axe"))
            .args(args)
            .output()
            .expect("run positional applet");

        assert!(output.status.success());
        assert_eq!(output.stdout, b"positional\n");
    }
}

#[test]
fn bundled_direct_dispatch_does_not_initialize_store() {
    use std::io;
    use std::net::TcpListener;

    let scratch = Scratch::new("bundled-without-store");
    let store = scratch.path().join("store");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind Store probe");
    listener
        .set_nonblocking(true)
        .expect("make Store probe nonblocking");
    let address = listener.local_addr().expect("read Store probe address");

    for args in [&["--applet", "true"][..], &["true"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_axe"))
            .env_clear()
            .env("HOME", scratch.path())
            .env("PATH", "/nonexistent")
            .env("AXE_STORE_DIR", &store)
            .env("AXE_STORE_URL", format!("http://{address}"))
            .env("AXE_STORE_ADDRESSES", "127.0.0.1")
            .args(args)
            .output()
            .expect("run bundled applet");
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    assert!(!store.exists(), "bundled applet initialized Store storage");
    assert!(matches!(
        listener.accept(),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock
    ));
}

#[test]
fn clean_tools_removes_only_current_metadata_namespace() {
    let scratch = Scratch::new("clean-tools");
    let store = scratch.path().join("store");
    let metadata = store.join("metadata");

    // Failed refreshes persist backoff under the actual namespace for each Store URL.
    offline_axe(&scratch)
        .arg("refresh-tools")
        .output()
        .expect("initialize current Store metadata");
    let namespace = fs::read_dir(&metadata)
        .expect("read current metadata namespace")
        .next()
        .expect("current namespace exists")
        .expect("read current namespace")
        .path();
    fs::create_dir_all(namespace.join("index")).expect("create current Index cache");
    fs::write(namespace.join("index/content"), b"index").expect("write current Index cache");

    offline_axe(&scratch)
        .env("AXE_STORE_URL", "http://127.0.0.1:9/other-edition")
        .arg("refresh-tools")
        .output()
        .expect("initialize other Store metadata");
    let namespaces: Vec<_> = fs::read_dir(&metadata)
        .expect("read Store metadata namespaces")
        .map(|entry| entry.expect("read metadata namespace").path())
        .collect();
    assert_eq!(namespaces.len(), 2, "expected two Store namespaces");
    let other_namespace = namespaces
        .into_iter()
        .find(|path| path != &namespace)
        .expect("other Store namespace exists");
    fs::create_dir_all(other_namespace.join("index")).expect("create other Index cache");
    fs::write(other_namespace.join("index/content"), b"other index")
        .expect("write other Index cache");

    for (directory, name, content) in [
        ("objects", "object", b"object".as_slice()),
        ("unpacked", "artifact", b"artifact".as_slice()),
        ("locks", "lock", b"lock".as_slice()),
    ] {
        fs::create_dir_all(store.join(directory)).expect("create shared cache");
        fs::write(store.join(directory).join(name), content).expect("write shared cache");
    }

    let output = offline_axe(&scratch)
        .arg("clean-tools")
        .output()
        .expect("run clean-tools");

    assert!(
        output.status.success(),
        "clean-tools stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("clean-tools output is UTF-8");
    assert_eq!(
        stdout,
        format!("{}\nclean-tools: cleaned 1 cache root\n", store.display())
    );
    assert!(!namespace.exists());
    assert_eq!(
        fs::read(other_namespace.join("index/content")).expect("other edition survives"),
        b"other index"
    );
    for (directory, name, content) in [
        ("objects", "object", b"object".as_slice()),
        ("unpacked", "artifact", b"artifact".as_slice()),
        ("locks", "lock", b"lock".as_slice()),
    ] {
        assert_eq!(
            fs::read(store.join(directory).join(name)).expect("shared cache survives"),
            content
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn unresolved_current_identity_uses_numeric_fallbacks() {
    const CHILD: &str = "AXE_TEST_UNRESOLVED_IDENTITY_CHILD";
    const AXE_EXECUTABLE: &str = "AXE_TEST_UNRESOLVED_IDENTITY_EXECUTABLE";
    const TEST_NAME: &str = "unresolved_current_identity_uses_numeric_fallbacks";
    use std::ffi::{CStr, CString};
    use std::os::unix::ffi::OsStrExt as _;

    fn bind_identity_file(source: &CStr, target: &CStr) {
        // SAFETY: source and target are NUL-terminated and live through the
        // call. The test child owns its mount namespace.
        let result = unsafe {
            libc::mount(
                source.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                libc::MS_BIND,
                std::ptr::null::<libc::c_void>(),
            )
        };
        assert_eq!(
            result,
            0,
            "bind {} over {}: {}",
            source.to_string_lossy(),
            target.to_string_lossy(),
            std::io::Error::last_os_error()
        );
    }

    fn current_groups() -> Vec<libc::gid_t> {
        // SAFETY: a zero count queries the number of supplementary groups
        // without dereferencing the null pointer.
        let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
        assert!(
            count >= 0,
            "query groups: {}",
            std::io::Error::last_os_error()
        );
        let mut groups = vec![0; count as usize];
        if count > 0 {
            // SAFETY: groups contains count initialized gid_t entries.
            let actual = unsafe { libc::getgroups(count, groups.as_mut_ptr()) };
            assert_eq!(
                actual,
                count,
                "read groups: {}",
                std::io::Error::last_os_error()
            );
        }
        groups
    }

    fn primary_first(mut groups: Vec<libc::gid_t>) -> Vec<libc::gid_t> {
        if let Some(index) = groups.iter().position(|&gid| gid == 0) {
            groups[..=index].rotate_right(1);
        } else {
            groups.insert(0, 0);
        }
        groups
    }

    fn isolated_axe(executable: &Path) -> Command {
        let mut command = Command::new(executable);
        command
            .env_clear()
            .env("HOME", "/tmp")
            .env("PATH", "/nonexistent")
            .env("AXE_STORE_MODE", "off")
            .env("AXE_STORE_DIR", "/tmp/axe-unresolved-identity")
            .env("AXE_STORE_URL", "http://127.0.0.1:9")
            .env("AXE_STORE_ADDRESSES", "127.0.0.1");
        command
    }

    if std::env::var_os(CHILD).is_some() {
        let nss = Scratch::new("identity-nss");
        let nsswitch = nss.path().join("nsswitch.conf");
        fs::write(&nsswitch, b"passwd: files\ngroup: files\n")
            .expect("write files-only NSS policy");
        let nsswitch =
            CString::new(nsswitch.as_os_str().as_bytes()).expect("NSS policy path contains no NUL");
        bind_identity_file(&nsswitch, c"/etc/nsswitch.conf");
        bind_identity_file(c"/dev/null", c"/etc/passwd");
        bind_identity_file(c"/dev/null", c"/etc/group");

        // glibc can consult a host nscd socket under /run even with a
        // files-only NSS policy. Hide it inside the child's mount namespace
        // so the empty passwd/group files actually control name lookup.
        // SAFETY: all strings are static and NUL-terminated. The test child
        // owns its mount namespace, so this does not alter the host /run.
        let result = unsafe {
            libc::mount(
                c"tmpfs".as_ptr(),
                c"/run".as_ptr(),
                c"tmpfs".as_ptr(),
                libc::MS_NOSUID | libc::MS_NODEV,
                c"mode=700".as_ptr().cast(),
            )
        };
        assert_eq!(
            result,
            0,
            "hide host NSS sockets: {}",
            std::io::Error::last_os_error()
        );

        // --map-root-user maps our primary IDs, but supplementary host groups
        // can survive as unmapped IDs (usually 65534). Read the kernel's
        // groups rather than assuming it cleared them.
        let groups = primary_first(current_groups());
        let group_ids = groups
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        let listed_groups = groups
            .iter()
            .map(|gid| format!("{gid}({gid})"))
            .collect::<Vec<_>>()
            .join(",");
        let executable = std::env::var_os(AXE_EXECUTABLE).expect("AXE path is inherited");
        let executable = Path::new(&executable);
        for (args, expected) in [
            (
                &["id"][..],
                format!("uid=0(0) gid=0(0) groups={listed_groups}\n"),
            ),
            (&["id", "-un"][..], "0\n".to_owned()),
            (&["id", "-Gn"][..], format!("{group_ids}\n")),
            (&["groups"][..], format!("{group_ids}\n")),
        ] {
            let output = isolated_axe(executable)
                .args(args)
                .output()
                .expect("run identity applet");
            assert!(
                output.status.success(),
                "{args:?} stderr: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(output.stdout, expected.as_bytes(), "{args:?}");
            assert_eq!(output.stderr, b"", "{args:?} emitted a diagnostic");
        }

        let mut shell_groups = groups;
        shell_groups.sort_unstable();
        shell_groups.dedup();
        let shell_group_ids = shell_groups
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        let output = isolated_axe(executable)
            .env("PS1", r"\u")
            .args([
                "--no-config",
                "--norc",
                "--noprofile",
                "-c",
                r#"printf "%s\n%s\n" "${PS1@P}" "${GROUPS[*]}""#,
            ])
            .output()
            .expect("expand prompt without a resolvable username");
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.stdout, format!("0\n{shell_group_ids}\n").as_bytes());
        assert_eq!(output.stderr, b"");
        return;
    }

    let test_binary = std::env::current_exe().expect("locate smoke test binary");
    let axe = PathBuf::from(env!("CARGO_BIN_EXE_axe"))
        .canonicalize()
        .expect("canonicalize AXE executable");
    let output = Command::new("unshare")
        .args(["--user", "--map-root-user", "--mount", "--fork", "--"])
        .arg(test_binary)
        .args(["--exact", TEST_NAME, "--nocapture"])
        .env(CHILD, "1")
        .env(AXE_EXECUTABLE, axe)
        .output()
        .expect("start isolated identity test");
    if !output.status.success()
        && String::from_utf8_lossy(&output.stderr).contains("Operation not permitted")
    {
        eprintln!(
            "unresolved identity proof skipped: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        return;
    }
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn mount_bind_remount_toggles_read_only_and_keeps_other_flags() {
    let scratch = Scratch::new("mount-remount");
    let root = scratch.path().canonicalize().expect("canonicalize scratch");
    let mut root_env = std::ffi::OsString::from("ROOT=");
    root_env.push(&root);
    // `env -i` runs after `unshare` resolved through the caller's PATH, so
    // AXE itself sees an empty environment and has no host tools.
    let output = Command::new("unshare")
        .args(["--user", "--map-root-user", "--mount", "--"])
        .args([
            "env",
            "-i",
            "HOME=/tmp",
            "PATH=/nonexistent",
            "AXE_STORE_MODE=off",
        ])
        .arg(root_env)
        .arg(env!("CARGO_BIN_EXE_axe"))
        .args([
            "-c",
            r#"set -e
mount -t tmpfs -o nosuid,nodev,size=1m tmpfs "$ROOT"
mkdir "$ROOT/src" "$ROOT/dst"
mount --bind "$ROOT/src" "$ROOT/dst"
mount -o remount,bind,ro "$ROOT/dst"
mount -t tmpfs
if touch "$ROOT/dst/blocked" 2>/dev/null; then exit 3; fi
mount -o remount,bind,rw "$ROOT/dst"
touch "$ROOT/dst/allowed"
mount -t tmpfs
if mount -t tmpfs -o bogusopt=1 t "$ROOT/src"; then exit 4; fi"#,
        ])
        .output()
        .expect("start isolated mount test");
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() && stderr.contains("unshare") {
        eprintln!("mount remount proof skipped: {}", stderr.trim());
        return;
    }
    assert!(output.status.success(), "stderr: {stderr}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mounted = format!(" on {}/dst type tmpfs (", root.display());
    let states: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.split_once(&mounted).map(|(_, options)| options))
        .collect();
    assert_eq!(states.len(), 2, "stdout: {stdout}");
    assert!(states[0].starts_with("ro,nosuid,nodev,"), "{}", states[0]);
    assert!(states[1].starts_with("rw,nosuid,nodev,"), "{}", states[1]);
    assert!(
        stderr.contains("fsconfig() failed: tmpfs: Unknown parameter 'bogusopt'."),
        "kernel option error must be reported: {stderr}"
    );
}

#[test]
fn store_mode_off_omits_store_commands_without_network_or_storage() {
    use std::io;
    use std::net::TcpListener;

    let scratch = Scratch::new("store-off");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind Store probe");
    listener
        .set_nonblocking(true)
        .expect("make Store probe nonblocking");
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", scratch.path())
        .env("PATH", "/nonexistent")
        .env("AXE_STORE_MODE", "off")
        .env("AXE_STORE_DIR", scratch.path().join("store"))
        .env(
            "AXE_STORE_URL",
            format!(
                "http://{}",
                listener.local_addr().expect("read probe address")
            ),
        )
        .env("AXE_STORE_ADDRESSES", "127.0.0.1")
        .arg("commands")
        .output()
        .expect("list commands with Store disabled");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let inventory: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("commands output is JSON");
    assert!(
        inventory["commands"]
            .as_array()
            .expect("commands is an array")
            .iter()
            .all(|command| command["source"] != "store")
    );
    let list = offline_axe(&scratch)
        .env("AXE_STORE_MODE", "off")
        .arg("--list")
        .output()
        .expect("list command names with Store disabled");
    assert!(list.status.success(), "{list:?}");
    let list = std::str::from_utf8(&list.stdout).expect("command names are UTF-8");
    let names: Vec<_> = inventory["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|command| command["name"].as_str().unwrap())
        .collect();
    assert_eq!(list.lines().collect::<Vec<_>>(), names);
    assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
    let lookup = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", scratch.path())
        .env("PATH", "/nonexistent")
        .env("AXE_STORE_MODE", "off")
        .env("AXE_STORE_DIR", scratch.path().join("store"))
        .env(
            "AXE_STORE_URL",
            format!(
                "http://{}",
                listener.local_addr().expect("read probe address")
            ),
        )
        .env("AXE_STORE_ADDRESSES", "127.0.0.1")
        .args(["commands", "yq"])
        .output()
        .expect("look up Store command with Store disabled");
    assert_eq!(lookup.status.code(), Some(127));
    let lookup: serde_json::Value =
        serde_json::from_slice(&lookup.stdout).expect("command lookup is JSON");
    assert_eq!(
        lookup["error"],
        serde_json::json!({
            "kind": "unknown_command",
            "name": "yq",
            "store_mode": "off",
            "store_registry": "disabled",
        })
    );
    assert!(
        !scratch.path().join("store").exists(),
        "off mode initialized Store storage"
    );
    assert!(matches!(
        listener.accept(),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock
    ));
}

#[test]
fn http_applet_returns_structured_http_error_response() {
    use std::io::{BufRead, BufReader, Read as _};
    use std::net::TcpListener;

    let scratch = Scratch::new("http-applet");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind HTTP server");
    let address = listener.local_addr().expect("read HTTP server address");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept HTTP request");
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .expect("set HTTP read timeout");
        let mut reader = BufReader::new(stream.try_clone().expect("clone HTTP stream"));
        let mut request_line = String::new();
        reader
            .read_line(&mut request_line)
            .expect("read HTTP request line");
        assert_eq!(request_line, "POST /probe HTTP/1.1\r\n");

        let mut content_length = None;
        let mut saw_agent_header = false;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("read HTTP header");
            if line == "\r\n" {
                break;
            }
            let (name, value) = line.trim_end().split_once(':').expect("valid HTTP header");
            if name.eq_ignore_ascii_case("content-length") {
                content_length = Some(value.trim().parse::<usize>().expect("numeric body length"));
            }
            if name.eq_ignore_ascii_case("x-agent") {
                saw_agent_header = value.trim() == "probe";
            }
        }
        assert!(saw_agent_header, "custom request header was not sent");

        let mut body = vec![0; content_length.expect("request has Content-Length")];
        reader
            .read_exact(&mut body)
            .expect("read HTTP request body");
        assert_eq!(body, b"request");

        stream
            .write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Type: application/octet-stream\r\nContent-Length: 6\r\nX-Trace: local\r\nConnection: close\r\n\r\n\0\xffbody",
            )
            .expect("write HTTP response");
    });

    let request_url = format!("http://user:secret@{address}/probe");
    let output = offline_axe(&scratch)
        .args([
            "--applet",
            "http",
            "--",
            "--max-bytes",
            "6",
            "-H",
            "X-Agent: probe",
            "-d",
            "request",
            &request_url,
        ])
        .output()
        .expect("run HTTP applet");
    server.join().expect("HTTP server completed");

    assert!(output.status.success());
    assert_eq!(output.stderr, b"");
    let document: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("HTTP output is JSON");
    assert_eq!(document["schema"], "axe_http");
    assert_eq!(document["schema_version"], 1);
    assert_eq!(document["request"]["method"], "POST");
    assert_eq!(
        document["request"]["url"],
        format!("http://user:[REDACTED]@{address}/probe")
    );
    assert_eq!(document["response"]["status"], 404);
    assert_eq!(
        document["response"]["url"],
        format!("http://user:[REDACTED]@{address}/probe")
    );
    assert_eq!(document["response"]["redirects"], serde_json::json!([]));
    assert_eq!(document["response"]["body"]["encoding"], "base64");
    assert_eq!(document["response"]["body"]["data"], "AP9ib2R5");
}

#[test]
fn http_applet_preserves_metadata_when_response_exceeds_limit() {
    use std::net::TcpListener;

    let scratch = Scratch::new("http-applet-limit");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind HTTP server");
    let address = listener.local_addr().expect("read HTTP server address");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept HTTP request");
        stream
            .write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Type: application/octet-stream\r\nContent-Length: 6\r\nX-Trace: preserved\r\nConnection: close\r\n\r\n\0\xffbody",
            )
            .expect("write oversized HTTP response");
    });

    let output = offline_axe(&scratch)
        .args([
            "--applet",
            "http",
            "--",
            "--max-bytes",
            "5",
            &format!("http://{address}/oversized"),
        ])
        .output()
        .expect("run bounded HTTP applet");
    server.join().expect("HTTP server completed");

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stderr, b"");
    let document: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("HTTP error output is JSON");
    assert_eq!(document["error"]["kind"], "response_too_large");
    assert_eq!(document["error"]["limit_bytes"], 5);
    assert_eq!(document["error"]["received_at_least_bytes"], 6);
    assert_eq!(document["response"]["status"], 404);
    assert_eq!(
        document["response"]["url"],
        format!("http://{address}/oversized")
    );
    assert!(
        document["response"]["headers"]
            .as_array()
            .expect("headers are an array")
            .iter()
            .any(|header| header["name"] == "x-trace" && header["data"] == "preserved")
    );
    assert!(document["response"].get("body").is_none());
}

#[test]
fn http_applet_reports_unsupported_extension_method_before_network() {
    let scratch = Scratch::new("http-applet-method");
    let output = offline_axe(&scratch)
        .args([
            "--applet",
            "http",
            "--",
            "-X",
            "PROPFIND",
            "http://127.0.0.1:9/",
        ])
        .output()
        .expect("run HTTP applet with extension method");

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stderr, b"");
    let document: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("HTTP error output is JSON");
    assert_eq!(document["request"]["method"], "PROPFIND");
    assert_eq!(document["error"]["kind"], "unsupported_method");
}

#[test]
fn http_applet_resolves_location_and_explains_unreplayable_redirect() {
    use std::io::{BufRead, BufReader, Read as _};
    use std::net::TcpListener;

    let scratch = Scratch::new("http-applet-redirect");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind HTTP server");
    let address = listener.local_addr().expect("read HTTP server address");
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().expect("accept HTTP request");
            let mut reader = BufReader::new(stream.try_clone().expect("clone HTTP stream"));
            let mut request_line = String::new();
            reader
                .read_line(&mut request_line)
                .expect("read HTTP request line");
            assert_eq!(request_line, "POST /nested/start HTTP/1.1\r\n");

            let mut content_length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).expect("read HTTP header");
                if line == "\r\n" {
                    break;
                }
                let (name, value) = line.trim_end().split_once(':').expect("valid HTTP header");
                if name.eq_ignore_ascii_case("content-length") {
                    content_length = value.trim().parse::<usize>().expect("numeric body length");
                }
            }
            let mut body = vec![0; content_length];
            reader
                .read_exact(&mut body)
                .expect("read HTTP request body");
            assert_eq!(body, b"payload");

            stream
                .write_all(
                    b"HTTP/1.1 307 Temporary Redirect\r\nLocation: ../final?step=1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .expect("write redirect response");
        }
    });

    let request_url = format!("http://{address}/nested/start");
    let first = offline_axe(&scratch)
        .args(["--applet", "http", "--", "-d", "payload", &request_url])
        .output()
        .expect("inspect redirect without following");
    assert!(first.status.success());
    let first_document: serde_json::Value =
        serde_json::from_slice(&first.stdout).expect("HTTP response is JSON");
    assert_eq!(first_document["response"]["status"], 307);
    assert_eq!(
        first_document["response"]["resolved_location"],
        format!("http://{address}/final?step=1")
    );

    let followed = offline_axe(&scratch)
        .args([
            "--applet",
            "http",
            "--",
            "-L",
            "-d",
            "payload",
            &request_url,
        ])
        .output()
        .expect("run redirecting HTTP applet");
    server.join().expect("HTTP server completed");

    assert_eq!(followed.status.code(), Some(1));
    assert_eq!(followed.stderr, b"");
    let error: serde_json::Value =
        serde_json::from_slice(&followed.stdout).expect("HTTP error output is JSON");
    assert_eq!(error["error"]["kind"], "redirect_replay_unsupported");
}

#[cfg(unix)]
#[test]
fn store_mode_cache_only_uses_path_without_network() {
    use std::io;
    use std::net::TcpListener;

    let scratch = Scratch::new("store-cache-only");
    let bin = scratch.path().join("bin");
    fs::create_dir(&bin).expect("create PATH directory");
    let source = scratch.path().join("fallback.c");
    fs::write(
        &source,
        b"#include <stdio.h>\nint main(int argc, char **argv) { if (argc != 2) return 2; printf(\"path:%s\\n\", argv[1]); return 0; }\n",
    )
    .expect("write PATH fallback source");
    let external = bin.join("curl");
    let compiled = Command::new("cc")
        .arg("-Os")
        .arg(&source)
        .arg("-o")
        .arg(&external)
        .status()
        .expect("compile PATH fallback");
    assert!(compiled.success(), "compile PATH fallback");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind Store probe");
    listener
        .set_nonblocking(true)
        .expect("make Store probe nonblocking");

    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", scratch.path())
        .env("PATH", &bin)
        .env("AXE_STORE_MODE", "cache-only")
        .env("AXE_STORE_DIR", scratch.path().join("store"))
        .env(
            "AXE_STORE_URL",
            format!(
                "http://{}",
                listener.local_addr().expect("read probe address")
            ),
        )
        .env("AXE_STORE_ADDRESSES", "127.0.0.1")
        .args(["--norc", "--noprofile", "-c", "curl sentinel"])
        .output()
        .expect("run cache-only Store command");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"path:sentinel\n");
    assert!(matches!(
        listener.accept(),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock
    ));
}

#[cfg(unix)]
#[test]
fn applet_basename_dispatches_busybox_style() {
    let scratch = Scratch::new("argv0");
    let applet = scratch.path().join("printf");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_axe"), &applet).expect("create applet symlink");

    let output = Command::new(applet)
        .args(["%s\\n", "argv0"])
        .output()
        .expect("run applet symlink");

    assert!(output.status.success());
    assert_eq!(output.stdout, b"argv0\n");
}

#[cfg(unix)]
#[test]
fn bracket_applet_checks_the_closing_bracket_on_every_entry_route() {
    let scratch = Scratch::new("bracket");
    let link = scratch.path().join("[");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_axe"), &link).expect("link bracket applet");
    for (binary, prefix) in [
        (Path::new(env!("CARGO_BIN_EXE_axe")), &["["][..]),
        (Path::new(env!("CARGO_BIN_EXE_axe")), &["--applet", "["]),
        (
            Path::new(env!("CARGO_BIN_EXE_axe")),
            &["--invoke-bundled", "["],
        ),
        (link.as_path(), &[]),
    ] {
        for (expression, expected) in [
            (&["x", "]"][..], 0),
            (&["", "]"][..], 1),
            (&["x"][..], 2),
            (&["--help"][..], 0),
            (&["--version"][..], 0),
        ] {
            let output = Command::new(binary)
                .env("AXE_STORE_MODE", "off")
                .args(prefix)
                .args(expression)
                .output()
                .expect("run bracket applet");
            assert_eq!(
                output.status.code(),
                Some(expected),
                "{prefix:?} {expression:?}: {output:?}"
            );
        }
    }
}

#[test]
fn applet_links_answer_help_version_and_list_themselves() {
    const AXE_BANNER: &str = "AXE — Assume nothing";
    let scratch = Scratch::new("argv0-help");
    let run = |name: &str, arg: &str| {
        let link = scratch.path().join(name);
        if !link.exists() {
            std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_axe"), &link)
                .expect("create applet symlink");
        }
        Command::new(&link)
            .arg(arg)
            .env("AXE_STORE_MODE", "off")
            .output()
            .expect("run applet symlink")
    };

    for applet in ["ls", "grep", "tar"] {
        let help = run(applet, "--help");
        let stdout = String::from_utf8_lossy(&help.stdout);
        assert!(help.status.success(), "{applet} --help: {help:?}");
        assert!(
            !stdout.contains(AXE_BANNER),
            "{applet} --help printed AXE help"
        );

        let version = run(applet, "--version");
        assert!(version.status.success(), "{applet} --version: {version:?}");
        assert!(
            !String::from_utf8_lossy(&version.stdout).starts_with("axe "),
            "{applet} --version printed the AXE version"
        );
    }
    // `ls` rejects `--list`; AXE must not answer with its command inventory.
    assert!(!run("ls", "--list").status.success());

    // A renamed AXE binary that names no applet still prints AXE's own help.
    let renamed = run("axe-renamed", "--help");
    assert!(String::from_utf8_lossy(&renamed.stdout).contains(AXE_BANNER));
}

#[cfg(unix)]
#[test]
fn env_signal_options_do_not_read_child_arguments() {
    use std::os::unix::process::ExitStatusExt;

    let run = |options: &[&str], operand| {
        Command::new(env!("CARGO_BIN_EXE_axe"))
            .env("AXE_STORE_MODE", "off")
            .arg("env")
            .args(options)
            .args([
                "/bin/sh",
                "-c",
                "kill -TERM \"$$\"; printf '%s\\n' \"$1\"",
                "sh",
                operand,
            ])
            .output()
            .expect("run child with env signal options")
    };
    for operand in ["regular", "--ignore-signal"] {
        let output = run(
            &[
                "--ignore-signal=TERM",
                "--default-signal=TERM",
                "--ignore-signal=",
            ],
            operand,
        );
        assert_eq!(output.status.signal(), Some(libc::SIGTERM), "{output:?}");
        assert!(output.stdout.is_empty());
    }
    let output = run(&["--ignore-signal", "--ignore-signal="], "--ignore-signal");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"--ignore-signal\n");
}

#[test]
fn bundled_pipeline_and_recursive_xargs_work_without_path() {
    let scratch = Scratch::new("empty-path");
    fs::create_dir(scratch.path().join("directory")).expect("create fixture directory");
    fs::write(
        scratch.path().join("directory/data.txt"),
        b"pattern\nother\n",
    )
    .expect("write grep fixture");

    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .current_dir(scratch.path())
        .env_clear()
        .env("HOME", scratch.path())
        .env("PATH", "/nonexistent")
        .args([
            "--norc",
            "--noprofile",
            "-c",
            "printf 'b\\na\\n' | sort; find . -type f | xargs grep -nH pattern; tar -czf archive.tar.gz directory",
        ])
        .output()
        .expect("run shell smoke scenario");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "a\nb\n./directory/data.txt:1:pattern\n"
    );
    assert!(scratch.path().join("archive.tar.gz").is_file());

    let archive = Command::new(env!("CARGO_BIN_EXE_axe"))
        .current_dir(scratch.path())
        .args(["--applet", "tar", "--", "-tzf", "archive.tar.gz"])
        .output()
        .expect("list generated archive");
    assert!(
        archive.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&archive.stderr)
    );
    assert!(
        String::from_utf8_lossy(&archive.stdout)
            .lines()
            .any(|path| path == "directory/data.txt"),
        "archive listing: {}",
        String::from_utf8_lossy(&archive.stdout)
    );
}

#[test]
fn env_quotes_env0_entries_like_assignments() {
    let scratch = Scratch::new("env0-quoting");
    for (options, terminator) in [(&[][..], b'\n'), (&["--null"][..], 0)] {
        let command = || {
            let mut command = offline_axe(&scratch);
            command
                .env("AXE_STORE_MODE", "off")
                .args(["env", "-i", "--quoting-style=shell-always"])
                .args(options);
            command
        };
        let ordinary = command()
            .arg("VALUE=x y=z")
            .output()
            .expect("print assignment");
        let from_file = run_with_input(command().arg("--env0-from=-"), b"VALUE=x y=z\0");
        assert!(ordinary.status.success(), "{ordinary:?}");
        assert!(from_file.status.success(), "{from_file:?}");
        let mut expected = b"'VALUE'='x y=z'".to_vec();
        expected.push(terminator);
        assert_eq!(ordinary.stdout, expected);
        assert_eq!(from_file.stdout, expected);
    }
}

#[test]
fn tar_extracts_relative_archive_after_changing_directory() {
    let scratch = Scratch::new("tar-directory");
    let source = scratch.path().join("source");
    let destination = scratch.path().join("destination");
    fs::create_dir(&source).expect("create tar source");
    fs::create_dir(&destination).expect("create tar destination");
    fs::write(source.join("data.txt"), b"payload").expect("write tar fixture");

    let create = Command::new(env!("CARGO_BIN_EXE_axe"))
        .current_dir(scratch.path())
        .args(["--applet", "tar", "--", "-cf", "archive.tar", "source"])
        .output()
        .expect("create archive");
    assert!(
        create.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&create.stderr)
    );

    let extract = Command::new(env!("CARGO_BIN_EXE_axe"))
        .current_dir(scratch.path())
        .args([
            "--applet",
            "tar",
            "--",
            "-C",
            "destination",
            "-xf",
            "archive.tar",
        ])
        .output()
        .expect("extract archive");
    assert!(
        extract.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&extract.stderr)
    );
    assert_eq!(
        fs::read(destination.join("source/data.txt")).expect("read extracted file"),
        b"payload"
    );
}

#[test]
fn child_spawning_applets_resolve_bundled_commands_without_path() {
    let scratch = Scratch::new("child-resolver");
    fs::write(scratch.path().join("data"), b"").expect("write find fixture");

    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .current_dir(scratch.path())
        .env_clear()
        .env("HOME", scratch.path())
        .env("PATH", "/nonexistent")
        .args([
            "--norc",
            "--noprofile",
            "-c",
            "timeout 0.01 sleep 1; printf 'timeout=%s\\n' \"$?\"; find . -name data -exec printf 'found:%s\\n' {} \\;",
        ])
        .output()
        .expect("run child resolver scenario");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"timeout=124\nfound:./data\n");
}

#[test]
fn shell_reads_complete_multiline_program_from_piped_stdin() {
    let scratch = Scratch::new("multiline-shell-input");
    let output = run_with_input(
        offline_axe(&scratch).args(["--no-config", "--norc", "--noprofile"]),
        b"if true\nthen\n  printf 'complete\\n'\nfi\n",
    );

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"complete\n");
    assert_eq!(output.stderr, b"");
}

#[test]
fn shell_preserves_utf8_reads_and_empty_ifs_fields() {
    let scratch = Scratch::new("utf8-shell-read");
    let output = run_with_input(
        offline_axe(&scratch).args([
            "--no-config",
            "--norc",
            "--noprofile",
            "-c",
            "read value; IFS=:; fields=a::b; set -- $fields; printf 'value=<%s>\\n' \"$value\"; printf 'field=<%s>\\n' \"$@\"",
        ]),
        "é\n".as_bytes(),
    );

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        "value=<é>\nfield=<a>\nfield=<>\nfield=<b>\n".as_bytes()
    );
    assert_eq!(output.stderr, b"");
}

#[test]
fn shell_preserves_literal_heredoc_content_and_padded_braces() {
    let scratch = Scratch::new("shell-parser-regressions");
    let output = offline_axe(&scratch)
        .args([
            "--no-config",
            "--norc",
            "--noprofile",
            "-c",
            "printf '%s\\n' \"$(cat <<'EOF'\na (b's c) `echo SHOULD_NOT_EXECUTE >&2` d's\nEOF\n)\"; printf '<%s>\\n' {01..03}",
        ])
        .output()
        .expect("run shell parser scenario");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        b"a (b's c) `echo SHOULD_NOT_EXECUTE >&2` d's\n<01>\n<02>\n<03>\n"
    );
    assert_eq!(output.stderr, b"");
}

#[test]
fn shell_isolates_pipeline_exit_and_errors_from_parent() {
    let scratch = Scratch::new("shell-pipeline-isolation");

    for (script, expected_stdout, expected_error) in [
        (
            "echo x | exit 3; printf 'exit=%s\\nAXE_PARENT_CONTINUED\\n' \"$?\"",
            "exit=3\nAXE_PARENT_CONTINUED\n",
            None,
        ),
        (
            "set -o pipefail; echo ${AXE_PIPELINE_UNSET?pipeline-error} | cat; printf 'expansion=%s\\nAXE_PARENT_CONTINUED\\n' \"$?\"",
            "expansion=1\nAXE_PARENT_CONTINUED\n",
            Some("pipeline-error"),
        ),
        (
            "cd /nonexistent 2>/dev/null | true; printf 'builtin=%s\\nAXE_PARENT_CONTINUED\\n' \"$?\"",
            "builtin=0\nAXE_PARENT_CONTINUED\n",
            None,
        ),
        (
            "true | eval 'echo ${AXE_PIPELINE_UNSET?pipeline-error}'; printf 'eval=%s\\nAXE_PARENT_CONTINUED\\n' \"$?\"",
            "eval=1\nAXE_PARENT_CONTINUED\n",
            Some("pipeline-error"),
        ),
    ] {
        let output = run_with_input_before_deadline(
            offline_axe(&scratch).args(["--no-config", "--norc", "--noprofile", "-c", script]),
            b"",
            std::time::Duration::from_secs(5),
        );

        assert!(
            output.status.success(),
            "{script}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.stdout, expected_stdout.as_bytes(), "{script}");

        if let Some(expected_error) = expected_error {
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(expected_error),
                "{script}\nstderr: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        } else {
            assert_eq!(output.stderr, b"", "{script}");
        }
    }
}

#[test]
fn shell_printf_and_large_redirection_prefix_terminate() {
    let scratch = Scratch::new("shell-termination-regressions");
    let output = run_with_input_before_deadline(
        offline_axe(&scratch).args([
            "--no-config",
            "--norc",
            "--noprofile",
            "-c",
            "printf 'foo' ignored extra; printf '\\n'; echo 999999999999999999999999999999999999999999999999999999>&1",
        ]),
        b"",
        std::time::Duration::from_secs(5),
    );

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        b"foo\n999999999999999999999999999999999999999999999999999999\n"
    );
    assert_eq!(output.stderr, b"");
}

#[test]
fn shell_accepts_options_between_c_and_command() {
    let scratch = Scratch::new("shell-c-options");
    let output = offline_axe(&scratch)
        .args([
            "--no-config",
            "--norc",
            "--noprofile",
            "-c",
            "-u",
            "case $- in *u*) printf 'nounset\\n';; *) exit 9;; esac",
        ])
        .output()
        .expect("run shell command with nounset option");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"nounset\n");
    assert_eq!(output.stderr, b"");
}

#[cfg(unix)]
#[test]
fn shell_distinguishes_non_executable_and_missing_path_commands() {
    use std::os::unix::fs::PermissionsExt as _;

    let scratch = Scratch::new("shell-non-executable");
    let bin = scratch.path().join("bin");
    fs::create_dir(&bin).expect("create PATH directory");
    let candidate = bin.join("blocked");
    fs::write(&candidate, b"#!/bin/sh\nprintf 'unexpected\\n'\n").expect("write PATH candidate");
    fs::set_permissions(&candidate, fs::Permissions::from_mode(0o644))
        .expect("make PATH candidate non-executable");

    let output = offline_axe(&scratch)
        .env("PATH", &bin)
        .args(["--no-config", "--norc", "--noprofile", "-c", "blocked"])
        .output()
        .expect("run non-executable PATH candidate");

    assert_eq!(output.status.code(), Some(126));
    assert_eq!(output.stdout, b"");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Permission denied"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let missing = offline_axe(&scratch)
        .env("PATH", &bin)
        .args([
            "--no-config",
            "--norc",
            "--noprofile",
            "-c",
            "axe_definitely_missing_command",
        ])
        .output()
        .expect("run missing PATH command");
    assert_eq!(missing.status.code(), Some(127));
    assert_eq!(missing.stdout, b"");
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("command not found"),
        "stderr: {}",
        String::from_utf8_lossy(&missing.stderr)
    );
}

#[cfg(unix)]
#[test]
fn shell_builtin_kill_accepts_numeric_signal_and_job_spec() {
    let scratch = Scratch::new("shell-job-signal");
    let output = offline_axe(&scratch)
        .args([
            "--no-config",
            "--norc",
            "--noprofile",
            "-c",
            "timeout 5 sleep 10 & pid=$!; printf 'pid=%s\\n' \"$pid\"; kill -0 %1; printf 'alive=%s\\n' \"$?\"; kill -9 %1; printf 'sent=%s\\n' \"$?\"; wait \"$pid\"; printf 'wait=%s\\n' \"$?\"; kill -0 \"$pid\" >/dev/null 2>&1; printf 'dead=%s\\n' \"$?\"",
        ])
        .output()
        .expect("signal background job");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("job signal output is UTF-8");
    let mut lines = stdout.lines();
    let pid = lines
        .next()
        .and_then(|line| line.strip_prefix("pid="))
        .expect("background PID output");
    assert!(pid.parse::<u32>().is_ok(), "invalid background PID: {pid}");
    assert_eq!(
        lines.collect::<Vec<_>>(),
        ["alive=0", "sent=0", "wait=137", "dead=1"]
    );
    assert_eq!(output.stderr, b"");
}

#[test]
fn shell_tracks_bundled_background_process_lifecycle() {
    let scratch = Scratch::new("process-lifecycle");
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .current_dir(scratch.path())
        .env_clear()
        .env("HOME", scratch.path())
        .env("PATH", "/nonexistent")
        .args([
            "--norc",
            "--noprofile",
            "-c",
            "timeout 0.2 sleep 1 & pid=$!; printf 'pid=%s\\n' \"$pid\"; kill -0 \"$pid\"; printf 'alive=%s\\n' \"$?\"; wait \"$pid\"; printf 'wait=%s\\n' \"$?\"; kill -0 \"$pid\" >/dev/null 2>&1; printf 'dead=%s\\n' \"$?\"",
        ])
        .output()
        .expect("run background process lifecycle scenario");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("lifecycle output is UTF-8");
    let mut lines = stdout.lines();
    let pid = lines
        .next()
        .and_then(|line| line.strip_prefix("pid="))
        .expect("background PID output");
    assert!(pid.parse::<u32>().is_ok(), "invalid background PID: {pid}");
    assert_eq!(lines.collect::<Vec<_>>(), ["alive=0", "wait=124", "dead=1"]);
}

#[test]
fn shell_exposes_compound_background_jobs_as_waitable_process_ids() {
    let scratch = Scratch::new("background-process-id");
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .current_dir(scratch.path())
        .env_clear()
        .env("HOME", scratch.path())
        .env("PATH", "/nonexistent")
        .args([
            "--norc",
            "--noprofile",
            "-c",
            "(exit 7) & ref=$!; printf 'ref=%s\\n' \"$ref\"; wait \"$ref\"; printf 'wait=%s\\n' \"$?\"",
        ])
        .output()
        .expect("run background compound scenario");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("background process output is UTF-8");
    let mut lines = stdout.lines();
    let pid = lines
        .next()
        .and_then(|line| line.strip_prefix("ref="))
        .expect("background PID output");
    assert!(pid.parse::<u32>().is_ok(), "invalid background PID: {pid}");
    assert_eq!(lines.collect::<Vec<_>>(), ["wait=7"]);
}

#[test]
fn shell_large_here_string_has_all_bytes_and_final_newline() {
    let scratch = Scratch::new("shell-here-string");
    let output = run_with_input_before_deadline(
        offline_axe(&scratch).args([
            "--no-config",
            "--norc",
            "--noprofile",
            "-c",
            r#"
            payload=x
            for ((i = 0; i < 21; ++i)); do
                payload=$payload$payload
            done
            wc -c <<< "$payload"
            "#,
        ]),
        b"",
        std::time::Duration::from_secs(5),
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "2097153");
}

#[cfg(unix)]
#[test]
fn shell_moves_fds_without_closing_the_destination() {
    let scratch = Scratch::new("shell-fd-move");
    let output = run_with_input_before_deadline(
        offline_axe(&scratch).args([
            "--no-config",
            "--norc",
            "--noprofile",
            "-c",
            r#"
            echo moved 3>&1- >&3
            exec 3<<< $'inside\noutside'
            {
                read -r value <&4
                printf '%s\n' "$value"
                read -r unused 2>/dev/null <&3 && printf 'source still open\n'
            } 4<&3-
            read -r value <&3
            printf '%s\n' "$value"
            "#,
        ]),
        b"",
        std::time::Duration::from_secs(5),
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"moved\ninside\noutside\n");
}

#[cfg(target_os = "linux")]
#[test]
fn shell_process_substitution_preserves_persistent_high_fds() {
    let scratch = Scratch::new("shell-fd-allocation");
    let output = run_with_input_before_deadline(
        offline_axe(&scratch).args([
            "--no-config",
            "--norc",
            "--noprofile",
            "-c",
            r#"
            exec 63<<< persistent
            cat /dev/fd/63 <(printf 'substitution\n')
            "#,
        ]),
        b"",
        std::time::Duration::from_secs(5),
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"persistent\nsubstitution\n");
}

#[test]
fn xargs_replace_processes_one_logical_line_per_command() {
    let output = run_with_input(
        Command::new(env!("CARGO_BIN_EXE_axe"))
            .args(["--applet", "xargs", "--", "-I{}", "printf", "<%s>\\n", "{}"]),
        b"a b\nc d\n",
    );

    assert!(output.status.success());
    assert_eq!(output.stdout, b"<a b>\n<c d>\n");
}

#[test]
fn xargs_splits_input_at_the_system_argument_limit() {
    let input = b"argument1234\n".repeat(20_000);
    let output = run_with_input(
        Command::new(env!("CARGO_BIN_EXE_axe")).args(["--applet", "xargs", "--", "true"]),
        &input,
    );

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn xargs_children_cannot_consume_the_input_stream() {
    let input = b"item\n".repeat(3_000);
    let output = run_with_input(
        Command::new(env!("CARGO_BIN_EXE_axe"))
            .args(["--applet", "xargs", "--", "-n100", "sh", "-c", "cat"]),
        &input,
    );

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn applet_path_bridge_is_inherited_and_repairs_stale_state() {
    use std::os::unix::fs::{MetadataExt as _, symlink};

    const CHILD: &str = "AXE_TEST_PATH_BRIDGE_CHILD";
    const TEST_BINARY: &str = "AXE_TEST_BINARY";
    if std::env::var_os(CHILD).is_some() {
        let shell = PathBuf::from(std::env::var_os("SHELL").expect("SHELL is published"));
        let axe_shell =
            PathBuf::from(std::env::var_os("AXE_SHELL").expect("AXE_SHELL is published"));
        assert_eq!(shell, axe_shell);
        let shell_metadata = fs::metadata(&shell).expect("SHELL resolves to live Axe");
        let axe_metadata = fs::metadata(axe_shell).expect("AXE_SHELL resolves on filesystem");
        assert_eq!(
            (shell_metadata.dev(), shell_metadata.ino()),
            (axe_metadata.dev(), axe_metadata.ino())
        );
        let applet_dir =
            PathBuf::from(std::env::var_os("AXE_APPLET_DIR").expect("AXE_APPLET_DIR is published"));
        let target =
            fs::read_link(applet_dir.join("commands")).expect("read live applet bridge target");
        assert_eq!(target, applet_dir.join("axe"));
        let target_metadata = fs::metadata(target).expect("applet bridge target resolves");
        assert_eq!(
            (target_metadata.dev(), target_metadata.ino()),
            (shell_metadata.dev(), shell_metadata.ino())
        );

        let output = Command::new("commands")
            .arg("printf")
            .output()
            .expect("resolve Axe applet through inherited PATH");
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let scratch = Scratch::new("path-bridge");
    let test_binary = std::env::current_exe().expect("locate smoke test binary");
    let run_child = || {
        Command::new(env!("CARGO_BIN_EXE_axe"))
            .env_clear()
            .env("HOME", scratch.path())
            .env("AXE_WORK_DIR", scratch.path())
            .env("PATH", "/nonexistent")
            .env(CHILD, "1")
            .env(TEST_BINARY, &test_binary)
            .args([
                "--norc",
                "--noprofile",
                "-c",
                "\"$AXE_TEST_BINARY\" --exact applet_path_bridge_is_inherited_and_repairs_stale_state --nocapture",
            ])
            .output()
            .expect("run arbitrary child through Axe shell")
    };

    let first = run_child();
    assert!(
        first.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&first.stderr)
    );

    let bridge = scratch.path().join(".axe-bridge");
    assert!(
        bridge.is_dir(),
        "AXE did not publish the shared applet bridge"
    );
    let applet = bridge.join("bin/commands");
    fs::remove_file(&applet).expect("remove generated applet link");
    symlink("/nonexistent", &applet).expect("corrupt generated applet link");

    let second = run_child();
    assert!(
        second.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&second.stderr)
    );
    let target = fs::read_link(bridge.join("bin/commands")).expect("read repaired applet link");
    let axe_link = bridge
        .canonicalize()
        .expect("canonicalize bridge")
        .join("bin/axe");
    assert_eq!(target, axe_link);
    assert_eq!(
        fs::metadata(target).expect("resolve repaired applet").ino(),
        fs::metadata(env!("CARGO_BIN_EXE_axe"))
            .expect("read AXE executable")
            .ino()
    );
}

#[cfg(target_os = "linux")]
fn install_hostile_exec_policy() -> std::io::Result<()> {
    const PR_SET_MDWE: libc::c_int = 65;
    const PR_MDWE_REFUSE_EXEC_GAIN: libc::c_ulong = 1;

    // Older kernels do not implement MDWE. Any other failure is a real policy
    // setup failure; a supported kernel must carry the restriction across exec.
    let mdwe = unsafe {
        libc::prctl(
            PR_SET_MDWE,
            PR_MDWE_REFUSE_EXEC_GAIN,
            0 as libc::c_ulong,
            0 as libc::c_ulong,
            0 as libc::c_ulong,
        )
    };
    if mdwe == -1 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::EINVAL) {
            return Err(error);
        }
    }

    const fn statement(code: u16, value: u32) -> libc::sock_filter {
        libc::sock_filter {
            code,
            jt: 0,
            jf: 0,
            k: value,
        }
    }

    const fn jump(code: u16, value: u32, yes: u8, no: u8) -> libc::sock_filter {
        libc::sock_filter {
            code,
            jt: yes,
            jf: no,
            k: value,
        }
    }

    let mut filter = [
        statement((libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) as u16, 0),
        jump(
            (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16,
            libc::SYS_execveat as u32,
            0,
            1,
        ),
        statement(
            (libc::BPF_RET | libc::BPF_K) as u16,
            libc::SECCOMP_RET_ERRNO | libc::ENOSYS as u32,
        ),
        jump(
            (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16,
            libc::SYS_memfd_create as u32,
            0,
            1,
        ),
        statement(
            (libc::BPF_RET | libc::BPF_K) as u16,
            libc::SECCOMP_RET_ERRNO | libc::EPERM as u32,
        ),
        jump(
            (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16,
            libc::SYS_flock as u32,
            0,
            1,
        ),
        statement(
            (libc::BPF_RET | libc::BPF_K) as u16,
            libc::SECCOMP_RET_ERRNO | libc::EPERM as u32,
        ),
        statement(
            (libc::BPF_RET | libc::BPF_K) as u16,
            libc::SECCOMP_RET_ALLOW,
        ),
    ];
    let program = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_mut_ptr(),
    };

    // SAFETY: prctl copies the bounded filter before returning. no_new_privs
    // permits an unprivileged process to install this monotonic seccomp policy.
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: program points to the live filter array for the duration of the
    // call; the kernel validates and copies every instruction.
    if unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER,
            &program as *const libc::sock_fprog,
        )
    } == -1
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn install_spawn_denial_policy() -> std::io::Result<()> {
    const fn statement(code: u16, value: u32) -> libc::sock_filter {
        libc::sock_filter {
            code,
            jt: 0,
            jf: 0,
            k: value,
        }
    }

    const fn jump(code: u16, value: u32, yes: u8, no: u8) -> libc::sock_filter {
        libc::sock_filter {
            code,
            jt: yes,
            jf: no,
            k: value,
        }
    }

    let mut filter = [
        statement((libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) as u16, 0),
        jump(
            (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16,
            libc::SYS_clone as u32,
            2,
            0,
        ),
        jump(
            (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16,
            libc::SYS_clone3 as u32,
            1,
            0,
        ),
        statement(
            (libc::BPF_RET | libc::BPF_K) as u16,
            libc::SECCOMP_RET_ALLOW,
        ),
        statement(
            (libc::BPF_RET | libc::BPF_K) as u16,
            libc::SECCOMP_RET_ERRNO | libc::EAGAIN as u32,
        ),
    ];
    let program = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_mut_ptr(),
    };

    // SAFETY: prctl copies the bounded filter before returning. no_new_privs
    // permits an unprivileged process to install this monotonic seccomp policy.
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: program points to the live filter array for the duration of the
    // call; the kernel validates and copies every instruction.
    if unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER,
            &program as *const libc::sock_fprog,
        )
    } == -1
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn no_proc_uses_filesystem_reexec_and_cleans_unusable_bridge() {
    const NAMESPACE_CHILD: &str = "AXE_TEST_NO_PROC_NAMESPACE";
    const ASSERT_CHILD: &str = "AXE_TEST_NO_PROC_ASSERT";
    const EXPECT_NO_BRIDGE: &str = "AXE_TEST_NO_PROC_EXPECT_NO_BRIDGE";
    const AXE_EXECUTABLE: &str = "AXE_TEST_NO_PROC_EXECUTABLE";
    const TEST_BINARY: &str = "AXE_TEST_NO_PROC_TEST_BINARY";
    const ROOT: &str = "AXE_TEST_NO_PROC_ROOT";
    const STALE_BRIDGE: &str = "AXE_TEST_NO_PROC_STALE_BRIDGE";
    const POLICY_CHILD: &str = "AXE_TEST_HOSTILE_EXEC_POLICY";
    const POLICY_SCRIPT: &str = "AXE_TEST_HOSTILE_EXEC_SCRIPT";
    const TEST_NAME: &str = "no_proc_uses_filesystem_reexec_and_cleans_unusable_bridge";

    if std::env::var_os(POLICY_CHILD).is_some() {
        use std::os::unix::process::CommandExt as _;

        install_hostile_exec_policy().expect("install hostile execution policy");
        let axe =
            PathBuf::from(std::env::var_os(AXE_EXECUTABLE).expect("policy AXE path is inherited"));
        let script = std::env::var_os(POLICY_SCRIPT).expect("policy script is inherited");
        let error = Command::new(axe)
            .env_remove(POLICY_CHILD)
            .args(["--no-config", "--norc", "--noprofile", "-c"])
            .arg(script)
            .exec();
        panic!("exec policy-constrained AXE: {error}");
    }

    if std::env::var_os(ASSERT_CHILD).is_some() {
        let paths: Vec<PathBuf> =
            std::env::split_paths(&std::env::var_os("PATH").expect("PATH is inherited")).collect();

        assert_eq!(
            std::env::var_os("AXE").as_deref(),
            Some(std::ffi::OsStr::new("true"))
        );

        if std::env::var_os(EXPECT_NO_BRIDGE).is_some() {
            let stale = PathBuf::from(
                std::env::var_os(STALE_BRIDGE).expect("stale bridge path is inherited"),
            );
            assert_eq!(std::env::var_os("AXE_APPLET_DIR"), None);
            assert!(!paths.contains(&stale));
        } else {
            let shell = PathBuf::from(std::env::var_os("SHELL").expect("SHELL is published"));
            let axe_shell =
                PathBuf::from(std::env::var_os("AXE_SHELL").expect("AXE_SHELL is published"));
            let bridge = PathBuf::from(
                std::env::var_os("AXE_APPLET_DIR").expect("AXE_APPLET_DIR is published"),
            );

            assert_eq!(shell, axe_shell);
            assert!(shell.exists(), "published shell path must exist");
            assert_eq!(paths.first(), Some(&bridge));
            assert_eq!(paths.iter().filter(|path| *path == &bridge).count(), 1);
            let target =
                fs::read_link(bridge.join("axe")).expect("read filesystem bridge executable");
            assert_eq!(target, shell);
            assert!(!target.starts_with("/proc"));
            for name in ["sort", "xargs"] {
                assert_eq!(
                    fs::read_link(bridge.join(name)).expect("read applet link"),
                    bridge.join("axe")
                );
            }
        }
        return;
    }

    if std::env::var_os(NAMESPACE_CHILD).is_some() {
        let source = b"tmpfs\0";
        let target = b"/proc\0";
        let filesystem = b"tmpfs\0";
        // SAFETY: all strings are NUL-terminated and live through the call;
        // tmpfs accepts a null data pointer, and the child owns its mount namespace.
        let mounted = unsafe {
            libc::mount(
                source.as_ptr().cast(),
                target.as_ptr().cast(),
                filesystem.as_ptr().cast(),
                0,
                std::ptr::null::<libc::c_void>(),
            )
        };
        assert_eq!(
            mounted,
            0,
            "mount empty /proc: {}",
            std::io::Error::last_os_error()
        );

        let axe = PathBuf::from(std::env::var_os(AXE_EXECUTABLE).expect("AXE path is inherited"));
        let test_binary =
            PathBuf::from(std::env::var_os(TEST_BINARY).expect("test binary path is inherited"));
        let root = PathBuf::from(std::env::var_os(ROOT).expect("scratch path is inherited"));
        let valid_work = root.join("valid");
        fs::create_dir_all(&valid_work).expect("create valid AXE work directory");
        let assertion = format!(
            "\"{}\" --exact {TEST_NAME} --nocapture >/dev/null 2>&1 || exit $?; \\
             printf 'b\\na\\na\\n' | sort | uniq; \\
             printf 'x\\n' | xargs -n1 printf '<%s>\\n'",
            test_binary.display()
        );
        let valid = Command::new(&axe)
            .env_clear()
            .env("HOME", &root)
            .env("PATH", "/nonexistent")
            .env("AXE_WORK_DIR", &valid_work)
            .env("AXE_STORE_DIR", root.join("store"))
            .env("AXE_STORE_URL", "http://127.0.0.1:9")
            .env("AXE_STORE_ADDRESSES", "127.0.0.1")
            .env(ASSERT_CHILD, "1")
            .env(AXE_EXECUTABLE, &axe)
            .env(TEST_BINARY, &test_binary)
            .args(["--no-config", "--norc", "--noprofile", "-c", &assertion])
            .output()
            .expect("run proc-free filesystem fallback");
        assert!(
            valid.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&valid.stderr)
        );
        assert_eq!(valid.stdout, b"a\nb\n<x>\n");
        let direct_blocker = root.join("direct-blocker");
        fs::write(&direct_blocker, b"not a directory").expect("create direct relay blocker");
        let direct_axe = root.join("direct-axe");
        fs::hard_link(&axe, &direct_axe).expect("link AXE for direct descriptor execution");
        let direct = Command::new(&direct_axe)
            .env_clear()
            .env("HOME", &root)
            .env("PATH", "/nonexistent")
            .env("AXE_WORK_DIR", direct_blocker.join("work"))
            .env("AXE_STORE_DIR", root.join("store"))
            .env("AXE_STORE_URL", "http://127.0.0.1:9")
            .env("AXE_STORE_ADDRESSES", "127.0.0.1")
            .args([
                "--no-config",
                "--norc",
                "--noprofile",
                "-c",
                "rm \"$AXE_SHELL\"; printf 'b\\na\\n' | sort",
            ])
            .output()
            .expect("run unlinked AXE through direct descriptor");
        assert!(
            direct.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&direct.stderr)
        );
        assert_eq!(direct.stdout, b"a\nb\n");
        assert!(!direct_axe.exists());

        let policy_work = root.join("policy");
        fs::create_dir(&policy_work).expect("create policy work directory");
        let policy_axe = root.join("policy-axe");
        fs::hard_link(&axe, &policy_axe).expect("link AXE for policy fallback");
        let policy = Command::new(&test_binary)
            .args(["--exact", TEST_NAME, "--nocapture"])
            .env(POLICY_CHILD, "1")
            .env(
                POLICY_SCRIPT,
                "printf 'b\\na\\na\\n' | sort | uniq; printf 'x\\n' | xargs -n1 printf '<%s>\\n'",
            )
            .env(AXE_EXECUTABLE, &policy_axe)
            .env("HOME", &root)
            .env("PATH", "/nonexistent")
            .env("AXE_WORK_DIR", &policy_work)
            .env("AXE_STORE_DIR", root.join("store"))
            .env("AXE_STORE_URL", "http://127.0.0.1:9")
            .env("AXE_STORE_ADDRESSES", "127.0.0.1")
            .output()
            .expect("run AXE with descriptor syscalls denied");
        assert!(
            policy.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&policy.stderr)
        );
        assert!(policy.stdout.ends_with(b"a\nb\n<x>\n"));
        assert!(
            policy_work.join(".axe-self").exists(),
            "without procfs, published paths must survive loss of the original executable"
        );

        let degraded_blocker = root.join("degraded-blocker");
        fs::write(&degraded_blocker, b"not a directory").expect("create degraded relay blocker");
        let degraded_axe = root.join("degraded-axe");
        fs::hard_link(&axe, &degraded_axe).expect("link AXE for controlled degradation");
        let degraded = Command::new(&test_binary)
            .args(["--exact", TEST_NAME, "--nocapture"])
            .env(POLICY_CHILD, "1")
            .env(
                POLICY_SCRIPT,
                "rm \"$AXE_SHELL\"; sort </dev/null; printf 'sort=%s\\nalive\\n' \"$?\"",
            )
            .env(AXE_EXECUTABLE, &degraded_axe)
            .env("HOME", &root)
            .env("PATH", "/nonexistent")
            .env("AXE_WORK_DIR", degraded_blocker.join("work"))
            .env("AXE_STORE_DIR", root.join("store"))
            .env("AXE_STORE_URL", "http://127.0.0.1:9")
            .env("AXE_STORE_ADDRESSES", "127.0.0.1")
            .output()
            .expect("run AXE without descriptor or relay execution");
        assert!(
            degraded.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&degraded.stderr)
        );
        assert!(degraded.stdout.ends_with(b"sort=126\nalive\n"));
        assert!(!degraded_axe.exists());

        let probe = Command::new(&axe)
            .env_clear()
            .env("HOME", &root)
            .env("PATH", "/nonexistent")
            .env("AXE_WORK_DIR", &valid_work)
            .args([
                "--applet",
                "doctor",
                "--",
                "--json",
                "--path",
                valid_work.to_str().expect("UTF-8 test path"),
            ])
            .output()
            .expect("run proc-free doctor");
        assert!(
            probe.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&probe.stderr)
        );
        let probe: serde_json::Value =
            serde_json::from_slice(&probe.stdout).expect("parse doctor report");
        assert_eq!(probe["schema"], "axe_doctor");
        assert_eq!(probe["schema_version"], 5);
        assert_eq!(probe["launch"]["bridge"]["state"], "not_attempted");
        assert_eq!(
            probe["capabilities"]["kernel"]["procfs"]["status"],
            "available"
        );
        assert_eq!(probe["capabilities"]["kernel"]["procfs"]["value"], false);
        assert_eq!(
            probe["capabilities"]["process"]["self_exec"]["observation"]["value"]["success"],
            true
        );
        assert_eq!(probe["launch"]["relay"]["status"], "available");
        assert!(
            probe["launch"]["candidates"]
                .as_array()
                .expect("launch candidates")
                .iter()
                .any(|candidate| {
                    candidate["kind"] == "lazy_relay" && candidate["usable"]["value"] == true
                }),
            "final launch snapshot must include the relay materialized by active probes"
        );
        assert_eq!(
            probe["filesystem"]["mount_execution_policy"]["value"],
            "supported"
        );
        assert_eq!(probe["filesystem"]["cleanup"]["value"], true);

        let blocker = root.join("blocker");
        fs::write(&blocker, b"not a directory").expect("create workdir blocker");
        let unusable_work = blocker.join("work");
        let stale = root.join("stale/bin");
        let stale_path =
            std::env::join_paths([stale.as_path(), Path::new("/nonexistent")]).expect("join PATH");
        let unusable = Command::new(&axe)
            .env_clear()
            .env("HOME", &root)
            .env("PATH", stale_path)
            .env("AXE_APPLET_DIR", &stale)
            .env("AXE_WORK_DIR", &unusable_work)
            .env("AXE_STORE_DIR", root.join("store"))
            .env("AXE_STORE_URL", "http://127.0.0.1:9")
            .env("AXE_STORE_ADDRESSES", "127.0.0.1")
            .env(ASSERT_CHILD, "1")
            .env(EXPECT_NO_BRIDGE, "1")
            .env(STALE_BRIDGE, &stale)
            .env(AXE_EXECUTABLE, &axe)
            .env(TEST_BINARY, &test_binary)
            .args(["--no-config", "--norc", "--noprofile", "-c", &assertion])
            .output()
            .expect("run with unusable bridge root");
        assert!(
            unusable.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&unusable.stderr)
        );
        assert_eq!(unusable.stdout, b"a\nb\n<x>\n");

        let ssh_work = root.join("ssh");
        fs::create_dir(&ssh_work).expect("create SSH work directory");
        let reservation =
            std::net::TcpListener::bind("127.0.0.1:0").expect("reserve SSH listen address");
        let address = reservation.local_addr().expect("read SSH listen address");
        let child = Command::new(&axe)
            .env_clear()
            .env("HOME", &root)
            .env("PATH", "/nonexistent")
            .arg("--applet")
            .arg("sshd")
            .arg("--")
            .arg("--listen")
            .arg(address.to_string())
            .arg("--workdir")
            .arg(&ssh_work)
            .args(["--store-mode", "off", "--no-relay"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start proc-free sshd");
        drop(reservation);
        let sshd = stop_process_after_ready(child, address);
        assert!(
            sshd.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&sshd.stderr)
        );
        assert!(
            String::from_utf8_lossy(&sshd.stdout).contains("sshd: serving on"),
            "stdout: {}",
            String::from_utf8_lossy(&sshd.stdout)
        );
        let bridge = ssh_work.join(".axe-bridge/bin");
        assert!(bridge.is_dir(), "SSH applet bridge was not published");
        let target = fs::read_link(bridge.join("axe")).expect("read SSH filesystem bridge target");
        assert!(target.exists(), "SSH bridge target must exist");
        assert_ne!(target, axe);
        assert!(
            target
                .components()
                .any(|component| component.as_os_str() == ".axe-self")
        );
        assert!(!target.starts_with("/proc"));
        return;
    }

    let axe = std::env::var_os(AXE_EXECUTABLE)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_axe")))
        .canonicalize()
        .expect("canonicalize AXE executable");
    let scratch = Scratch::new_in(
        axe.parent().expect("AXE executable has a parent directory"),
        "no-proc",
    );
    let test_binary = std::env::current_exe()
        .expect("locate smoke test binary")
        .canonicalize()
        .expect("canonicalize smoke test binary");
    let output = Command::new("unshare")
        .args([
            "--user",
            "--map-root-user",
            "--mount",
            "--pid",
            "--fork",
            "--",
        ])
        .arg(&test_binary)
        .args(["--exact", TEST_NAME, "--nocapture"])
        .env(NAMESPACE_CHILD, "1")
        .env(AXE_EXECUTABLE, &axe)
        .env(TEST_BINARY, &test_binary)
        .env(ROOT, scratch.path())
        .output()
        .expect("start proc-free user namespace");
    if !output.status.success()
        && String::from_utf8_lossy(&output.stderr).contains("Operation not permitted")
    {
        eprintln!(
            "proc-free namespace proof skipped: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        return;
    }
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn inherited_runtime_root_stabilizes_child_selection() {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::process::CommandExt as _;

    let scratch = Scratch::new("inherited-runtime-root");
    let inherited_root = scratch.path().join("inherited");
    fs::create_dir(&inherited_root).expect("create inherited runtime root");
    fs::set_permissions(&inherited_root, fs::Permissions::from_mode(0o700))
        .expect("make inherited runtime root private");
    let cache = scratch.path().join("different-cache");
    let executable = fs::File::open(env!("CARGO_BIN_EXE_axe")).expect("open AXE executable");
    let descriptor = executable.as_raw_fd();
    let mut command = Command::new(env!("CARGO_BIN_EXE_axe"));
    command
        .env_clear()
        .env("HOME", scratch.path().join("different-home"))
        .env("XDG_CACHE_HOME", &cache)
        .env("PATH", "/nonexistent")
        .env("AXE_STORE_MODE", "off")
        .env("__AXE_EXECUTABLE_FD", descriptor.to_string())
        .env("__AXE_RUNTIME_ROOT", &inherited_root)
        .args(["--norc", "--noprofile", "-c", "printf 'b\\na\\n' | sort"]);
    // SAFETY: the callback only queries and updates flags on the live executable
    // descriptor retained by this scope.
    unsafe {
        command.pre_exec(move || {
            let flags = libc::fcntl(descriptor, libc::F_GETFD);
            if flags == -1
                || libc::fcntl(descriptor, libc::F_SETFD, flags & !libc::FD_CLOEXEC) == -1
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let output = command
        .output()
        .expect("run AXE with inherited runtime root");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"a\nb\n");
    assert!(
        fs::read_dir(&inherited_root)
            .expect("read inherited runtime root")
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().starts_with(".axe-"))
    );
    assert!(
        !cache.join("axe").exists(),
        "child recomputed a different automatic runtime root"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn bundled_command_survives_original_unlink_under_hostile_exec_policy() {
    use std::os::unix::process::CommandExt as _;

    const CHILD: &str = "AXE_TEST_HOSTILE_UNLINK_CHILD";
    const AXE_EXECUTABLE: &str = "AXE_TEST_HOSTILE_UNLINK_EXECUTABLE";
    const TEST_NAME: &str = "bundled_command_survives_original_unlink_under_hostile_exec_policy";

    if std::env::var_os(CHILD).is_some() {
        install_hostile_exec_policy().expect("install hostile execution policy");
        let axe =
            PathBuf::from(std::env::var_os(AXE_EXECUTABLE).expect("policy AXE path is inherited"));
        let error = Command::new(axe)
            .env_remove(CHILD)
            .args([
                "--no-config",
                "--norc",
                "--noprofile",
                "-c",
                "rm \"$AXE_SHELL\" && sort </dev/null && printf 'sort-ok\\n'",
            ])
            .exec();
        panic!("exec policy-constrained AXE: {error}");
    }

    let scratch = Scratch::new("hostile-unlink");
    let work = scratch.path().join("work");
    fs::create_dir(&work).expect("create policy work directory");
    let axe = scratch.path().join("axe");
    fs::copy(env!("CARGO_BIN_EXE_axe"), &axe).expect("copy AXE executable");
    let test_binary = std::env::current_exe().expect("locate smoke test binary");
    let output = Command::new(test_binary)
        .env_clear()
        .args(["--exact", TEST_NAME, "--nocapture"])
        .env(CHILD, "1")
        .env(AXE_EXECUTABLE, &axe)
        .env("HOME", scratch.path())
        .env("PATH", "/nonexistent")
        .env("AXE_WORK_DIR", &work)
        .env("AXE_STORE_DIR", scratch.path().join("store"))
        .env("AXE_STORE_URL", "http://127.0.0.1:9")
        .env("AXE_STORE_ADDRESSES", "127.0.0.1")
        .output()
        .expect("run AXE under hostile execution policy");

    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.ends_with(b"sort-ok\n"));
    assert!(
        !axe.exists(),
        "fixture did not unlink the original AXE path"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn spawn_denial_preserves_brush_control_plane() {
    use std::os::unix::process::CommandExt as _;

    const CHILD: &str = "AXE_TEST_SPAWN_DENIAL_CHILD";
    const AXE_EXECUTABLE: &str = "AXE_TEST_SPAWN_DENIAL_EXECUTABLE";
    const TEST_NAME: &str = "spawn_denial_preserves_brush_control_plane";

    if std::env::var_os(CHILD).is_some() {
        install_spawn_denial_policy().expect("install spawn denial policy");
        let axe = PathBuf::from(std::env::var_os(AXE_EXECUTABLE).expect("AXE path is inherited"));
        let error = Command::new(axe)
            .env_remove(CHILD)
            .args([
                "--no-config",
                "--norc",
                "--noprofile",
                "-c",
                "sort </dev/null; doctor --json >\"$AXE_WORK_DIR/doctor.json\"; printf 'alive\\n'",
            ])
            .exec();
        panic!("exec spawn-constrained AXE: {error}");
    }

    let scratch = Scratch::new("spawn-denial");
    let test_binary = std::env::current_exe().expect("locate smoke test binary");
    let output = Command::new(test_binary)
        .args(["--exact", TEST_NAME, "--nocapture"])
        .env(CHILD, "1")
        .env(AXE_EXECUTABLE, env!("CARGO_BIN_EXE_axe"))
        .env("HOME", scratch.path())
        .env("AXE_WORK_DIR", scratch.path())
        .env("AXE_STORE_DIR", scratch.path().join("store"))
        .env("AXE_STORE_URL", "http://127.0.0.1:9")
        .env("AXE_STORE_ADDRESSES", "127.0.0.1")
        .env("PATH", "/nonexistent")
        .output()
        .expect("run AXE with process creation denied");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.ends_with(b"alive\n"));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Resource temporarily unavailable"),
        "spawn failure must be reported: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = fs::read(scratch.path().join("doctor.json")).expect("read native doctor report");
    let report: serde_json::Value =
        serde_json::from_slice(&report).expect("parse native doctor report");
    assert_eq!(report["scope"], "shell");
    assert_eq!(
        report["capabilities"]["process"]["fork"]["observation"]["status"],
        "unavailable"
    );
    assert_eq!(
        report["capabilities"]["process"]["self_exec"]["observation"]["status"],
        "unavailable"
    );
    let degradations = report["degradations"]
        .as_array()
        .expect("doctor degradations are an array");
    let bundled_degradation = degradations
        .iter()
        .find(|entry| entry["component"] == "bundled_command")
        .unwrap_or_else(|| panic!("failed bundled launch was not preserved: {degradations:?}"));
    assert_eq!(bundled_degradation["command"], "sort");
    assert_eq!(bundled_degradation["operation"], "launch bundled child");
    assert_eq!(bundled_degradation["failure"]["code"], "would_block");
    assert_eq!(bundled_degradation["failure"]["errno"], libc::EAGAIN);
    assert_eq!(bundled_degradation["recovered"], false);
    assert!(
        degradations
            .iter()
            .any(|entry| entry["component"] == "process" && entry["operation"] == "fork"),
        "active fork failure was not preserved: {degradations:?}"
    );
}

#[test]
fn gzip_removes_partial_output_after_invalid_input() {
    let scratch = Scratch::new("gzip-partial");
    fs::write(scratch.path().join("broken.gz"), b"not a gzip stream")
        .expect("write invalid gzip input");

    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .current_dir(scratch.path())
        .args(["--applet", "gzip", "--", "-d", "broken.gz"])
        .output()
        .expect("run gzip");

    assert!(!output.status.success());
    assert!(scratch.path().join("broken.gz").is_file());
    assert!(!scratch.path().join("broken").exists());
}

#[cfg(unix)]
#[test]
fn shell_avoids_history_writes_and_survives_unwritable_storage() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = Scratch::new("history");
    let store = Scratch::new("history-store");
    let history = scratch.path().join("forced-history");
    let output = run_with_input(
        Command::new(env!("CARGO_BIN_EXE_axe"))
            .current_dir(scratch.path())
            .env_clear()
            .env("HOME", scratch.path())
            .env("HISTFILE", &history)
            .env("AXE_STORE_DIR", store.path())
            .env("PATH", "/nonexistent")
            .env("TERM", "dumb")
            .args(["--no-config", "--norc", "--noprofile", "-i"]),
        b"printf stable\nexit\n",
    );
    assert!(output.status.success());
    assert_eq!(output.stdout, b"stable");
    assert!(!history.exists(), "shell persisted command history");

    let readonly = scratch.path().join("readonly");
    fs::create_dir(&readonly).expect("create read-only home");
    let unavailable_workdir = readonly.join("not-a-directory");
    fs::write(&unavailable_workdir, b"fixture").expect("create unusable work directory");
    fs::set_permissions(&readonly, fs::Permissions::from_mode(0o555)).expect("make home read-only");
    let output = run_with_input(
        Command::new(env!("CARGO_BIN_EXE_axe"))
            .current_dir(&readonly)
            .env_clear()
            .env("HOME", &readonly)
            .env("AXE_WORK_DIR", &unavailable_workdir)
            .env("AXE_STORE_DIR", store.path())
            .env("HISTFILE", "/dev/full")
            .env("PATH", "/nonexistent")
            .env("TERM", "dumb")
            .args(["--no-config", "--norc", "--noprofile", "-i"]),
        b"printf resilient\nexit\n",
    );
    fs::set_permissions(&readonly, fs::Permissions::from_mode(0o755))
        .expect("restore home permissions");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"resilient");
    let entries = fs::read_dir(&readonly)
        .expect("read restored home")
        .map(|entry| entry.expect("read home entry").file_name())
        .collect::<Vec<_>>();
    assert_eq!(
        entries,
        [unavailable_workdir
            .file_name()
            .expect("fixture has a file name")]
    );
}

#[cfg(unix)]
fn stop_process_after_ready(
    mut child: std::process::Child,
    address: std::net::SocketAddr,
) -> std::process::Output {
    use std::net::TcpStream;
    use std::thread;
    use std::time::{Duration, Instant};

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if TcpStream::connect(address).is_ok() {
            break;
        }
        if let Some(status) = child.try_wait().expect("poll process") {
            let output = child
                .wait_with_output()
                .expect("collect failed sshd output");
            panic!(
                "process exited before listening: {status}\nstderr: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        assert!(Instant::now() < deadline, "process did not start");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        // SAFETY: child.id() identifies the live process started above.
        unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) },
        0,
        "send SIGTERM"
    );

    let shutdown_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child.try_wait().expect("poll process shutdown").is_some() {
            break;
        }
        assert!(
            Instant::now() < shutdown_deadline,
            "process did not exit after SIGTERM"
        );
        thread::sleep(Duration::from_millis(10));
    }
    child.wait_with_output().expect("collect sshd output")
}

#[cfg(unix)]
fn stop_sshd_after_listen_announcement(mut child: std::process::Child) -> std::process::Output {
    use std::io::{BufRead, BufReader};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    let stdout = child.stdout.take().expect("sshd stdout is piped");
    let (sender, receiver) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut line = String::new();
        let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
        let _ = sender.send(result);
    });
    let announcement = receiver.recv_timeout(Duration::from_secs(5));
    let address = announcement
        .as_ref()
        .ok()
        .and_then(|result| result.as_ref().ok())
        .and_then(|line| line.strip_prefix("sshd: serving on "))
        .and_then(|address| address.trim().parse().ok());
    if let Some(address) = address {
        reader.join().expect("join sshd readiness reader");
        return stop_process_after_ready(child, address);
    }

    let _ = child.kill();
    let output = child
        .wait_with_output()
        .expect("collect failed sshd output");
    reader.join().expect("join failed sshd readiness reader");
    panic!(
        "sshd did not report a listening address: {announcement:?}\nstatus: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(unix)]
#[test]
fn sshd_daemon_fails_when_worker_cannot_bind() {
    use std::net::TcpListener;

    let scratch = Scratch::new("sshd-daemon-bind-failure");
    let reservation = TcpListener::bind("127.0.0.1:0").expect("reserve SSH port");
    let address = reservation.local_addr().expect("read reserved address");
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", scratch.path())
        .env("AXE_STORE_DIR", scratch.path().join("store"))
        .args([
            "--applet",
            "sshd",
            "--",
            "--listen",
            &address.to_string(),
            "--workdir",
        ])
        .arg(scratch.path())
        .args(["--store-mode", "off", "--no-relay", "--daemon"])
        .output()
        .expect("start daemon with occupied listener");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let cause = std::io::Error::from_raw_os_error(libc::EADDRINUSE);
    assert!(
        stderr.contains(&format!("sshd: cannot daemonize: {cause}")),
        "stderr: {stderr}"
    );
}

#[cfg(unix)]
#[test]
fn sshd_daemon_is_ready_on_return_and_stops_with_supervisor() {
    use std::net::{TcpListener, TcpStream};
    use std::thread;
    use std::time::{Duration, Instant};

    struct DaemonGuard(libc::pid_t);

    impl Drop for DaemonGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                // SAFETY: the daemon creates a session whose process-group ID is
                // the reported supervisor PID.
                unsafe { libc::kill(-self.0, libc::SIGKILL) };
            }
        }
    }

    let scratch = Scratch::new("sshd-daemon-lifecycle");
    let reservation = TcpListener::bind("127.0.0.1:0").expect("reserve SSH port");
    let address = reservation.local_addr().expect("read reserved address");
    drop(reservation);
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", scratch.path())
        .env("AXE_STORE_DIR", scratch.path().join("store"))
        .args([
            "--applet",
            "sshd",
            "--",
            "--listen",
            &address.to_string(),
            "--workdir",
        ])
        .arg(scratch.path())
        .args(["--store-mode", "off", "--no-relay", "--daemon"])
        .output()
        .expect("start SSH daemon");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("daemon output is UTF-8");
    let pid = stdout
        .split_whitespace()
        .next_back()
        .and_then(|value| value.parse::<libc::pid_t>().ok())
        .expect("daemon output ends with supervisor PID");
    let mut guard = DaemonGuard(pid);

    TcpStream::connect(address).expect("daemon is accepting when launcher returns");
    // SAFETY: the parsed PID identifies the live supervisor.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if TcpStream::connect(address).is_err() {
            guard.0 = 0;
            break;
        }
        assert!(
            Instant::now() < deadline,
            "daemon worker survived supervisor"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(unix)]
#[test]
fn sshd_starts_without_writable_storage() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = Scratch::new("sshd-readonly");
    let store = Scratch::new("sshd-readonly-store");
    fs::set_permissions(scratch.path(), fs::Permissions::from_mode(0o555))
        .expect("make sshd workdir read-only");

    let child = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", scratch.path())
        .env("HISTFILE", "/dev/full")
        .env("AXE_STORE_DIR", store.path())
        .args([
            "--applet",
            "sshd",
            "--",
            "--listen",
            "127.0.0.1:0",
            "--workdir",
        ])
        .arg(scratch.path())
        .args(["--store-mode", "off", "--no-relay"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start sshd");
    let output = stop_sshd_after_listen_announcement(child);
    fs::set_permissions(scratch.path(), fs::Permissions::from_mode(0o755))
        .expect("restore workdir permissions");

    assert!(
        output.status.success(),
        "status: {}; stderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    // sshd may publish its applet bridge when the filesystem still allows it
    // (permission enforcement varies across mount namespaces). Its private
    // session home is also expected state.

    let unexpected: Vec<String> = fs::read_dir(scratch.path())
        .expect("read restored workdir")
        .filter_map(|entry| {
            let entry = entry.expect("read workdir entry");
            let valid_bridge =
                entry.file_name() == ".axe-bridge" && entry.path().join("bin").is_dir();
            let valid_home = entry.file_name() == ".axe-home" && entry.path().is_dir();
            (!(valid_bridge || valid_home)).then(|| entry.path().display().to_string())
        })
        .collect();
    assert!(
        unexpected.is_empty(),
        "sshd left unexpected state in its workdir: {unexpected:?}"
    );
}

#[cfg(unix)]
#[test]
fn sshd_selects_workdir_and_store_once_when_unspecified() {
    let scratch = Scratch::new("sshd-auto-workdir");

    let child = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", scratch.path())
        .env("AXE_STORE_URL", "http://127.0.0.1:9")
        .env("AXE_STORE_ADDRESSES", "127.0.0.1")
        .args([
            "--applet",
            "sshd",
            "--",
            "--listen",
            "127.0.0.1:0",
            "--no-relay",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start sshd");
    let output = stop_sshd_after_listen_announcement(child);

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    #[cfg(target_os = "macos")]
    let workdir = scratch.path().join("Library/Caches/axe");
    #[cfg(not(target_os = "macos"))]
    let workdir = scratch.path().join(".cache/axe");
    assert!(
        workdir.join(".axe-store").is_dir(),
        "sshd did not prepare AXE Store inside its selected workdir"
    );
}

#[cfg(unix)]
#[test]
fn sshd_publishes_selected_path_bridge_reused_by_shells() {
    use std::net::{TcpListener, TcpStream};
    use std::thread;
    use std::time::{Duration, Instant};

    let scratch = Scratch::new("sshd-bridge");
    let reservation = TcpListener::bind("127.0.0.1:0").expect("reserve SSH port");
    let address = reservation.local_addr().expect("read reserved address");

    let child = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", scratch.path())
        .args([
            "--applet",
            "sshd",
            "--",
            "--listen",
            &address.to_string(),
            "--workdir",
        ])
        .arg(scratch.path())
        .args(["--store-mode", "off", "--no-relay"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start sshd");
    drop(reservation);

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if TcpStream::connect(address).is_ok() {
            break;
        }
        assert!(Instant::now() < deadline, "sshd did not start");
        thread::sleep(Duration::from_millis(10));
    }

    let base = scratch.path().join(".axe-bridge");
    assert!(base.is_dir(), "sshd did not publish the applet bridge");
    let bin = base.join("bin");
    assert_eq!(
        fs::read_link(bin.join("axe")).expect("read bridge axe symlink"),
        PathBuf::from(env!("CARGO_BIN_EXE_axe"))
            .canonicalize()
            .expect("canonicalize AXE executable")
    );
    assert!(
        !bin.join("curl").exists(),
        "disabled Store command was published into the SSH bridge"
    );
    assert!(
        !scratch.path().join(".axe-store").exists()
            && !scratch.path().join(".cache/axe/.axe-store").exists(),
        "disabled Store initialized SSH storage"
    );

    // A shell started with the bridge marker reuses it and prepends its path.
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", scratch.path())
        .env("PATH", "/nonexistent")
        .env("AXE_APPLET_DIR", &bin)
        .args([
            "--norc",
            "--noprofile",
            "--no-config",
            "-c",
            "printf %s \"$PATH\"",
        ])
        .output()
        .expect("run shell with bridge marker");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let path = String::from_utf8(output.stdout).expect("PATH output is UTF-8");
    let bin_string = bin.to_string_lossy();
    assert!(
        path.starts_with(&*bin_string),
        "PATH {path} does not start with {bin_string}"
    );

    // BusyBox-style dispatch with a bare argv[0] resolves through the bridge
    // symlinks, exercising the inode-based managed-applet check.
    {
        use std::os::unix::process::CommandExt as _;
        let output = Command::new(bin.join("ls"))
            .env_clear()
            .env("HOME", scratch.path())
            .env("PATH", "/nonexistent")
            .env("AXE_APPLET_DIR", &bin)
            .arg0("ls")
            .arg("--version")
            .output()
            .expect("run applet through bridge");
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let output = stop_process_after_ready(child, address);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn unlinked_binary_launches_embedded_shell() {
    use std::os::fd::AsRawFd;

    let scratch = Scratch::new("unlinked-shell");
    let copy = scratch.path().join("axe");
    fs::copy(env!("CARGO_BIN_EXE_axe"), &copy).expect("copy axe binary");
    let executable = fs::File::open(&copy).expect("retain axe executable");
    fs::remove_file(&copy).expect("unlink axe binary");

    let launch = || {
        Command::new(format!("/proc/self/fd/{}", executable.as_raw_fd()))
            .env_clear()
            .env("HOME", scratch.path())
            .env("PATH", "/nonexistent")
            .env("AXE_STORE_DIR", scratch.path().join("store"))
            .env("AXE_STORE_URL", "http://127.0.0.1:9")
            .env("AXE_STORE_ADDRESSES", "127.0.0.1")
            .args([
                "--no-config",
                "--norc",
                "--noprofile",
                "-c",
                "printf 'b\\na\\na\\n' | sort | uniq",
            ])
            .output()
    };
    // A test thread that forked while the copy was open for writing holds the
    // descriptor until its child execs; exec fails with ETXTBSY meanwhile.
    let mut output = launch();
    for _ in 0..100 {
        match &output {
            Err(error) if error.raw_os_error() == Some(libc::ETXTBSY) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
                output = launch();
            }
            _ => break,
        }
    }
    let output = output.expect("launch Brush through retained executable");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"a\nb\n");
}

#[test]
fn commands_is_queryable_with_bundled_jq_inside_shell() {
    let scratch = Scratch::new("commands");
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", scratch.path())
        .env("PATH", "/nonexistent")
        .args([
            "--norc",
            "--noprofile",
            "-c",
            "commands | jq -c '{schema, schema_version, keys: (keys | sort), invalid_availability: [.commands[] | select(.availability != \"local\" and .availability != \"on_demand\" and .availability != \"blocked\") | .name], invalid_bundled_categories: [.commands[] | select(.source == \"bundled\") | select(.category as $category | [\"files\", \"text\", \"archives\", \"storage\", \"process\", \"system\", \"network\", \"containers\", \"debugging\", \"security\", \"terminal\", \"runtime\", \"axe\"] | index($category) == null) | .name], categories: ([.commands[] | select(.name == \"chmod\" or .name == \"cp\" or .name == \"df\" or .name == \"dnsdomainname\" or .name == \"env\" or .name == \"gunzip\" or .name == \"tar\") | {name, category, alias_of}] | sort_by(.name)), examples: ([.commands[] | select(.name == \"doctor\" or .name == \"goblin\" or .name == \"jq\") | {name, source, category, availability, local_path_type: (.local_path | type)}] | sort_by(.name))}'",
        ])
        .output()
        .expect("query commands from the bundled shell");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("commands output is JSON");
    assert_eq!(
        actual,
        serde_json::json!({
            "schema": "axe_commands",
            "schema_version": 1,
            "keys": ["commands", "schema", "schema_version"],
            "invalid_availability": [],
            "invalid_bundled_categories": [],
            "categories": [
                {"name": "chmod", "category": "security", "alias_of": null},
                {"name": "cp", "category": "files", "alias_of": null},
                {"name": "df", "category": "storage", "alias_of": null},
                {"name": "dnsdomainname", "category": "system", "alias_of": "hostname"},
                {"name": "env", "category": "terminal", "alias_of": null},
                {"name": "gunzip", "category": "archives", "alias_of": "gzip"},
                {"name": "tar", "category": "archives", "alias_of": null}
            ],
            "examples": [
                {
                    "name": "doctor",
                    "source": "bundled",
                    "category": "axe",
                    "availability": "local",
                    "local_path_type": "string"
                },
                {
                    "name": "goblin",
                    "source": "bundled",
                    "category": "debugging",
                    "availability": "local",
                    "local_path_type": "string"
                },
                {
                    "name": "jq",
                    "source": "bundled",
                    "category": "text",
                    "availability": "local",
                    "local_path_type": "string"
                },
            ]
        })
    );
}

#[cfg(target_os = "linux")]
#[test]
fn doctor_reports_readable_shell_state_and_selected_environment() {
    let scratch = Scratch::new("doctor");
    let home = scratch.path().join("home");
    let work = scratch.path().join("work");
    let inner = work.join("inner");
    fs::create_dir(&home).expect("create isolated home");
    fs::create_dir_all(&inner).expect("create doctor work directory");
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env_clear()
        .env("HOME", &home)
        .env("AXE_WORK_DIR", &work)
        .env("AXE_DOCTOR_IGNORED", "not-part-of-doctor-output")
        .env("PATH", "/nonexistent")
        .args([
            "--norc",
            "--noprofile",
            "-c",
            "cd \"$AXE_WORK_DIR/inner\"; doctor --json >\"$AXE_WORK_DIR/report.json\"",
        ])
        .output()
        .expect("run doctor from the bundled shell");

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_bytes = fs::read(work.join("report.json")).expect("read doctor report");
    assert!(
        !report_bytes
            .windows(b"AXE_DOCTOR_IGNORED".len())
            .any(|window| window == b"AXE_DOCTOR_IGNORED")
    );
    assert!(
        !report_bytes
            .windows(b"not-part-of-doctor-output".len())
            .any(|window| window == b"not-part-of-doctor-output")
    );
    let report: serde_json::Value =
        serde_json::from_slice(&report_bytes).expect("doctor report is JSON");
    assert_eq!(report["schema"], "axe_doctor");
    assert_eq!(report["schema_version"], 5);
    assert_eq!(report["scope"], "shell");
    assert_eq!(
        report["shell"]["current_cwd"]["value"],
        inner.to_string_lossy().as_ref()
    );
    assert_eq!(
        report["filesystem"]["path"]["value"],
        work.to_string_lossy().as_ref()
    );
    assert!(
        report["launch"]["argv0"]["value"].is_string(),
        "UTF-8 argv[0] must be a plain string: {}",
        report["launch"]["argv0"]
    );
    let variables = report["environment"]["variables"]
        .as_array()
        .expect("environment list");
    let names = variables
        .iter()
        .map(|entry| {
            entry["name"]
                .as_str()
                .expect("environment name is a string")
        })
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "HOME",
            "USER",
            "LOGNAME",
            "SHELL",
            "AXE",
            "AXE_SHELL",
            "PATH",
            "AXE_WORK_DIR",
            "AXE_STORE_MODE",
            "AXE_APPLET_DIR",
            "XDG_RUNTIME_DIR",
            "TMPDIR",
            "LANG",
            "LC_ALL",
            "TERM",
        ]
    );
    let axe_variable = variables
        .iter()
        .find(|entry| entry["name"] == "AXE")
        .expect("AXE marker is reported");
    assert_eq!(axe_variable["value"]["status"], "available");
    assert_eq!(axe_variable["value"]["value"], "true");
    let home_variable = variables
        .iter()
        .find(|entry| entry["name"] == "HOME")
        .expect("HOME is reported");
    assert_eq!(home_variable["value"]["status"], "available");
    assert_eq!(
        home_variable["value"]["value"],
        home.to_string_lossy().as_ref()
    );
    assert_eq!(report["filesystem"]["cleanup"]["value"], true);
    assert_eq!(report["filesystem"]["create_directory"]["value"], true);
    assert_eq!(report["filesystem"]["create_file"]["value"], true);
    assert_eq!(report["filesystem"]["write_file"]["value"], true);
    assert_eq!(report["filesystem"]["sync_file"]["value"], true);

    assert!(
        fs::read_dir(&work)
            .expect("read doctor work directory")
            .all(|entry| !entry
                .expect("read work entry")
                .file_name()
                .to_string_lossy()
                .starts_with(".axe-doctor-")),
        "doctor left a probe artifact"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn ps_accepts_conventional_auxww_options() {
    let scratch = Scratch::new("ps-auxww-options");
    let output = offline_axe(&scratch)
        .args(["ps", "auxww"])
        .output()
        .expect("run ps auxww");

    assert!(
        output.status.success(),
        "ps auxww failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("ps output is UTF-8");
    let header = stdout.lines().next().expect("ps prints a header");
    assert_eq!(
        header.split_whitespace().collect::<Vec<_>>(),
        [
            "USER", "PID", "%CPU", "%MEM", "VSZ", "RSS", "TTY", "STAT", "START", "TIME", "COMMAND"
        ]
    );
}

#[cfg(unix)]
#[test]
fn busybox_alias_prepends_configured_arguments() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("busybox");
    let alias = scratch.path().join("egrep");
    symlink(env!("CARGO_BIN_EXE_axe"), &alias).expect("create applet symlink");
    fs::write(scratch.path().join("input"), b"needle\n").expect("write grep input");

    let output = Command::new(alias)
        .arg("n(ee|ex)dle")
        .arg(scratch.path().join("input"))
        .output()
        .expect("run busybox alias");

    assert!(output.status.success());
    assert_eq!(output.stdout, b"needle\n");
}

#[cfg(target_os = "linux")]
#[test]
fn vzik_collect_profile_is_an_ordered_protocol_v5_stream() {
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .args(["vzik", "collect"])
        .output()
        .expect("run bundled vzik collect");

    let records = String::from_utf8(output.stdout)
        .expect("vzik output is UTF-8 JSONL")
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("valid JSON record"))
        .collect::<Vec<_>>();
    assert!(records.iter().all(|record| {
        record["schema"] == "raskop/vzik-collection" && record["schema_version"] == 5
    }));
    let expected_status = match records
        .last()
        .and_then(|record| record["collection_outcome"].as_str())
    {
        Some("complete") => 0,
        Some("degraded") => 3,
        other => panic!("unexpected terminal outcome: {other:?}"),
    };
    assert_eq!(
        output.status.code(),
        Some(expected_status),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        records.first().and_then(|record| record["type"].as_str()),
        Some("stream_start")
    );
    assert_eq!(records[0]["command_id"], "baseline");
    assert_eq!(
        records.last().and_then(|record| record["type"].as_str()),
        Some("stream_end")
    );
    for (seq, record) in records.iter().enumerate() {
        assert_eq!(record["seq"], seq as u64);
    }
    let capabilities = records
        .iter()
        .filter(|record| record["type"] == "capability_start")
        .map(|record| record["capability"].as_str().expect("capability ID"))
        .collect::<Vec<_>>();
    assert_eq!(
        capabilities,
        [
            "host.info",
            "kernel.info",
            "kernel.modules",
            "kernel.sysctls",
            "security.posture",
            "process.list",
            "network.interfaces",
            "network.addresses",
            "network.resolvers",
            "network.routes",
            "network.neighbors",
            "network.sockets",
            "network.firewall",
            "mount.list",
            "cgroup.inspect",
            "user.list",
            "group.list",
            "auth.posture",
            "sudo.rules",
            "package.list",
            "service.list",
            "schedule.list",
            "systemctl.list",
            "dbus.list",
            "container.list",
            "container.inspect",
            "porto.list",
            "porto.inspect",
            "ssh.server_config",
            "ssh.authorized_keys",
        ]
    );
    let socket_request = records
        .iter()
        .find(|record| {
            record["type"] == "capability_start" && record["capability"] == "network.sockets"
        })
        .map(|record| &record["request"])
        .expect("network socket request");
    assert_eq!(
        socket_request["socket_selection"],
        "inet_all_unix_listeners"
    );
    let systemd_request = records
        .iter()
        .find(|record| {
            record["type"] == "capability_start" && record["capability"] == "systemctl.list"
        })
        .map(|record| &record["request"])
        .expect("systemd request");
    assert_eq!(
        systemd_request["excluded_unit_types"],
        serde_json::json!(["device"])
    );
}

#[cfg(target_os = "linux")]
#[test]
fn vzik_targeted_file_read_is_chunked_and_bounded() {
    let scratch = Scratch::new("vzik-file-read");
    let path = scratch.path().join("evidence");
    fs::write(&path, b"abcdef").expect("write evidence");
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .args(["vzik", "file", "read"])
        .arg(&path)
        .args(["--max-bytes", "5"])
        .output()
        .expect("run bundled vzik file read");

    assert_eq!(
        output.status.code(),
        Some(3),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let records = String::from_utf8(output.stdout)
        .expect("vzik output is UTF-8 JSONL")
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).expect("valid JSON record"))
        .collect::<Vec<_>>();
    assert!(records.iter().all(|record| record["schema_version"] == 5));
    let data = records
        .iter()
        .find(|record| record["type"] == "data")
        .expect("file chunk");
    assert_eq!(data["data"]["content"], "abcde");
    assert_eq!(data["data"]["bytes"], 5);
    let end = records
        .iter()
        .find(|record| record["type"] == "capability_end")
        .expect("capability end");
    assert_eq!(end["outcome"], "partial");
    assert_eq!(end["limits_hit"], serde_json::json!(["max_bytes"]));
    let stream_end = records.last().expect("stream end");
    assert_eq!(stream_end["type"], "stream_end");
    assert_eq!(stream_end["collection_outcome"], "degraded");
}

fn run_jq(args: &[&str], input: &[u8]) -> std::process::Output {
    run_with_input(
        Command::new(env!("CARGO_BIN_EXE_axe"))
            .args(["--applet", "jq", "--"])
            .args(args),
        input,
    )
}

#[test]
fn jq_map_transformation_is_compatible() {
    let output = run_jq(
        &[".items | map(.name)"],
        br#"{"items":[{"name":"one"},{"name":"two"}]}"#,
    );
    assert!(output.status.success());
    assert_eq!(output.stdout, b"[\n  \"one\",\n  \"two\"\n]\n");
}

#[test]
fn jq_select_filtering_is_compatible() {
    let output = run_jq(
        &["select(.enabled)"],
        b"{\"enabled\":true}\n{\"enabled\":false}\n",
    );
    assert!(output.status.success());
    assert_eq!(output.stdout, b"{\n  \"enabled\": true\n}\n");
}

#[test]
fn jq_string_argument_binding_is_compatible() {
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env("X", "value")
        .args([
            "--norc",
            "--noprofile",
            "-c",
            "printf '%s\\n' '{\"foo\":null}' | jq --arg x \"$X\" '.foo = $x'",
        ])
        .output()
        .expect("run jq --arg through shell");
    assert!(output.status.success());
    assert_eq!(output.stdout, b"{\n  \"foo\": \"value\"\n}\n");
}

#[test]
fn jq_json_argument_binding_is_compatible() {
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env("X", r#"{"nested":true}"#)
        .args([
            "--norc",
            "--noprofile",
            "-c",
            "printf '%s\\n' '{\"foo\":null}' | jq --argjson x \"$X\" '.foo = $x'",
        ])
        .output()
        .expect("run jq --argjson through shell");
    assert!(output.status.success());
    assert_eq!(
        output.stdout,
        b"{\n  \"foo\": {\n    \"nested\": true\n  }\n}\n"
    );
}

#[test]
fn jq_null_input_construction_is_compatible() {
    let output = run_jq(&["-n", r#"{foo: "bar"}"#], b"");
    assert!(output.status.success());
    assert_eq!(output.stdout, b"{\n  \"foo\": \"bar\"\n}\n");
}

#[cfg(target_os = "linux")]
#[test]
fn blkid_probes_ext4_metadata_from_a_regular_file() {
    let scratch = Scratch::new("blkid-ext4");
    let image = scratch.path().join("ext4.img");
    let mut bytes = vec![0u8; 2048];
    bytes[1024..1028].copy_from_slice(&2048u32.to_le_bytes());
    bytes[1028..1032].copy_from_slice(&16_384u32.to_le_bytes());
    bytes[1044..1048].copy_from_slice(&1u32.to_le_bytes());
    bytes[1056..1060].copy_from_slice(&8192u32.to_le_bytes());
    bytes[1064..1068].copy_from_slice(&1024u32.to_le_bytes());
    bytes[1100..1104].copy_from_slice(&1u32.to_le_bytes());
    bytes[1112..1114].copy_from_slice(&128u16.to_le_bytes());
    bytes[1080..1082].copy_from_slice(&[0x53, 0xef]);
    bytes[1120..1124].copy_from_slice(&0x40u32.to_le_bytes());
    bytes[1144..1150].copy_from_slice(b"volume");
    fs::write(&image, bytes).expect("write ext4 fixture");
    fs::OpenOptions::new()
        .write(true)
        .open(&image)
        .expect("open ext4 fixture")
        .set_len(16 * 1024 * 1024)
        .expect("size ext4 fixture");

    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .args(["--applet", "blkid", "--", "-o", "export"])
        .arg(&image)
        .output()
        .expect("probe filesystem image");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("blkid output is UTF-8");
    assert!(stdout.contains("LABEL=volume\n"), "output: {stdout}");
    assert!(stdout.contains("TYPE=ext4\n"), "output: {stdout}");
}

#[cfg(target_os = "linux")]
#[test]
fn inotifywait_reports_created_file() {
    let scratch = Scratch::new("inotifywait-create");
    let child = Command::new(env!("CARGO_BIN_EXE_axe"))
        .args([
            "--applet",
            "inotifywait",
            "--",
            "-q",
            "-t",
            "3",
            "-e",
            "create",
            "--format",
            "%e:%f",
        ])
        .arg(scratch.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start inotifywait");
    std::thread::sleep(std::time::Duration::from_millis(500));
    fs::write(scratch.path().join("created"), b"payload").expect("create watched file");
    let output = child.wait_with_output().expect("wait for inotifywait");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"CREATE:created\n");
}

#[cfg(target_os = "linux")]
#[test]
fn fsnotify_applets_are_bundled_and_report_fanotify_failures() {
    for applet in ["fsnotifywait", "fsnotifywatch"] {
        let help = Command::new(env!("CARGO_BIN_EXE_axe"))
            .args(["--applet", applet, "--", "--help"])
            .env("PATH", "/nonexistent")
            .env("AXE_STORE_MODE", "off")
            .output()
            .expect("run fsnotify help");
        assert!(help.status.success(), "{applet}: {:?}", help.stderr);
        assert!(
            String::from_utf8_lossy(&help.stdout).contains(applet),
            "{applet}: {:?}",
            help.stdout
        );
    }

    let scratch = Scratch::new("fsnotifywait-fanotify");
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .args([
            "--applet",
            "fsnotifywait",
            "--",
            "-q",
            "-t",
            "1",
            "-e",
            "create",
        ])
        .arg(scratch.path())
        .env("PATH", "/nonexistent")
        .env("AXE_STORE_MODE", "off")
        .output()
        .expect("run fsnotifywait");
    assert!(
        matches!(output.status.code(), Some(1) | Some(2)),
        "{output:?}"
    );
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("unknown bundled command"),
        "{:?}",
        output.stderr
    );
}
