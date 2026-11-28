use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
#[cfg(unix)]
use std::ffi::CStr;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use diffutilslib::params::{self, Format};
use gix_imara_diff::{Algorithm, Diff, NoSliderHeuristic, Token};
use jiff::{Timestamp, tz::TimeZone};
use onig::{
    EncodedBytes, MatchParam, Regex, RegexOptions, SearchOptions, Syntax, SyntaxBehavior,
    SyntaxOperator,
};
#[cfg(not(unix))]
use unicode_width::UnicodeWidthChar;

use super::date_format::write_minute_offset;

#[derive(Default)]
struct DiffOptions {
    params: params::Params,
    recursive: bool,
    new_file: bool,
    unidirectional_new_file: bool,
    text: bool,
    ignore_case: bool,
    ignore_all_space: bool,
    ignore_space_change: bool,
    ignore_tab_expansion: bool,
    ignore_trailing_space: bool,
    strip_trailing_cr: bool,
    ignore_blank_lines: bool,
    minimal: bool,
    horizon_lines: usize,
    initial_tab: bool,
    left_column: bool,
    suppress_common_lines: bool,
    ignore_matching: Vec<Regex>,
    labels: Vec<OsString>,
    command_options: Vec<OsString>,
}

pub fn diff(args: Vec<OsString>) -> i32 {
    let mut options = match parse_diff(args) {
        Ok(Some(options)) => options,
        Ok(None) => return 0,
        Err(error) => {
            eprintln!("diff: {error}");
            return 2;
        }
    };
    let from = Path::new(&options.params.from);
    let to = Path::new(&options.params.to);
    let from_metadata = fs::metadata(from);
    let to_metadata = fs::metadata(to);
    let from_directory = from_metadata.as_ref().is_ok_and(fs::Metadata::is_dir);
    let to_directory = to_metadata.as_ref().is_ok_and(fs::Metadata::is_dir);
    let from_missing = (options.new_file || options.unidirectional_new_file)
        && from != Path::new("-")
        && from_metadata
            .as_ref()
            .is_err_and(|error| error.kind() == io::ErrorKind::NotFound);
    let to_missing = options.new_file
        && to != Path::new("-")
        && to_metadata
            .as_ref()
            .is_err_and(|error| error.kind() == io::ErrorKind::NotFound);
    if (from_directory && (to_directory || to_missing)) || (to_directory && from_missing) {
        return directory_diff(&options, from, to, &mut BTreeSet::new());
    }
    if from_directory && let Some(name) = to.file_name() {
        options.params.from = from.join(name).into_os_string();
    } else if to_directory && let Some(name) = from.file_name() {
        options.params.to = to.join(name).into_os_string();
    }
    match compare_diff_files(&options, &options.params.from, &options.params.to) {
        Ok((output, status, _)) => write_output("diff", &output, status),
        Err(error) => {
            eprintln!("diff: {error}");
            2
        }
    }
}
#[derive(Default)]
struct SdiffOptions {
    diff: DiffOptions,
    output: Option<OsString>,
}

pub fn sdiff(args: Vec<OsString>) -> i32 {
    let options = match parse_sdiff(args) {
        Ok(Some(options)) => options,
        Ok(None) => return 0,
        Err(error) => {
            eprintln!("sdiff: {error}");
            return 2;
        }
    };
    let left = match read_diff_operand(&options.diff.params.from, false) {
        Ok(data) => data,
        Err(error) => {
            eprintln!("sdiff: {error}");
            return 2;
        }
    };
    let right = match read_diff_operand(&options.diff.params.to, false) {
        Ok(data) => data,
        Err(error) => {
            eprintln!("sdiff: {error}");
            return 2;
        }
    };
    if !options.diff.text && (left.contains(&0) || right.contains(&0)) {
        if let Some(output) = &options.output
            && let Err(error) = fs::File::create(output)
        {
            eprintln!("sdiff: {}: {error}", Path::new(output).display());
            return 2;
        }
        if left == right {
            return 0;
        }
        let from = &options.diff.params.from;
        let to = &options.diff.params.to;
        let mut output = Vec::with_capacity(
            b"Binary files ".len()
                + from.as_encoded_bytes().len()
                + b" and ".len()
                + to.as_encoded_bytes().len()
                + b" differ\n".len(),
        );
        output.extend_from_slice(b"Binary files ");
        append_names(&mut output, from, to, b" differ\n");
        return write_output("sdiff", &output, 1);
    }
    let from_lines = split_lines(&left);
    let to_lines = split_lines(&right);
    let changes = match diff_changes(&from_lines, &to_lines, &options.diff) {
        Ok(changes) => changes,
        Err(error) => {
            eprintln!("sdiff: {error}");
            return 2;
        }
    };
    if let Some(output) = options.output {
        return match sdiff_merge(
            &options.diff,
            &from_lines,
            &to_lines,
            &changes,
            Path::new(&output),
        ) {
            Ok(status) => status,
            Err(error) => {
                eprintln!("sdiff: {error}");
                2
            }
        };
    }
    let mut output = Vec::new();
    render_side_by_side(
        &mut output,
        &from_lines,
        &to_lines,
        &changes,
        &options.diff.params,
        SideRenderOptions {
            left_column: options.diff.left_column,
            suppress_common_lines: options.diff.suppress_common_lines,
            locale: side_locale(),
        },
    );
    write_output(
        "sdiff",
        &output,
        i32::from(changes.iter().any(|change| !change.ignored)),
    )
}

fn parse_sdiff(args: Vec<OsString>) -> Result<Option<SdiffOptions>, String> {
    let mut options = SdiffOptions::default();
    let mut files = Vec::new();
    let mut iter = args.into_iter();
    options.diff.params.executable = iter.next().unwrap_or_else(|| "sdiff".into());
    let mut operands = false;
    while let Some(argument) = iter.next() {
        if operands || argument == "-" || !argument.as_encoded_bytes().starts_with(b"-") {
            files.push(argument);
            continue;
        }
        if argument == "--" {
            operands = true;
            continue;
        }
        let text = argument.to_str().ok_or("invalid option encoding")?;
        if informational_option(text, "sdiff", "Usage: sdiff [OPTION]... FILE1 FILE2") {
            return Ok(None);
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            let value = match name {
                "output" | "width" | "tabsize" | "ignore-matching-lines" => {
                    Some(attached.map(OsString::from).map_or_else(
                        || {
                            iter.next()
                                .ok_or_else(|| format!("option '--{name}' requires an argument"))
                        },
                        Ok,
                    )?)
                }
                _ => None,
            };
            if attached.is_some()
                && !matches!(
                    name,
                    "output" | "width" | "tabsize" | "ignore-matching-lines"
                )
            {
                return Err(format!("option '--{name}' doesn't allow an argument"));
            }
            match name {
                "output" => options.output = value,
                "ignore-case" => options.diff.ignore_case = true,
                "ignore-tab-expansion" => options.diff.ignore_tab_expansion = true,
                "ignore-trailing-space" => options.diff.ignore_trailing_space = true,
                "ignore-space-change" => options.diff.ignore_space_change = true,
                "ignore-all-space" => options.diff.ignore_all_space = true,
                "ignore-blank-lines" => options.diff.ignore_blank_lines = true,
                "ignore-matching-lines" => options
                    .diff
                    .ignore_matching
                    .push(ignore_regex(value.as_deref().unwrap())?),
                "strip-trailing-cr" => options.diff.strip_trailing_cr = true,
                "text" => options.diff.text = true,
                "width" => {
                    options.diff.params.width = positive_number(value.as_deref().unwrap(), "width")?
                }
                "tabsize" => {
                    options.diff.params.tabsize =
                        positive_number(value.as_deref().unwrap(), "tabsize")?
                }
                "left-column" => options.diff.left_column = true,
                "suppress-common-lines" => options.diff.suppress_common_lines = true,
                "expand-tabs" => options.diff.params.expand_tabs = true,
                "minimal" => options.diff.minimal = true,
                "speed-large-files" => {}
                "diff-program" => return Err("unsupported option '--diff-program'".into()),
                _ => return Err(format!("unrecognized option '{text}'")),
            }
            continue;
        }
        for (offset, flag) in text[1..].char_indices() {
            let rest = &text[offset + 2..];
            match flag {
                'a' => options.diff.text = true,
                'i' => options.diff.ignore_case = true,
                'E' => options.diff.ignore_tab_expansion = true,
                'Z' => options.diff.ignore_trailing_space = true,
                'b' => options.diff.ignore_space_change = true,
                'W' => options.diff.ignore_all_space = true,
                'B' => options.diff.ignore_blank_lines = true,
                'd' => options.diff.minimal = true,
                'H' => {}
                'l' => options.diff.left_column = true,
                's' => options.diff.suppress_common_lines = true,
                't' => options.diff.params.expand_tabs = true,
                'w' => {
                    let value = if rest.is_empty() {
                        iter.next().ok_or("option requires an argument -- 'w'")?
                    } else {
                        OsString::from(rest)
                    };
                    options.diff.params.width = positive_number(&value, "width")?;
                    break;
                }
                'I' => {
                    let value = if rest.is_empty() {
                        iter.next().ok_or("option requires an argument -- 'I'")?
                    } else {
                        OsString::from(rest)
                    };
                    options.diff.ignore_matching.push(ignore_regex(&value)?);
                    break;
                }
                'o' => {
                    options.output = Some(if rest.is_empty() {
                        iter.next().ok_or("option requires an argument -- 'o'")?
                    } else {
                        OsString::from(rest)
                    });
                    break;
                }
                _ => return Err(format!("invalid option -- '{flag}'")),
            }
        }
    }
    if files.len() != 2 {
        return Err("exactly two input files are required".into());
    }
    options.diff.params.from = files.remove(0);
    options.diff.params.to = files.remove(0);
    options.diff.params.format = Format::SideBySide;
    Ok(Some(options))
}

