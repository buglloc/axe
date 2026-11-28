#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn path_lookup_uses_the_command_scope_and_shell_working_directory() {
    let root = Scratch(
        Path::new(env!("CARGO_BIN_EXE_axe"))
            .parent()
            .unwrap()
            .join(format!("axe-shell-path-{}", std::process::id())),
    );
    fs::create_dir(&root.0).unwrap();
    for (directory, output) in [("first/bin", "first"), ("second/bin", "second")] {
        let directory = root.0.join(directory);
        fs::create_dir_all(&directory).unwrap();
        let command = directory.join("axe_path_probe");
        fs::write(&command, format!("#!/bin/sh\nprintf '%s\\n' {output}\n")).unwrap();
        fs::set_permissions(&command, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .env("AXE_STORE_MODE", "off")
        .env("PATH", "/nonexistent")
        .current_dir(&root.0)
        .args([
            "--no-config",
            "--norc",
            "--noprofile",
            "-c",
            r#"
PATH="$PWD/first/bin"
axe_path_probe
PATH="$PWD/second/bin" axe_path_probe
axe_path_probe
PATH=/nonexistent axe_path_probe
printf 'temporary:%s\n' "$?"
PATH=/nonexistent
axe_path_probe
printf 'persistent:%s\n' "$?"
cd first || exit 1
PATH=bin
axe_path_probe
cd ../second || exit 1
axe_path_probe
cd bin || exit 1
PATH=
axe_path_probe
unset PATH
axe_path_probe
printf 'unset:%s\n' "$?"
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"first\nsecond\nfirst\ntemporary:127\npersistent:127\nfirst\nsecond\nsecond\nunset:127\n"
    );
}
