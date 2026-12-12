#![cfg(unix)]

use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn fixture() -> PathBuf {
    let root = std::env::temp_dir().join(format!("axe-tree-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir(&root).unwrap();
    for name in [
        OsString::from_vec(b"back\\slash".to_vec()),
        OsString::from_vec(b"control\x01".to_vec()),
        OsString::from_vec(b"invalid\xff".to_vec()),
        OsString::from_vec(b"line\nname".to_vec()),
        OsString::from("space name"),
        OsString::from("é"),
    ] {
        fs::write(root.join(name), b"x").unwrap();
    }
    root
}

fn run_tree(locale: &str, flags: &[&str], root: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_axe"))
        .args(["--applet", "tree", "--", "-n", "-i", "--noreport"])
        .args(flags)
        .arg(root)
        .env_clear()
        .env("AXE_STORE_MODE", "off")
        .env("PATH", "/nonexistent")
        .env("HOME", "/tmp")
        .env("TZ", "UTC")
        .env("LC_ALL", locale)
        .output()
        .unwrap()
}

fn expected(root: &Path, locale: &str, raw: bool, quote: bool) -> Vec<u8> {
    let mut output = root.as_os_str().as_bytes().to_vec();
    output.push(b'\n');
    let utf8 = locale == "C.UTF-8";
    let names: &[&[u8]] = if raw {
        &[
            b"back\\slash\n",
            b"control\x01\n",
            b"invalid\xff\n",
            b"line\nname\n",
            b"space name\n",
            "é\n".as_bytes(),
        ]
    } else if utf8 && quote {
        &[
            b"back\\slash\n",
            b"control?\n",
            b"invalid?\n",
            b"line?name\n",
            b"space name\n",
            "é\n".as_bytes(),
        ]
    } else if utf8 {
        &[
            b"back\\slash\n",
            b"control\\001\n",
            b"invalid\\377\n",
            b"line\\012name\n",
            b"space name\n",
            "é\n".as_bytes(),
        ]
    } else {
        &[
            b"back\\\\slash\n",
            b"control\\001\n",
            b"invalid\\377\n",
            b"line\\nname\n",
            b"space\\ name\n",
            b"\\303\\251\n",
        ]
    };
    for name in names {
        output.extend_from_slice(name);
    }
    output
}

#[test]
fn tree_name_quoting_matches_locale_and_flags() {
    let root = fixture();
    for (locale, flags, raw, quote) in [
        ("C", &[][..], false, false),
        ("C", &["-N"][..], true, false),
        ("C", &["-q"][..], false, true),
        ("C.UTF-8", &[][..], false, false),
        ("C.UTF-8", &["-N"][..], true, false),
        ("C.UTF-8", &["-q"][..], false, true),
        ("C.UTF-8", &["-Nq"][..], true, true),
        ("zz_ZZ.UTF-8", &[][..], false, false),
        ("zz_ZZ.UTF-8", &["-N"][..], true, false),
        ("zz_ZZ.UTF-8", &["-q"][..], false, true),
        ("zz_ZZ.UTF-8", &["-Nq"][..], true, true),
    ] {
        let output = run_tree(locale, flags, &root);
        assert!(output.status.success(), "{locale} {flags:?}");
        assert_eq!(
            output.stdout,
            expected(&root, locale, raw, quote),
            "{locale} {flags:?}"
        );
    }
    fs::remove_dir_all(root).unwrap();
}

fn color_command(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_axe"));
    command
        .current_dir(root)
        .env_clear()
        .env("AXE_STORE_MODE", "off")
        .env("LC_ALL", "C")
        .args(["--applet", "tree", "--", "-i", "--noreport"]);
    command
}

#[test]
fn colors_wrap_raw_names_and_link_targets_separately() {
    let root = std::env::temp_dir().join(format!("axe-tree-colors-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("dir")).unwrap();
    fs::write(root.join("exec.txt"), b"").unwrap();
    fs::set_permissions(root.join("exec.txt"), fs::Permissions::from_mode(0o711)).unwrap();
    let name = OsString::from_vec(b"raw\xff.txt".to_vec());
    fs::write(root.join(&name), b"").unwrap();
    symlink(&name, root.join("link")).unwrap();
    symlink("missing", root.join("broken")).unwrap();
    let run = |link: &str| {
        let output = color_command(&root)
            .args(["-CN", "."])
            .env("TERM", "xterm")
            .env("LS_COLORS", "di=99")
            .env(
                "TREE_COLORS",
                format!("di=34:fi=00:or=31:mi=37:ex=01;32:*.txt=35:*txt=33:ln={link}"),
            )
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        output.stdout
    };
    for (link, code) in [("36", "36"), ("target", "00")] {
        let mut expected = format!(
            "\x1b[34m.\x1b[0m\n\x1b[31mbroken\x1b[0m -> \x1b[37mmissing\x1b[0m\n\
             \x1b[34mdir\x1b[0m\n\x1b[01;32mexec.txt\x1b[0m\n\x1b[{code}mlink\x1b[0m -> "
        )
        .into_bytes();
        expected.extend_from_slice(b"\x1b[33mraw\xff.txt\x1b[0m\n\x1b[33mraw\xff.txt\x1b[0m\n");
        assert_eq!(run(link), expected, "ln={link}");
    }
    symlink("dir", root.join("sub")).unwrap();
    let output = color_command(&root)
        .args(["-CF", "dir"])
        .env("TERM", "xterm")
        .env("TREE_COLORS", "di=34")
        .output()
        .unwrap();
    assert_eq!(output.stdout, b"\x1b[34mdir\x1b[0m/\n");
    let output = color_command(&root).args(["-Fp", "."]).output().unwrap();
    assert!(String::from_utf8_lossy(&output.stdout).contains("[lrwxrwxrwx]  sub -> dir/\n"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn fromfile_classifies_the_input_and_counts_visible_directories() {
    let root = std::env::temp_dir().join(format!("axe-tree-input-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("listing"), "top/file\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_axe"))
        .current_dir(&root)
        .env_clear()
        .env("AXE_STORE_MODE", "off")
        .args(["--applet", "tree", "--", "-iFd", "--fromfile", "listing"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"listing\ntop/\n\n2 directories\n");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn color_selection_respects_terminal_environment_and_force_flags() {
    let root = std::env::temp_dir().join(format!("axe-tree-tty-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    let plain = b".\nsub\n".as_slice();
    let custom = b"<33>.<0>\n<33>sub<0>\n".as_slice();
    let default = b"\x1b[01;34m.\x1b[0m\n\x1b[01;34msub\x1b[0m\n".as_slice();
    let palette = "lc=<:rc=>:di=33";
    for (flag, env, expected) in [
        ("-C", &[][..], plain),
        ("-C", &[("LS_COLORS", palette)][..], plain),
        (
            "-i",
            &[("TERM", "xterm"), ("LS_COLORS", palette)][..],
            plain,
        ),
        ("-C", &[("TERM", "dumb")][..], default),
        (
            "-Cn",
            &[("TERM", "xterm"), ("LS_COLORS", palette)][..],
            custom,
        ),
        (
            "-nC",
            &[("TERM", "xterm"), ("LS_COLORS", palette), ("NO_COLOR", "1")][..],
            custom,
        ),
        (
            "-C",
            &[
                ("TERM", "xterm"),
                ("LS_COLORS", palette),
                ("TREE_COLORS", ""),
            ][..],
            default,
        ),
    ] {
        let output = color_command(&root)
            .arg(flag)
            .envs(env.iter().copied())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, expected, "{flag} {env:?}");
    }

    // tree checks stdout even when the listing itself goes to -o.
    let terminal = nix::pty::openpty(None, None).unwrap();
    let report = root.join(".report");
    for (flag, no_color, expected) in [("-i", "", custom), ("-i", "1", plain), ("-n", "", plain)] {
        let output = color_command(&root)
            .args([flag, "-o"])
            .arg(&report)
            .env("TERM", "xterm")
            .env("LS_COLORS", palette)
            .env("NO_COLOR", no_color)
            .stdout(Stdio::from(terminal.slave.try_clone().unwrap()))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            fs::read(&report).unwrap(),
            expected,
            "{flag} NO_COLOR={no_color}"
        );
    }
    fs::remove_dir_all(root).unwrap();
}