fn sdiff_merge(
    options: &DiffOptions,
    from: &[&[u8]],
    to: &[&[u8]],
    changes: &[Change],
    output_path: &Path,
) -> Result<i32, String> {
    let mut merged = Vec::new();
    let mut display = Vec::new();
    let mut old = 0;
    let mut new = 0;
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut status = 0;
    let mut skipped = false;
    let locale = side_locale();
    for change in changes {
        while old < change.old.start && new < change.new.start {
            merged.extend_from_slice(from[old]);
            side_row(
                &mut display,
                Some(from[old]),
                Some(to[new]),
                b' ',
                &options.params,
                options.left_column,
                locale,
            );
            old += 1;
            new += 1;
        }
        let count = change.old.len().max(change.new.len());
        for index in 0..count {
            let left = from[change.old.clone()].get(index).copied();
            let right = to[change.new.clone()].get(index).copied();
            let marker = side_marker(left, right, change.ignored);
            side_row(
                &mut display,
                left,
                right,
                marker,
                &options.params,
                options.left_column,
                locale,
            );
        }
        if change.ignored {
            merged.extend_from_slice(from[change.old.clone()].concat().as_slice());
            old = change.old.end;
            new = change.new.end;
            continue;
        }
        io::stdout()
            .write_all(&display)
            .map_err(|error| format!("write error: {error}"))?;
        display.clear();
        io::stdout()
            .write_all(b"%")
            .map_err(|error| format!("write error: {error}"))?;
        io::stdout()
            .flush()
            .map_err(|error| format!("write error: {error}"))?;
        let mut command = String::new();
        if input
            .read_line(&mut command)
            .map_err(|error| error.to_string())?
            == 0
        {
            status = 2;
            break;
        }
        let command = command.trim();
        match command {
            "l" | "1" => {
                append_lines_bytes(&mut merged, from, &change.old);
                status = 1;
            }
            "r" | "2" => {
                append_lines_bytes(&mut merged, to, &change.new);
                status = 1;
            }
            "s" => {
                skipped = true;
                status = 1;
            }
            "q" => {
                status = 2;
                break;
            }
            "v" => {
                io::stdout()
                    .write_all(b"%")
                    .map_err(|error| format!("write error: {error}"))?;
                io::stdout()
                    .flush()
                    .map_err(|error| format!("write error: {error}"))?;
                let mut next = String::new();
                if input
                    .read_line(&mut next)
                    .map_err(|error| error.to_string())?
                    == 0
                {
                    status = 2;
                    break;
                }
                match next.trim() {
                    "l" | "1" => {
                        append_lines_bytes(&mut merged, from, &change.old);
                        status = 1;
                    }
                    "r" | "2" => {
                        append_lines_bytes(&mut merged, to, &change.new);
                        status = 1;
                    }
                    "s" => {
                        skipped = true;
                        status = 1;
                    }
                    "q" => {
                        status = 2;
                        break;
                    }
                    _ => {
                        status = 2;
                        break;
                    }
                }
            }
            "e" | "eb" => {
                let left = edit_sdiff_lines(&from[change.old.clone()], "left")?;
                let right = edit_sdiff_lines(&to[change.new.clone()], "right")?;
                if left != from[change.old.clone()].concat() {
                    merged.extend_from_slice(&left);
                } else {
                    merged.extend_from_slice(&right);
                }
                status = 1;
            }
            "el" => {
                merged.extend_from_slice(&edit_sdiff_lines(&from[change.old.clone()], "left")?);
                status = 1;
            }
            "er" => {
                merged.extend_from_slice(&edit_sdiff_lines(&to[change.new.clone()], "right")?);
                status = 1;
            }
            _ => {
                status = 2;
                break;
            }
        }
        old = change.old.end;
        new = change.new.end;
    }
    if status != 2 {
        while old < from.len() && new < to.len() {
            merged.extend_from_slice(from[old]);
            old += 1;
            new += 1;
        }
        while old < from.len() {
            merged.extend_from_slice(from[old]);
            old += 1;
        }
        while new < to.len() {
            merged.extend_from_slice(to[new]);
            new += 1;
        }
        io::stdout()
            .write_all(&display)
            .map_err(|error| format!("write error: {error}"))?;
        if skipped && status != 2 {
            io::stdout()
                .write_all(b"%")
                .map_err(|error| format!("write error: {error}"))?;
            status = 2;
        }
    }
    atomic_write_sdiff(output_path, &merged).map_err(|error| error.to_string())?;
    Ok(if changes.is_empty() { 0 } else { status.max(1) })
}

fn append_lines_bytes(output: &mut Vec<u8>, lines: &[&[u8]], range: &Range<usize>) {
    for line in &lines[range.clone()] {
        output.extend_from_slice(line);
    }
}

fn edit_sdiff_lines(lines: &[&[u8]], suffix: &str) -> Result<Vec<u8>, String> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("axe-sdiff-{}-{suffix}-{nonce}", std::process::id()));
    let original = lines.concat();
    fs::write(&path, &original).map_err(|error| error.to_string())?;
    let editor = std::env::var_os("EDITOR").unwrap_or_else(|| "ed".into());
    let result = Command::new(editor)
        .arg(&path)
        .status()
        .map_err(|error| error.to_string())?;
    let content = fs::read(&path).map_err(|error| error.to_string());
    let _ = fs::remove_file(path);
    if !result.success() {
        return Err("editor failed".into());
    }
    content
}

fn atomic_write_sdiff(path: &Path, content: &[u8]) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = parent.join(format!(".axe-sdiff-{}-{nonce}", std::process::id()));
    {
        let mut file = fs::File::create_new(&temporary)?;
        file.write_all(content)?;
        file.sync_all()?;
    }
    fs::rename(&temporary, path)
}

fn parse_diff(args: Vec<OsString>) -> Result<Option<DiffOptions>, String> {
    let mut options = DiffOptions::default();
    let mut files = Vec::new();
    let mut format = None;
    let mut iter = args.into_iter();
    options.params.executable = iter.next().unwrap_or_else(|| "diff".into());
    let mut operands = false;
    while let Some(argument) = iter.next() {
        if operands || argument == "-" || !argument.as_encoded_bytes().starts_with(b"-") {
            files.push(argument);
            continue;
        }
        if argument == "--" {
            operands = true;
            continue;
        }
        let text = argument.to_str().ok_or("invalid option encoding")?;
        if informational_option(text, "diff", "Usage: diff [OPTION]... FILE1 FILE2") {
            return Ok(None);
        }
        options.command_options.push(argument.clone());
        if let Some(long) = text.strip_prefix("--") {
            let (name, attached) = long
                .split_once('=')
                .map_or((long, None), |(name, value)| (name, Some(value)));
            let takes_value = matches!(
                name,
                "label" | "width" | "tabsize" | "horizon-lines" | "ignore-matching-lines"
            );
            let value = if takes_value {
                Some(match attached {
                    Some(value) => OsString::from(value),
                    None => {
                        let value = iter
                            .next()
                            .ok_or_else(|| format!("option '--{name}' requires an argument"))?;
                        options.command_options.push(value.clone());
                        value
                    }
                })
            } else {
                None
            };
            if attached.is_some() && !takes_value && !matches!(name, "unified" | "context") {
                return Err(format!("option '--{name}' doesn't allow an argument"));
            }
            match name {
                "recursive" => options.recursive = true,
                "new-file" => options.new_file = true,
                "unidirectional-new-file" => options.unidirectional_new_file = true,
                "text" => options.text = true,
                "binary" => {}
                "ignore-case" => options.ignore_case = true,
                "ignore-all-space" => options.ignore_all_space = true,
                "ignore-space-change" => options.ignore_space_change = true,
                "ignore-tab-expansion" => options.ignore_tab_expansion = true,
                "ignore-trailing-space" => options.ignore_trailing_space = true,
                "strip-trailing-cr" => options.strip_trailing_cr = true,
                "ignore-blank-lines" => options.ignore_blank_lines = true,
                "minimal" => options.minimal = true,
                "horizon-lines" => {
                    options.horizon_lines = number(value.as_deref().unwrap(), "horizon line count")?
                }
                "ignore-matching-lines" => options
                    .ignore_matching
                    .push(ignore_regex(value.as_deref().unwrap())?),
                "label" => options.labels.push(value.unwrap()),
                "width" => {
                    options.params.width = positive_number(value.as_deref().unwrap(), "width")?
                }
                "tabsize" => {
                    options.params.tabsize = positive_number(value.as_deref().unwrap(), "tabsize")?
                }
                "report-identical-files" => options.params.report_identical_files = true,
                "brief" => options.params.brief = true,
                "expand-tabs" => options.params.expand_tabs = true,
                "initial-tab" => options.initial_tab = true,
                "left-column" => options.left_column = true,
                "suppress-common-lines" => options.suppress_common_lines = true,
                "normal" => set_format(&mut format, Format::Normal)?,
                "ed" => set_format(&mut format, Format::Ed)?,
                "side-by-side" => set_format(&mut format, Format::SideBySide)?,
                "unified" | "context" => {
                    set_format(
                        &mut format,
                        if name == "unified" {
                            Format::Unified
                        } else {
                            Format::Context
                        },
                    )?;
                    if let Some(value) = attached {
                        options.params.context_count = number(OsStr::new(value), "context length")?;
                    }
                }
                "speed-large-files" | "color" | "palette" => {
                    return Err(format!("unsupported option '--{name}'"));
                }
                _ => return Err(format!("unrecognized option '{text}'")),
            }
        } else {
            if text.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
                && matches!(text.as_bytes().last(), Some(b'u' | b'c'))
            {
                let style = if text.ends_with('u') {
                    Format::Unified
                } else {
                    Format::Context
                };
                set_format(&mut format, style)?;
                options.params.context_count =
                    number(OsStr::new(&text[1..text.len() - 1]), "context length")?;
                continue;
            }
            for (offset, flag) in text[1..].char_indices() {
                match flag {
                    'r' => options.recursive = true,
                    'N' => options.new_file = true,
                    'a' => options.text = true,
                    'i' => options.ignore_case = true,
                    'w' => options.ignore_all_space = true,
                    'b' => options.ignore_space_change = true,
                    'E' => options.ignore_tab_expansion = true,
                    'Z' => options.ignore_trailing_space = true,
                    'B' => options.ignore_blank_lines = true,
                    'd' => options.minimal = true,
                    's' => options.params.report_identical_files = true,
                    'q' => options.params.brief = true,
                    't' => options.params.expand_tabs = true,
                    'T' => options.initial_tab = true,
                    'u' | 'c' => {
                        set_format(
                            &mut format,
                            if flag == 'u' {
                                Format::Unified
                            } else {
                                Format::Context
                            },
                        )?;
                        let rest = &text[offset + 2..];
                        if !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()) {
                            options.params.context_count =
                                number(OsStr::new(rest), "context length")?;
                            break;
                        }
                    }
                    'e' => set_format(&mut format, Format::Ed)?,
                    'y' => set_format(&mut format, Format::SideBySide)?,
                    'U' | 'C' | 'W' | 'I' | 'L' => {
                        let remaining = &text[offset + 2..];
                        let value = if remaining.is_empty() {
                            let value = iter.next().ok_or_else(|| {
                                format!("option requires an argument -- '{flag}'")
                            })?;
                            options.command_options.push(value.clone());
                            value
                        } else {
                            OsString::from(remaining)
                        };
                        match flag {
                            'U' | 'C' => {
                                set_format(
                                    &mut format,
                                    if flag == 'U' {
                                        Format::Unified
                                    } else {
                                        Format::Context
                                    },
                                )?;
                                options.params.context_count = number(&value, "context length")?;
                            }
                            'W' => options.params.width = positive_number(&value, "width")?,
                            'I' => options.ignore_matching.push(ignore_regex(&value)?),
                            'L' => options.labels.push(value),
                            _ => unreachable!(),
                        }
                        break;
                    }
                    'l' | 'D' | 'F' | 'p' | 'H' | 'h' => {
                        return Err(format!("unsupported option -- '{flag}'"));
                    }
                    'x' | 'X' => return Err(format!("unsupported option -- '{flag}'")),
                    _ => return Err(format!("invalid option -- '{flag}'")),
                }
            }
        }
    }
    if files.len() != 2 {
        return Err("exactly two input files are required".into());
    }
    if options.labels.len() > 2 {
        return Err("too many file labels".into());
    }
    options.params.format = format.unwrap_or(Format::Normal);
    options.params.to = files.pop().unwrap();
    options.params.from = files.pop().unwrap();
    Ok(Some(options))
}

fn set_format(format: &mut Option<Format>, value: Format) -> Result<(), String> {
    if format.is_some_and(|previous| previous != value) {
        return Err("conflicting output style options".into());
    }
    *format = Some(value);
    Ok(())
}

fn number(value: &OsStr, name: &str) -> Result<usize, String> {
    value
        .to_str()
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| format!("invalid {name} '{}'", value.to_string_lossy()))
}

fn positive_number(value: &OsStr, name: &str) -> Result<usize, String> {
    let number = number(value, name)?;
    if number == 0 || number > isize::MAX as usize - 3 {
        return Err(format!("invalid {name} '{}'", value.to_string_lossy()));
    }
    Ok(number)
}

fn ignore_regex(pattern: &OsStr) -> Result<Regex, String> {
    let pattern = bre_backreferences(pattern.as_encoded_bytes());
    let mut syntax = *Syntax::grep();
    syntax.enable_operators(
        SyntaxOperator::SYNTAX_OPERATOR_ESC_S_WHITE_SPACE
            | SyntaxOperator::SYNTAX_OPERATOR_ESC_GNU_BUF_ANCHOR,
    );
    syntax.enable_behavior(SyntaxBehavior::SYNTAX_BEHAVIOR_STRICT_CHECK_BACKREF);
    Regex::with_options_and_encoding(
        EncodedBytes::ascii(&pattern),
        RegexOptions::REGEX_OPTION_NONE,
        &syntax,
    )
    .map_err(|error| format!("invalid regular expression: {error}"))
}

fn bre_backreferences(pattern: &[u8]) -> Cow<'_, [u8]> {
    if !pattern.windows(3).any(|bytes| {
        bytes[0] == b'\\' && matches!(bytes[1], b'1'..=b'9') && bytes[2].is_ascii_digit()
    }) {
        return Cow::Borrowed(pattern);
    }
    let mut normalized = Vec::with_capacity(pattern.len());
    let mut offset = 0;
    while offset < pattern.len() {
        if pattern[offset] == b'[' {
            let start = offset;
            offset += 1;
            if pattern.get(offset) == Some(&b'^') {
                offset += 1;
            }
            if pattern.get(offset) == Some(&b']') {
                offset += 1;
            }
            while offset < pattern.len() && pattern[offset] != b']' {
                if pattern[offset] == b'['
                    && let Some(&marker @ (b':' | b'.' | b'=')) = pattern.get(offset + 1)
                {
                    offset += 2;
                    while offset + 1 < pattern.len()
                        && pattern[offset..offset + 2] != [marker, b']']
                    {
                        offset += 1;
                    }
                    if offset + 1 < pattern.len() {
                        offset += 1;
                    }
                }
                offset += 1;
            }
            offset = (offset + 1).min(pattern.len());
            normalized.extend_from_slice(&pattern[start..offset]);
        } else if pattern[offset] == b'\\' && offset + 1 < pattern.len() {
            normalized.extend_from_slice(&pattern[offset..offset + 2]);
            if matches!(pattern[offset + 1], b'1'..=b'9')
                && pattern.get(offset + 2).is_some_and(u8::is_ascii_digit)
            {
                // GNU BRE numbers backreferences with one digit; Oniguruma
                // otherwise consumes subsequent literal digits as part of it.
                normalized.extend_from_slice(br"\{1\}");
            }
            offset += 2;
        } else {
            normalized.push(pattern[offset]);
            offset += 1;
        }
    }
    Cow::Owned(normalized)
}

fn read_diff_operand(path: &OsStr, new_file: bool) -> Result<Vec<u8>, String> {
    match read_operand(path) {
        Ok(bytes) => Ok(bytes),
        Err(error) if new_file && error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(format!("{}: {error}", path.to_string_lossy())),
    }
}

#[derive(Debug)]
struct Change {
    old: Range<usize>,
    new: Range<usize>,
    ignored: bool,
}

fn comparison_key(line: &[u8], options: &DiffOptions, locale: SideLocale) -> Vec<u8> {
    // GNU's ed comparison includes the virtual newline it adds to an
    // incomplete final line; the diagnostic/status still reports the missing
    // newline after rendering.
    let actual_newline = line.ends_with(b"\n");
    let has_newline = actual_newline || options.params.format == Format::Ed;
    let mut content = if actual_newline {
        &line[..line.len() - 1]
    } else {
        line
    };
    if options.strip_trailing_cr && content.ends_with(b"\r") {
        content = &content[..content.len() - 1];
    }

    let mut key = Vec::with_capacity(content.len() + usize::from(has_newline));
    let mut column = 0;
    let mut whitespace = false;
    let mut trailing = Vec::new();
    let mut append = |byte: u8| {
        if (options.ignore_trailing_space || options.ignore_space_change)
            && byte.is_ascii_whitespace()
        {
            trailing.push(byte);
            return;
        }
        if !trailing.is_empty() {
            for byte in trailing.drain(..) {
                append_comparison_byte(&mut key, byte, options, &mut column, &mut whitespace);
            }
        }
        append_comparison_byte(&mut key, byte, options, &mut column, &mut whitespace);
    };
    if options.ignore_case && matches!(locale, SideLocale::Utf8) {
        for chunk in content.utf8_chunks() {
            for character in chunk.valid().chars() {
                let mut buffer = [0; 4];
                for &byte in lowercase_character(character)
                    .encode_utf8(&mut buffer)
                    .as_bytes()
                {
                    append(byte);
                }
            }
            for &byte in chunk.invalid() {
                // Keep malformed bytes distinct from UTF-8 joined by -w.
                append(0xff);
                append(byte);
            }
        }
    } else {
        for &byte in content {
            append(if options.ignore_case {
                lowercase_byte(byte)
            } else {
                byte
            });
        }
    }
    if has_newline
        && !options.ignore_all_space
        && !options.ignore_space_change
        && !options.ignore_trailing_space
    {
        key.push(b'\n');
    }
    key
}

fn append_comparison_byte(
    key: &mut Vec<u8>,
    byte: u8,
    options: &DiffOptions,
    column: &mut usize,
    whitespace: &mut bool,
) {
    if options.ignore_tab_expansion && byte == b'\t' {
        let count = 8 - *column % 8;
        for _ in 0..count {
            append_comparison_byte(key, b' ', options, column, whitespace);
        }
        return;
    }
    if options.ignore_all_space && byte.is_ascii_whitespace() {
        *whitespace = true;
        return;
    }
    if options.ignore_space_change && byte.is_ascii_whitespace() {
        if !*whitespace {
            key.push(b' ');
        }
        *whitespace = true;
        *column += 1;
        return;
    }
    *whitespace = false;
    key.push(byte);
    *column += 1;
}

fn lowercase_byte(byte: u8) -> u8 {
    #[cfg(unix)]
    {
        // SAFETY: every u8 is representable as an unsigned char for tolower.
        unsafe { libc::tolower(byte.into()) as u8 }
    }
    #[cfg(not(unix))]
    {
        byte.to_ascii_lowercase()
    }
}

fn lowercase_character(character: char) -> char {
    #[cfg(unix)]
    {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        type Wint = libc::c_uint;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        type Wint = libc::c_int;
        unsafe extern "C" {
            fn towlower(character: Wint) -> Wint;
        }
        // SAFETY: Unicode scalar values fit the target's wint_t. towlower
        // returns one locale-mapped character, not a full Unicode expansion.
        let folded = unsafe { towlower(character as Wint) };
        char::from_u32(folded as u32).unwrap_or(character)
    }
    #[cfg(not(unix))]
    {
        let mut lowercase = character.to_lowercase();
        let first = lowercase.next().unwrap();
        if lowercase.next().is_none() {
            first
        } else {
            character
        }
    }
}

fn line_is_ignored(line: &[u8], options: &DiffOptions) -> Result<bool, String> {
    let content = line.strip_suffix(b"\n").unwrap_or(line);
    let content = if options.strip_trailing_cr {
        content.strip_suffix(b"\r").unwrap_or(content)
    } else {
        content
    };
    let blank = content.is_empty()
        || ((options.ignore_all_space
            || options.ignore_space_change
            || options.ignore_trailing_space)
            && content.iter().all(u8::is_ascii_whitespace));
    if options.ignore_blank_lines && blank {
        return Ok(true);
    }
    for pattern in &options.ignore_matching {
        if pattern
            .search_with_param(
                EncodedBytes::ascii(content),
                0,
                content.len(),
                SearchOptions::SEARCH_OPTION_NONE,
                None,
                MatchParam::default(),
            )
            .map_err(|error| format!("regular expression match failed: {error}"))?
            .is_some()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn diff_changes(
    from: &[&[u8]],
    to: &[&[u8]],
    options: &DiffOptions,
) -> Result<Vec<Change>, String> {
    let locale = if options.ignore_case {
        side_locale()
    } else {
        SideLocale::Bytes
    };
    let mut tokens = HashMap::<Vec<u8>, Token>::new();
    let mut intern = |key: Vec<u8>| {
        let next = tokens.len() as u32;
        *tokens.entry(key).or_insert(Token(next))
    };
    let before = from
        .iter()
        .map(|line| intern(comparison_key(line, options, locale)))
        .collect::<Vec<_>>();
    let after = to
        .iter()
        .map(|line| intern(comparison_key(line, options, locale)))
        .collect::<Vec<_>>();
    let horizon = options.horizon_lines.max(match options.params.format {
        Format::Unified | Format::Context => options.params.context_count,
        Format::Normal | Format::Ed | Format::SideBySide => 0,
    });
    let (prefix_offset, suffix_offset) = if horizon == 0 {
        (0, 0)
    } else {
        let common_prefix = before
            .iter()
            .zip(&after)
            .take_while(|(left, right)| left == right)
            .count();
        let common_suffix = before[common_prefix..]
            .iter()
            .rev()
            .zip(after[common_prefix..].iter().rev())
            .take_while(|(left, right)| left == right)
            .count();
        (
            common_prefix.saturating_sub(horizon),
            common_suffix.saturating_sub(horizon),
        )
    };
    let before_end = before.len() - suffix_offset;
    let after_end = after.len() - suffix_offset;
    let before_middle = &before[prefix_offset..before_end];
    let after_middle = &after[prefix_offset..after_end];
    let algorithm = if options.minimal {
        Algorithm::MyersMinimal
    } else {
        Algorithm::Myers
    };
    let mut diff = Diff::default();
    diff.compute_with(algorithm, before_middle, after_middle, tokens.len() as u32);
    if horizon != 0 {
        diff.postprocess_with(before_middle, after_middle, NoSliderHeuristic);
    }
    diff.hunks()
        .map(|hunk| {
            let old = prefix_offset + hunk.before.start as usize
                ..prefix_offset + hunk.before.end as usize;
            let new =
                prefix_offset + hunk.after.start as usize..prefix_offset + hunk.after.end as usize;
            let mut ignored = true;
            for line in from[old.clone()].iter().chain(&to[new.clone()]) {
                if !line_is_ignored(line, options)? {
                    ignored = false;
                    break;
                }
            }
            Ok(Change { old, new, ignored })
        })
        .collect()
}

fn compare_diff_files(
    options: &DiffOptions,
    from_name: &OsStr,
    to_name: &OsStr,
) -> Result<(Vec<u8>, i32, bool), String> {
    let from = read_diff_operand(
        from_name,
        options.new_file || options.unidirectional_new_file,
    )?;
    let to_bytes = if from_name == "-" && to_name == "-" {
        None
    } else {
        Some(read_diff_operand(to_name, options.new_file)?)
    };
    let to = to_bytes.as_deref().unwrap_or(&from);
    let params = &options.params;
    let from_label = options
        .labels
        .first()
        .map_or(from_name, OsString::as_os_str);
    let to_label = options.labels.get(1).map_or(to_name, OsString::as_os_str);
    let mut output = Vec::new();
    if from.as_slice() != to && !options.text && (from.contains(&0) || to.contains(&0)) {
        output.extend_from_slice(if params.brief {
            b"Files "
        } else {
            b"Binary files "
        });
        append_names(&mut output, from_label, to_label, b" differ\n");
        return Ok((output, 1, true));
    }
    let from_lines = split_lines(&from);
    let to_lines = split_lines(to);
    let changes = diff_changes(&from_lines, &to_lines, options)?;
    let different = changes.iter().any(|change| !change.ignored);
    if !different && params.report_identical_files {
        output.extend_from_slice(b"Files ");
        append_names(&mut output, from_label, to_label, b" are identical\n");
    }
    if params.brief {
        if different {
            output.extend_from_slice(b"Files ");
            append_names(&mut output, from_label, to_label, b" differ\n");
        }
    } else if params.format == Format::SideBySide {
        render_side_by_side(
            &mut output,
            &from_lines,
            &to_lines,
            &changes,
            params,
            SideRenderOptions {
                left_column: options.left_column,
                suppress_common_lines: options.suppress_common_lines,
                locale: side_locale(),
            },
        );
    } else if different {
        let mut trouble = false;
        match params.format {
            Format::Normal => render_normal(
                &mut output,
                &from_lines,
                &to_lines,
                &changes,
                params,
                options.initial_tab,
            ),
            Format::Unified | Format::Context => {
                render_headers(&mut output, options, from_name, to_name)?;
                render_contextual(
                    &mut output,
                    &from_lines,
                    &to_lines,
                    &changes,
                    params,
                    options.initial_tab,
                );
            }
            Format::Ed => {
                trouble = render_ed(&mut output, &from_lines, &to_lines, &changes, options)
            }
            Format::SideBySide => unreachable!(),
        }
        let status = if trouble { 2 } else { 1 };
        return Ok((output, status, false));
    }
    if !different
        && params.format == Format::Ed
        && !params.brief
        && !(options.ignore_all_space || options.ignore_space_change)
        && (from_lines.last().is_some_and(|line| !line.ends_with(b"\n"))
            || to_lines.last().is_some_and(|line| !line.ends_with(b"\n")))
    {
        return Ok((output, 2, false));
    }
    Ok((output, i32::from(different), false))
}

fn append_names(output: &mut Vec<u8>, from: &OsStr, to: &OsStr, suffix: &[u8]) {
    output.extend_from_slice(from.as_encoded_bytes());
    output.extend_from_slice(b" and ");
    output.extend_from_slice(to.as_encoded_bytes());
    output.extend_from_slice(suffix);
}

fn line_range(range: &Range<usize>) -> String {
    match range.len() {
        0 => range.start.to_string(),
        1 => range.end.to_string(),
        _ => format!("{},{}", range.start + 1, range.end),
    }
}

fn append_diff_line(
    output: &mut Vec<u8>,
    prefix: &[u8],
    line: &[u8],
    params: &params::Params,
    initial_tab: bool,
) {
    if initial_tab {
        if prefix.last() == Some(&b' ') {
            output.extend_from_slice(&prefix[..prefix.len() - 1]);
        } else {
            output.extend_from_slice(prefix);
        }
        output.push(b'\t');
    } else {
        output.extend_from_slice(prefix);
    }
    let content = line.strip_suffix(b"\n").unwrap_or(line);
    let mut column = 0;
    for &byte in content {
        if byte == b'\t' && params.expand_tabs {
            let count = params.tabsize - column % params.tabsize;
            output.resize(output.len() + count, b' ');
            column += count;
        } else {
            output.push(byte);
            column += 1;
        }
    }
    output.push(b'\n');
    if !line.ends_with(b"\n") {
        output.extend_from_slice(b"\\ No newline at end of file\n");
    }
}

fn render_normal(
    output: &mut Vec<u8>,
    from: &[&[u8]],
    to: &[&[u8]],
    changes: &[Change],
    params: &params::Params,
    initial_tab: bool,
) {
    for change in changes.iter().filter(|change| !change.ignored) {
        let command = if change.old.is_empty() {
            'a'
        } else if change.new.is_empty() {
            'd'
        } else {
            'c'
        };
        writeln!(
            output,
            "{}{command}{}",
            line_range(&change.old),
            line_range(&change.new)
        )
        .unwrap();
        for line in &from[change.old.clone()] {
            append_diff_line(output, b"< ", line, params, initial_tab);
        }
        if command == 'c' {
            output.extend_from_slice(b"---\n");
        }
        for line in &to[change.new.clone()] {
            append_diff_line(output, b"> ", line, params, initial_tab);
        }
    }
}

fn render_headers(
    output: &mut Vec<u8>,
    options: &DiffOptions,
    from: &OsStr,
    to: &OsStr,
) -> Result<(), String> {
    let context = options.params.format == Format::Context;
    for (index, (name, prefix)) in [
        (from, if context { b"*** " } else { b"--- " }),
        (to, if context { b"--- " } else { b"+++ " }),
    ]
    .into_iter()
    .enumerate()
    {
        output.extend_from_slice(prefix);
        if let Some(label) = options.labels.get(index) {
            output.extend_from_slice(label.as_encoded_bytes());
        } else {
            output.extend_from_slice(name.as_encoded_bytes());
            output.push(b'\t');
            let modified = fs::metadata(name)
                .and_then(|metadata| metadata.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            let timestamp = Timestamp::try_from(modified)
                .map_err(|error| format!("{}: {error}", name.to_string_lossy()))?;
            let offset = TimeZone::system().to_offset(timestamp);
            let date = offset.to_datetime(timestamp);
            if context {
                write!(output, "{}", date.strftime("%a %b %e %T %Y")).unwrap();
            } else {
                write!(output, "{} ", date.strftime("%Y-%m-%d %H:%M:%S%.9f")).unwrap();
                write_minute_offset(output, offset, "");
            }
        }
        output.push(b'\n');
    }
    Ok(())
}

fn unified_range(range: &Range<usize>) -> String {
    if range.len() == 1 {
        range.end.to_string()
    } else {
        format!(
            "{},{}",
            range.start + usize::from(!range.is_empty()),
            range.len()
        )
    }
}

fn render_contextual(
    output: &mut Vec<u8>,
    from: &[&[u8]],
    to: &[&[u8]],
    changes: &[Change],
    params: &params::Params,
    initial_tab: bool,
) {
    let context = params.context_count;
    let mut index = 0;
    while index < changes.len() {
        let first = index;
        let mut end = index + 1;
        while end < changes.len()
            && changes[end]
                .old
                .start
                .saturating_sub(changes[end - 1].old.end)
                <= context.saturating_mul(2)
        {
            end += 1;
        }
        index = end;
        let changes = &changes[first..end];
        if changes.iter().all(|change| change.ignored) {
            continue;
        }
        let before = context.min(changes[0].old.start).min(changes[0].new.start);
        let last = changes.last().unwrap();
        let after = context
            .min(from.len() - last.old.end)
            .min(to.len() - last.new.end);
        let old = changes[0].old.start - before..last.old.end + after;
        let new = changes[0].new.start - before..last.new.end + after;
        if params.format == Format::Unified {
            writeln!(
                output,
                "@@ -{} +{} @@",
                unified_range(&old),
                unified_range(&new)
            )
            .unwrap();
            let mut cursor = old.start;
            for change in changes {
                for line in &from[cursor..change.old.start] {
                    append_diff_line(output, b" ", line, params, initial_tab);
                }
                for line in &from[change.old.clone()] {
                    append_diff_line(output, b"-", line, params, initial_tab);
                }
                for line in &to[change.new.clone()] {
                    append_diff_line(output, b"+", line, params, initial_tab);
                }
                cursor = change.old.end;
            }
            for line in &from[cursor..old.end] {
                append_diff_line(output, b" ", line, params, initial_tab);
            }
        } else {
            output.extend_from_slice(b"***************\n");
            for (right, lines, range, prefix, suffix) in [
                (false, from, old, "***", "****"),
                (true, to, new, "---", "----"),
            ] {
                writeln!(output, "{prefix} {} {suffix}", line_range(&range)).unwrap();
                if changes.iter().all(|change| {
                    if right {
                        change.new.is_empty()
                    } else {
                        change.old.is_empty()
                    }
                }) {
                    continue;
                }
                let mut cursor = range.start;
                for change in changes {
                    let changed = if right { &change.new } else { &change.old };
                    for line in &lines[cursor..changed.start] {
                        append_diff_line(output, b"  ", line, params, initial_tab);
                    }
                    let marker = if !change.old.is_empty() && !change.new.is_empty() {
                        b"! "
                    } else if right {
                        b"+ "
                    } else {
                        b"- "
                    };
                    for line in &lines[changed.clone()] {
                        append_diff_line(output, marker, line, params, initial_tab);
                    }
                    cursor = changed.end;
                }
                for line in &lines[cursor..range.end] {
                    append_diff_line(output, b"  ", line, params, initial_tab);
                }
            }
        }
    }
}
fn render_ed(
    output: &mut Vec<u8>,
    from: &[&[u8]],
    to: &[&[u8]],
    changes: &[Change],
    options: &DiffOptions,
) -> bool {
    let final_newline_missing = from.last().is_some_and(|line| !line.ends_with(b"\n"))
        || to.last().is_some_and(|line| !line.ends_with(b"\n"));
    let trouble = final_newline_missing
        && (changes.iter().any(|change| !change.ignored)
            || !(options.ignore_all_space || options.ignore_space_change));
    for change in changes.iter().rev().filter(|change| !change.ignored) {
        let Some((old, new)) = ed_change_ranges(change, from, to) else {
            continue;
        };
        let command = if old.is_empty() {
            'a'
        } else if new.is_empty() {
            'd'
        } else {
            'c'
        };
        writeln!(output, "{}{command}", line_range(&old)).unwrap();
        if command != 'd' {
            for line in &to[new] {
                append_ed_line(output, line);
            }
            output.extend_from_slice(b".\n");
        }
    }
    trouble
}

fn ed_change_ranges(
    change: &Change,
    from: &[&[u8]],
    to: &[&[u8]],
) -> Option<(Range<usize>, Range<usize>)> {
    let mut old = change.old.clone();
    let mut new = change.new.clone();
    while old.start < old.end
        && new.start < new.end
        && ed_final_newline_equal(from[old.start], to[new.start])
    {
        old.start += 1;
        new.start += 1;
    }
    while old.start < old.end
        && new.start < new.end
        && ed_final_newline_equal(from[old.end - 1], to[new.end - 1])
    {
        old.end -= 1;
        new.end -= 1;
    }
    (!old.is_empty() || !new.is_empty()).then_some((old, new))
}

fn ed_final_newline_equal(left: &[u8], right: &[u8]) -> bool {
    left.ends_with(b"\n") != right.ends_with(b"\n")
        && left.strip_suffix(b"\n").unwrap_or(left) == right.strip_suffix(b"\n").unwrap_or(right)
}

fn append_ed_line(output: &mut Vec<u8>, line: &[u8]) {
    let content = line.strip_suffix(b"\n").unwrap_or(line);
    if content == b"." {
        output.extend_from_slice(b"..\n.\ns/.//\na\n");
    } else {
        output.extend_from_slice(content);
        output.push(b'\n');
    }
}

fn pad_columns(output: &mut Vec<u8>, mut column: usize, end: usize, params: &params::Params) {
    while column < end {
        let next = column + params.tabsize - column % params.tabsize;
        if !params.expand_tabs && next <= end {
            output.push(b'\t');
            column = next;
        } else {
            output.push(b' ');
            column += 1;
        }
    }
}

#[derive(Clone, Copy)]
enum SideLocale {
    Bytes,
    Utf8,
}

#[derive(Clone, Copy)]
struct SideRenderOptions {
    left_column: bool,
    suppress_common_lines: bool,
    locale: SideLocale,
}

fn side_locale() -> SideLocale {
    #[cfg(unix)]
    {
        // SAFETY: the empty locale name is a valid NUL-terminated string and
        // asks libc to resolve LC_CTYPE from the process environment.
        let locale = unsafe { libc::setlocale(libc::LC_CTYPE, c"".as_ptr()) };
        if locale.is_null() {
            return SideLocale::Bytes;
        }
        // SAFETY: nl_langinfo returns a process-owned NUL-terminated codeset
        // string for CODESET after LC_CTYPE has been initialized.
        let codeset = unsafe { libc::nl_langinfo(libc::CODESET) };
        if codeset.is_null() {
            return SideLocale::Bytes;
        }
        let codeset = unsafe { CStr::from_ptr(codeset) }.to_bytes();
        if codeset.eq_ignore_ascii_case(b"UTF-8") || codeset.eq_ignore_ascii_case(b"UTF8") {
            SideLocale::Utf8
        } else {
            SideLocale::Bytes
        }
    }
    #[cfg(not(unix))]
    {
        SideLocale::Utf8
    }
}

fn side_character_width(character: char) -> usize {
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn wcwidth(character: libc::wchar_t) -> libc::c_int;
        }
        // SAFETY: character is a valid Unicode scalar value and wcwidth only
        // reads the active process locale.
        usize::try_from(unsafe { wcwidth(character as libc::wchar_t) }).unwrap_or_default()
    }
    #[cfg(not(unix))]
    {
        character.width().unwrap_or(0)
    }
}

fn side_character(line: &[u8], offset: usize, locale: SideLocale) -> (usize, usize) {
    if matches!(locale, SideLocale::Bytes) {
        return (1, 1);
    }
    let chunk = line[offset..].utf8_chunks().next().unwrap();
    chunk.valid().chars().next().map_or((1, 1), |character| {
        (character.len_utf8(), side_character_width(character))
    })
}

fn side_half(
    output: &mut Vec<u8>,
    line: &[u8],
    width: usize,
    params: &params::Params,
    indent: usize,
    locale: SideLocale,
) -> usize {
    let mut in_position = 0;
    let mut out_position = 0;
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let mut offset = 0;
    while offset < line.len() {
        let start = offset;
        let byte = line[offset];
        offset += 1;
        match byte {
            b'\t' => {
                let spaces = params.tabsize - in_position % params.tabsize;
                let mut tabstop = in_position.saturating_add(spaces);
                if in_position == out_position {
                    if params.expand_tabs {
                        tabstop = tabstop.min(width);
                        while out_position < tabstop {
                            output.push(b' ');
                            out_position += 1;
                        }
                    } else if tabstop < width {
                        output.push(b'\t');
                        out_position = tabstop;
                    }
                }
                in_position = tabstop;
            }
            b'\r' => {
                output.push(byte);
                pad_columns(output, 0, indent, params);
                in_position = 0;
                out_position = 0;
            }
            b'\x08' => {
                if in_position != 0 {
                    in_position -= 1;
                    if in_position < width {
                        if out_position <= in_position {
                            while out_position < in_position {
                                output.push(b' ');
                                out_position += 1;
                            }
                        } else {
                            out_position = in_position;
                            output.push(byte);
                        }
                    }
                }
            }
            b'\0' | b'\x07' | b'\x0c' | b'\x0b' => {
                if in_position <= width {
                    output.push(byte);
                }
            }
            _ => {
                let (length, character_width) = side_character(line, start, locale);
                offset = start + length;
                in_position = in_position.saturating_add(character_width);
                if in_position <= width {
                    output.extend_from_slice(&line[start..offset]);
                    out_position = in_position;
                }
            }
        }
    }
    out_position
}

fn side_marker(left: Option<&[u8]>, right: Option<&[u8]>, ignored: bool) -> u8 {
    if ignored {
        return match (left, right) {
            (Some(_), Some(_)) => b' ',
            (Some(_), None) => b'(',
            (None, Some(_)) => b')',
            (None, None) => b' ',
        };
    }
    match (left, right) {
        (Some(left), Some(right)) if left.ends_with(b"\n") != right.ends_with(b"\n") => {
            if left.ends_with(b"\n") { b'/' } else { b'\\' }
        }
        (Some(_), Some(_)) => b'|',
        (Some(_), None) => b'<',
        (None, Some(_)) => b'>',
        (None, None) => b' ',
    }
}

fn side_row(
    output: &mut Vec<u8>,
    left: Option<&[u8]>,
    mut right: Option<&[u8]>,
    mut marker: u8,
    params: &params::Params,
    left_column: bool,
    locale: SideLocale,
) {
    let (width, separator, offset) = if params.expand_tabs {
        let separator = params.width.saturating_sub(1) / 2;
        let offset = (params.width / 2 + 2).min(params.width);
        (separator.saturating_sub(1), separator, offset)
    } else {
        let unaligned = (params.width / 2)
            .saturating_add((params.tabsize + 3) / 2)
            .saturating_add(params.width & (params.tabsize + 3) & 1);
        let offset = unaligned - unaligned % params.tabsize;
        let width = offset
            .saturating_sub(3)
            .min(params.width.saturating_sub(offset));
        let offset = if width == 0 { params.width } else { offset };
        let separator = (width + offset).saturating_sub(1) / 2;
        (width, separator, offset)
    };
    let column = left.map_or(0, |line| side_half(output, line, width, params, 0, locale));
    if marker == b' ' && left_column {
        right = None;
        marker = b'(';
    }
    if marker != b' ' {
        pad_columns(output, column, separator, params);
        output.push(marker);
        if right.is_some_and(|line| line != b"\n") {
            pad_columns(output, separator + 1, offset, params);
        }
    } else if right.is_some_and(|line| line != b"\n") {
        pad_columns(output, column, offset, params);
    }
    if let Some(right) = right {
        side_half(output, right, width, params, offset, locale);
    }
    if left.is_some_and(|line| line.ends_with(b"\n"))
        || right.is_some_and(|line| line.ends_with(b"\n"))
    {
        output.push(b'\n');
    }
}

fn render_side_by_side(
    output: &mut Vec<u8>,
    from: &[&[u8]],
    to: &[&[u8]],
    changes: &[Change],
    params: &params::Params,
    render_options: SideRenderOptions,
) {
    let mut old = 0;
    let mut new = 0;
    for change in changes {
        while old < change.old.start && new < change.new.start {
            if !render_options.suppress_common_lines {
                side_row(
                    output,
                    Some(from[old]),
                    Some(to[new]),
                    b' ',
                    params,
                    render_options.left_column,
                    render_options.locale,
                );
            }
            old += 1;
            new += 1;
        }
        if !render_options.suppress_common_lines || !change.ignored {
            let count = change.old.len().max(change.new.len());
            for index in 0..count {
                let left = from[change.old.clone()].get(index).copied();
                let right = to[change.new.clone()].get(index).copied();
                let marker = side_marker(left, right, change.ignored);
                side_row(
                    output,
                    left,
                    right,
                    marker,
                    params,
                    render_options.left_column,
                    render_options.locale,
                );
            }
        }
        old = change.old.end;
        new = change.new.end;
    }
    while old < from.len() && new < to.len() {
        if !render_options.suppress_common_lines {
            side_row(
                output,
                Some(from[old]),
                Some(to[new]),
                b' ',
                params,
                render_options.left_column,
                render_options.locale,
            );
        }
        old += 1;
        new += 1;
    }
}

fn directory_diff(
    options: &DiffOptions,
    left_root: &Path,
    right_root: &Path,
    ancestors: &mut BTreeSet<(PathBuf, PathBuf)>,
) -> i32 {
    let identity = (
        fs::canonicalize(left_root).unwrap_or_else(|_| left_root.to_path_buf()),
        fs::canonicalize(right_root).unwrap_or_else(|_| right_root.to_path_buf()),
    );
    if !ancestors.insert(identity.clone()) {
        eprintln!("diff: recursive directory loop");
        return 2;
    }
    let result = compare_directory(options, left_root, right_root, ancestors);
    ancestors.remove(&identity);
    result
}

fn compare_directory(
    options: &DiffOptions,
    left_root: &Path,
    right_root: &Path,
    ancestors: &mut BTreeSet<(PathBuf, PathBuf)>,
) -> i32 {
    let mut names = BTreeSet::new();
    for (is_left, root) in [(true, left_root), (false, right_root)] {
        match fs::read_dir(root) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(entry) => {
                            names.insert(entry.file_name());
                        }
                        Err(error) => {
                            eprintln!("diff: {}: {error}", root.display());
                            return 2;
                        }
                    }
                }
            }
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    && (options.new_file || (options.unidirectional_new_file && is_left)) => {}
            Err(error) => {
                eprintln!("diff: {}: {error}", root.display());
                return 2;
            }
        }
    }
    let mut status = 0;
    for name in names {
        let left = left_root.join(&name);
        let right = right_root.join(&name);
        let left_exists = left.exists();
        let right_exists = right.exists();
        let compare_missing =
            options.new_file || (options.unidirectional_new_file && !left_exists && right_exists);
        if (!left_exists || !right_exists) && !compare_missing {
            let root = if left_exists { left_root } else { right_root };
            let mut output = b"Only in ".to_vec();
            output.extend_from_slice(root.as_os_str().as_encoded_bytes());
            output.extend_from_slice(b": ");
            output.extend_from_slice(name.as_encoded_bytes());
            output.push(b'\n');
            status = status.max(write_output("diff", &output, 1));
            continue;
        }
        let left_dir = left.is_dir();
        let right_dir = right.is_dir();
        if left_dir || right_dir {
            if (left_exists && !left_dir) || (right_exists && !right_dir) {
                let (directory, file) = if left_dir {
                    (&left, &right)
                } else {
                    (&right, &left)
                };
                let mut output = b"File ".to_vec();
                output.extend_from_slice(directory.as_os_str().as_encoded_bytes());
                output.extend_from_slice(b" is a directory while file ");
                output.extend_from_slice(file.as_os_str().as_encoded_bytes());
                output.extend_from_slice(b" is a regular file\n");
                status = status.max(write_output("diff", &output, 1));
            } else if options.recursive {
                status = status.max(directory_diff(options, &left, &right, ancestors));
            } else if left_exists && right_exists {
                let mut output = b"Common subdirectories: ".to_vec();
                output.extend_from_slice(left.as_os_str().as_encoded_bytes());
                output.extend_from_slice(b" and ");
                output.extend_from_slice(right.as_os_str().as_encoded_bytes());
                output.push(b'\n');
                status = status.max(write_output("diff", &output, 0));
            } else {
                let mut output = b"Only in ".to_vec();
                output.extend_from_slice(if left_exists {
                    left_root.as_os_str().as_encoded_bytes()
                } else {
                    right_root.as_os_str().as_encoded_bytes()
                });
                output.extend_from_slice(b": ");
                output.extend_from_slice(name.as_encoded_bytes());
                output.push(b'\n');
                status = status.max(write_output("diff", &output, 1));
            }
            continue;
        }
        match compare_diff_files(options, left.as_os_str(), right.as_os_str()) {
            Ok((output, result, binary)) => {
                if !output.is_empty()
                    && !options.params.brief
                    && !(result == 0 && options.params.report_identical_files)
                    && !binary
                {
                    let mut header = b"diff".to_vec();
                    for option in &options.command_options {
                        header.push(b' ');
                        header.extend_from_slice(option.as_encoded_bytes());
                    }
                    header.push(b' ');
                    header.extend_from_slice(left.as_os_str().as_encoded_bytes());
                    header.push(b' ');
                    header.extend_from_slice(right.as_os_str().as_encoded_bytes());
                    header.push(b'\n');
                    status = status.max(write_output("diff", &header, 0));
                }
                status = status.max(write_output("diff", &output, result));
            }
            Err(error) => {
                eprintln!("diff: {error}");
                status = 2;
            }
        }
    }
    status
}

fn write_output(program: &str, output: &[u8], status: i32) -> i32 {
    match io::stdout().lock().write_all(output) {
        Ok(()) => status,
        Err(error) => {
            eprintln!("{program}: {error}");
            2
        }
    }
}

pub fn cmp(args: Vec<OsString>) -> i32 {
    let args = match parse_cmp(args) {
        Ok(Some(args)) => args,
        Ok(None) => return 0,
        Err(error) => {
            eprintln!("cmp: {error}");
            return 2;
        }
    };
    let params = match diffutilslib::cmp::parse_params(args.into_iter().peekable()) {
        Ok(params) => params,
        Err(error) => {
            eprintln!("cmp: {}", error.strip_prefix("cmp: ").unwrap_or(&error));
            return 2;
        }
    };

    match diffutilslib::cmp::cmp(&params) {
        Ok(diffutilslib::cmp::Cmp::Equal) => 0,
        Ok(diffutilslib::cmp::Cmp::Different) => 1,
        Err(error) => {
            eprintln!("cmp: {}", error.strip_prefix("cmp: ").unwrap_or(&error));
            2
        }
    }
}

fn parse_cmp(args: Vec<OsString>) -> Result<Option<Vec<OsString>>, String> {
    let mut iter = args.into_iter();
    let mut parsed = vec![iter.next().unwrap_or_else(|| "cmp".into())];
    let mut files = Vec::new();
    let mut operands = false;
    let mut ignore_initial = false;
    while let Some(argument) = iter.next() {
        if operands || argument == "-" || !argument.as_encoded_bytes().starts_with(b"-") {
            files.push(argument);
            continue;
        }
        if argument == "--" {
            operands = true;
            continue;
        }
        let text = argument.to_str().ok_or("invalid option encoding")?;
        if informational_option(
            text,
            "cmp",
            "Usage: cmp [OPTION]... FILE1 [FILE2 [SKIP1 [SKIP2]]]",
        ) {
            return Ok(None);
        }
        if text.starts_with("--") {
            let (name, attached) = text
                .split_once('=')
                .map_or((text, None), |(name, value)| (name, Some(value)));
            if matches!(name, "--bytes" | "--ignore-initial") {
                let value = match attached {
                    Some(value) => OsString::from(value),
                    None => iter
                        .next()
                        .ok_or_else(|| format!("option '{name}' requires an argument"))?,
                };
                if name == "--ignore-initial" {
                    ignore_initial = true;
                }
                parsed.push(if name == "--bytes" { "-n" } else { "-i" }.into());
                parsed.push(cmp_quantity(&value, name == "--ignore-initial")?);
            } else {
                parsed.push(argument);
            }
        } else {
            for (offset, flag) in text[1..].char_indices() {
                if matches!(flag, 'n' | 'i') {
                    let rest = &text[offset + 2..];
                    let value = if rest.is_empty() {
                        iter.next()
                            .ok_or_else(|| format!("option requires an argument -- '{flag}'"))?
                    } else {
                        OsString::from(rest)
                    };
                    ignore_initial |= flag == 'i';
                    parsed.push(format!("-{flag}").into());
                    parsed.push(cmp_quantity(&value, flag == 'i')?);
                    break;
                }
                if !matches!(flag, 'b' | 'l' | 's') {
                    return Err(format!("invalid option -- '{flag}'"));
                }
                parsed.push(format!("-{flag}").into());
            }
        }
    }
    if files.is_empty() || files.len() > 4 {
        return Err("expected FILE1 [FILE2 [SKIP1 [SKIP2]]]".into());
    }
    if !ignore_initial {
        for skip in files.iter_mut().skip(2) {
            *skip = gnu_quantity(skip)?.to_string().into();
        }
    }
    parsed.push("--".into());
    parsed.extend(files);
    Ok(Some(parsed))
}

fn cmp_quantity(value: &OsStr, pair: bool) -> Result<OsString, String> {
    if pair && let Some((left, right)) = value.to_str().and_then(|value| value.split_once(':')) {
        return Ok(format!(
            "{}:{}",
            gnu_quantity(OsStr::new(left))?,
            gnu_quantity(OsStr::new(right))?
        )
        .into());
    }
    Ok(gnu_quantity(value)?.to_string().into())
}

fn gnu_quantity(value: &OsStr) -> Result<u64, String> {
    let invalid = || format!("invalid byte count '{}'", value.to_string_lossy());
    let text = value.to_str().ok_or_else(invalid)?;
    let text = text.strip_prefix('+').unwrap_or(text);
    let (digits, radix) = if text.starts_with("0x") || text.starts_with("0X") {
        (&text[2..], 16)
    } else {
        (text, if text.starts_with('0') { 8 } else { 10 })
    };
    let length = digits
        .find(|character: char| !character.is_digit(radix))
        .unwrap_or(digits.len());
    let mut number = u64::from_str_radix(&digits[..length], radix).map_err(|_| invalid())?;
    let suffix = &digits[length..];
    if suffix.is_empty() {
        return Ok(number);
    }
    if suffix == "b" {
        return number.checked_mul(512).ok_or_else(invalid);
    }
    let suffix_bytes = suffix.as_bytes();
    let power = match suffix_bytes[0] {
        b'k' | b'K' => 1,
        b'M' => 2,
        b'G' => 3,
        b'T' => 4,
        b'P' => 5,
        b'E' => 6,
        b'Z' => 7,
        b'Y' => 8,
        _ => return Err(invalid()),
    };
    let base = match &suffix[1..] {
        "" | "iB" => 1024,
        "B" => 1000,
        _ => return Err(invalid()),
    };
    for _ in 0..power {
        number = number.checked_mul(base).ok_or_else(invalid)?;
    }
    Ok(number)
}

fn split_lines(input: &[u8]) -> Vec<&[u8]> {
    input.split_inclusive(|byte| *byte == b'\n').collect()
}

fn informational_option(option: &str, name: &str, usage: &str) -> bool {
    match option {
        "--help" => println!("{usage}"),
        "--version" => println!("{name} (axe) {}", env!("CARGO_PKG_VERSION")),
        _ => return false,
    }
    true
}

fn read_operand(path: &OsStr) -> io::Result<Vec<u8>> {
    if path == OsStr::new("-") {
        let mut data = Vec::new();
        io::stdin().read_to_end(&mut data)?;
        Ok(data)
    } else {
        fs::read(path)
    }
}
