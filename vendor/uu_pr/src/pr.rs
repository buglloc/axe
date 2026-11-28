// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore (ToDO) adFfmprt, kmerge Ffabm

use clap::{Arg, ArgAction, ArgMatches, Command};
use itertools::Itertools;
use std::ffi::{OsStr, OsString};
use std::fs::metadata;
use std::io::{self, Read, Write, stderr, stdin, stdout};
use std::num::IntErrorKind;
use std::path::PathBuf;
use std::time::SystemTime;

use uucore::display::Quotable;
use uucore::error::{UResult, strip_errno};
use uucore::format_usage;
use uucore::time::{FormatSystemTimeFallback, format, format_system_time};
use uucore::{show_error, translate};

const TAB: char = '\t';
const LINES_PER_PAGE: usize = 66;
const LINES_PER_PAGE_FOR_FORM_FEED: usize = 63;
const HEADER_LINES_PER_PAGE: usize = 5;
const TRAILER_LINES_PER_PAGE: usize = 5;
const FILE_STDIN: &str = "-";
const DEFAULT_COLUMN_WIDTH: usize = 72;
const FF: u8 = 0x0C_u8;
const NL: u8 = b'\n';
const MAX_INT_VALUE: usize = i32::MAX as usize;

mod options {
    pub const HEADER: &str = "header";
    pub const DATE_FORMAT: &str = "date-format";
    pub const DOUBLE_SPACE: &str = "double-space";
    pub const NUMBER_LINES: &str = "number-lines";
    pub const FIRST_LINE_NUMBER: &str = "first-line-number";
    pub const PAGES: &str = "pages";
    pub const OMIT_HEADER: &str = "omit-header";
    pub const OMIT_PAGINATION: &str = "omit-pagination";
    pub const PAGE_LENGTH: &str = "length";
    pub const NO_FILE_WARNINGS: &str = "no-file-warnings";
    pub const FORM_FEED: &str = "form-feed";
    pub const COLUMN_WIDTH: &str = "width";
    pub const PAGE_WIDTH: &str = "page-width";
    pub const ACROSS: &str = "across";
    pub const COLUMN_DOWN: &str = "column-down";
    pub const COLUMNS: &str = "columns";
    pub const COLUMN_CHAR_SEPARATOR: &str = "separator";
    pub const COLUMN_STRING_SEPARATOR: &str = "sep-string";
    pub const MERGE: &str = "merge";
    pub const INDENT: &str = "indent";
    pub const JOIN_LINES: &str = "join-lines";
    pub const HELP: &str = "help";
    pub const FILES: &str = "files";
    pub const EXPAND_TABS: &str = "expand-tabs";
    pub const SHOW_CONTROL_CHARS: &str = "show-control-chars";
    pub const SHOW_NONPRINTING: &str = "show-nonprinting";
}

struct OutputOptions {
    /// Line numbering mode
    number: Option<NumberingMode>,
    header: OsString,
    double_space: bool,
    line_separator: String,
    content_line_separator: String,
    last_modified_time: String,
    start_page: usize,
    end_page: Option<usize>,
    display_header_and_trailer: bool,
    content_lines_per_page: usize,
    page_separator_char: String,
    column_mode_options: Option<ColumnModeOptions>,
    merge_files_print: Option<usize>,
    offset_spaces: usize,
    form_feed_used: bool,
    retain_form_feeds: bool,
    col_sep_for_printing: String,
    line_width: Option<usize>,
    expand_tabs: Option<ExpandTabsOptions>,
    column_width: Option<usize>,
    control_mode: ControlMode,
    printable: [bool; 256],
}

/// One line of an input file, annotated with file, page, and line number.
struct FileLine {
    file_id: usize,
    page_number: usize,
    line_number: usize,
    line_content: Vec<u8>,
    terminated: bool,
    form_feed: bool,
    has_record: bool,
}

impl FileLine {
    fn from_buf(
        file_id: usize,
        page_number: usize,
        line_number: usize,
        buf: &[u8],
        options: &OutputOptions,
    ) -> Result<Self, PrError> {
        // Check the expanded byte length without materializing the expanded line.
        if let Some(tabs) = &options.expand_tabs
            && buf.len().saturating_mul((tabs.width as usize).max(8)) > MAX_INT_VALUE
        {
            let mut expanded = 0;
            for &byte in buf {
                expanded += input_tab_width(expanded, byte, Some(tabs)).unwrap_or(1);
                if expanded > MAX_INT_VALUE {
                    return Err(PrError::IntegerOverflow);
                }
            }
        }

        Ok(Self {
            file_id,
            page_number,
            line_number,
            line_content: buf.to_vec(),
            terminated: true,
            form_feed: false,
            has_record: true,
        })
    }
}

struct ColumnModeOptions {
    columns: usize,
    across_mode: bool,
}

/// Line numbering mode
struct NumberingMode {
    width: usize,
    separator: String,
    first_number: usize,
}

impl Default for NumberingMode {
    fn default() -> Self {
        Self {
            width: 5,
            separator: TAB.to_string(),
            first_number: 1,
        }
    }
}

impl NumberingMode {
    fn display_width(&self) -> usize {
        self.width
            + if self.separator == "\t" {
                8 - self.width % 8
            } else {
                1
            }
    }
}

#[derive(Debug)]
struct ExpandTabsOptions {
    input_char: char,
    width: i32,
}

impl Default for ExpandTabsOptions {
    fn default() -> Self {
        Self {
            width: 8,
            input_char: TAB,
        }
    }
}

#[derive(Clone, Copy)]
enum ControlMode {
    Literal,
    Caret,
    Octal,
}

fn printable_bytes() -> [bool; 256] {
    let mut printable = std::array::from_fn(|byte| (b' '..=b'~').contains(&(byte as u8)));
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "dragonfly",
        target_os = "openbsd",
        target_os = "solaris",
        target_os = "illumos",
        target_os = "aix",
        target_os = "hurd",
    ))]
    {
        // Classify bytes in the requested LC_CTYPE without changing the process locale.
        // SAFETY: the locale name is NUL-terminated and isprint receives unsigned
        // byte values. A successful newlocale owns its handle; the previous thread
        // locale is restored before that handle is freed.
        unsafe {
            let locale = libc::newlocale(libc::LC_CTYPE_MASK, c"".as_ptr(), std::ptr::null_mut());
            if !locale.is_null() {
                let previous = libc::uselocale(locale);
                if !previous.is_null() {
                    for (byte, is_printable) in printable.iter_mut().enumerate() {
                        *is_printable = libc::isprint(byte as libc::c_int) != 0;
                    }
                    libc::uselocale(previous);
                }
                libc::freelocale(locale);
            }
        }
    }
    printable
}

#[derive(Debug, thiserror::Error)]
enum PrError {
    #[error("pr: {msg}")]
    EncounteredErrors { msg: String },

    #[error("pr: {}", strip_errno(.0))]
    Read(io::Error),

    #[error("pr: {}", strip_errno(.0))]
    Write(io::Error),

    #[error("pr: {path}: {}", strip_errno(error))]
    ReadPath { path: PathBuf, error: io::Error },

    #[error("pr: {}", translate!("pr-error-integer-overflow"))]
    IntegerOverflow,
}

pub fn uu_app() -> Command {
    Command::new("pr")
        .version(uucore::crate_version!())
        .help_template(uucore::localized_help_template("pr"))
        .about(translate!("pr-about"))
        .after_help(translate!("pr-after-help"))
        .override_usage(format_usage(&translate!("pr-usage")))
        .infer_long_args(true)
        .args_override_self(true)
        .disable_help_flag(true)
        .arg(
            Arg::new(options::PAGES)
                .long(options::PAGES)
                .help(translate!("pr-help-pages"))
                .value_name("FIRST_PAGE[:LAST_PAGE]"),
        )
        .arg(
            Arg::new(options::HEADER)
                .short('h')
                .long(options::HEADER)
                .help(translate!("pr-help-header"))
                .allow_hyphen_values(true)
                .value_name("STRING"),
        )
        .arg(
            Arg::new(options::DATE_FORMAT)
                .short('D')
                .long(options::DATE_FORMAT)
                .allow_hyphen_values(true)
                .value_name("FORMAT")
                .help(translate!("pr-help-date-format")),
        )
        .arg(
            Arg::new(options::DOUBLE_SPACE)
                .short('d')
                .long(options::DOUBLE_SPACE)
                .help(translate!("pr-help-double-space"))
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::NUMBER_LINES)
                .short('n')
                .long(options::NUMBER_LINES)
                .help(translate!("pr-help-number-lines"))
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("5")
                .value_name("[char][width]"),
        )
        .arg(
            Arg::new(options::FIRST_LINE_NUMBER)
                .short('N')
                .long(options::FIRST_LINE_NUMBER)
                .help(translate!("pr-help-first-line-number"))
                .allow_hyphen_values(true)
                .value_name("NUMBER"),
        )
        .arg(
            Arg::new(options::OMIT_HEADER)
                .short('t')
                .long(options::OMIT_HEADER)
                .help(translate!("pr-help-omit-header"))
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::OMIT_PAGINATION)
                .short('T')
                .long(options::OMIT_PAGINATION)
                .help(translate!("pr-help-omit-pagination"))
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::PAGE_LENGTH)
                .short('l')
                .long(options::PAGE_LENGTH)
                .help(translate!("pr-help-page-length"))
                .allow_hyphen_values(true)
                .value_name("PAGE_LENGTH"),
        )
        .arg(
            Arg::new(options::NO_FILE_WARNINGS)
                .short('r')
                .long(options::NO_FILE_WARNINGS)
                .help(translate!("pr-help-no-file-warnings"))
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::FORM_FEED)
                .short('F')
                .visible_short_alias('f')
                .long(options::FORM_FEED)
                .help(translate!("pr-help-form-feed"))
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::COLUMN_WIDTH)
                .short('w')
                .long(options::COLUMN_WIDTH)
                .help(translate!("pr-help-column-width"))
                .allow_hyphen_values(true)
                .value_name("width"),
        )
        .arg(
            Arg::new(options::PAGE_WIDTH)
                .short('W')
                .long(options::PAGE_WIDTH)
                .help(translate!("pr-help-page-width"))
                .allow_hyphen_values(true)
                .value_name("width"),
        )
        .arg(
            Arg::new(options::ACROSS)
                .short('a')
                .long(options::ACROSS)
                .help(translate!("pr-help-across"))
                .action(ArgAction::SetTrue),
        )
        .arg(
            // -b is a no-op for backwards compatibility (column-down is now the default)
            Arg::new(options::COLUMN_DOWN)
                .short('b')
                .hide(true)
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::COLUMNS)
                .long(options::COLUMNS)
                .help(translate!("pr-help-columns"))
                .value_name("columns"),
        )
        .arg(
            Arg::new(options::COLUMN_CHAR_SEPARATOR)
                .short('s')
                .long(options::COLUMN_CHAR_SEPARATOR)
                .help(translate!("pr-help-column-char-separator"))
                .value_name("char")
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value(""),
        )
        .arg(
            Arg::new(options::COLUMN_STRING_SEPARATOR)
                .short('S')
                .long(options::COLUMN_STRING_SEPARATOR)
                .help(translate!("pr-help-column-string-separator"))
                .value_name("string")
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value(""),
        )
        .arg(
            Arg::new(options::MERGE)
                .short('m')
                .long(options::MERGE)
                .help(translate!("pr-help-merge"))
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::INDENT)
                .short('o')
                .long(options::INDENT)
                .help(translate!("pr-help-indent"))
                .allow_hyphen_values(true)
                .value_name("margin"),
        )
        .arg(
            Arg::new(options::JOIN_LINES)
                .short('J')
                .long(options::JOIN_LINES)
                .help(translate!("pr-help-join-lines"))
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::SHOW_CONTROL_CHARS)
                .short('c')
                .long(options::SHOW_CONTROL_CHARS)
                .help("Print nonprintable characters using caret and octal notation")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::SHOW_NONPRINTING)
                .short('v')
                .long(options::SHOW_NONPRINTING)
                .help("Print nonprintable characters using octal escapes")
                .action(ArgAction::SetTrue),
        )
        .arg(
            Arg::new(options::HELP)
                .long(options::HELP)
                .help(translate!("pr-help-help"))
                .action(ArgAction::Help),
        )
        .arg(
            Arg::new(options::FILES)
                .action(ArgAction::Append)
                .default_value(FILE_STDIN)
                .value_hint(clap::ValueHint::FilePath)
                .value_parser(clap::value_parser!(OsString)),
        )
        .arg(
            Arg::new(options::EXPAND_TABS)
                .long(options::EXPAND_TABS)
                .short('e')
                .num_args(0..=1)
                .require_equals(true)
                .default_missing_value("\t8")
                .value_name("[CHAR][WIDTH]")
                .help(translate!("pr-help-expand-tabs")),
        )
}

#[uucore::main]
pub fn uumain(args: impl uucore::Args) -> UResult<()> {
    let mut command = uu_app();
    // Settle what the options leave to clap's defaults, such as how many
    // values each takes, before the arguments are read against them.
    command.build();
    let (opt_args, operands) = recreate_arguments(args, &command);

    let matches = uucore::clap_localization::handle_clap_result(command, opt_args)?;

    #[allow(clippy::unwrap_used, reason = "default value is set by clap")]
    let files = matches
        .get_many::<OsString>(options::FILES)
        .map(|v| v.map(OsString::as_os_str).collect::<Vec<_>>())
        .unwrap();

    let file_groups: Vec<_> = if matches.get_flag(options::MERGE) {
        vec![files]
    } else {
        files.into_iter().map(|i| vec![i]).collect()
    };

    for file_group in file_groups {
        let result_options = build_options(&matches, &file_group, &operands);
        let options = match result_options {
            Ok(options) => options,
            Err(err) => {
                print_error(&matches, &err);
                return Err(1.into());
            }
        };

        let cmd_result = file_group
            .iter()
            .exactly_one()
            .map_or_else(|_| mpr(&file_group, &options), |group| pr(group, &options));

        if let Err(e) = cmd_result {
            print_error(&matches, &e);
            return Err(1.into());
        }
    }
    Ok(())
}

/// Keep GNU's optional values attached and take legacy numeric operands out of clap's input.
fn recreate_arguments(
    mut args: impl uucore::Args,
    cmd: &Command,
) -> (Vec<OsString>, ColumnPageOperands) {
    let mut operands = ColumnPageOperands::default();
    let mut clap_args = Vec::with_capacity(args.size_hint().0);
    clap_args.extend(args.next());
    let mut pending_value: Option<&Arg> = None;

    for mut arg in args.by_ref() {
        if pending_value
            .take()
            .is_some_and(|opt| arg != "--" || opt.is_allow_hyphen_values_set())
        {
            clap_args.push(arg);
            continue;
        }
        if arg == "--" {
            clap_args.push(arg);
            break;
        }
        if let Some(text) = arg.to_str() {
            // Keep the first whole-token operand of each kind, but never take a
            // required option's value even if it looks like one (`-l -1`, `-w +5`).
            if let Some(digits) = as_column_operand(text) {
                operands.column.get_or_insert_with(|| digits.to_string());
                continue;
            }
            if let Some(spec) = as_page_operand(text) {
                operands.page.get_or_insert_with(|| spec.to_string());
                continue;
            }

            if let Some((opt, value_start)) = value_option(cmd, text) {
                if opt.is_require_equals_set() && value_start < text.len() {
                    // clap consumes one '=', even when the short option's value itself
                    // starts with '=' (for example '-e=4' uses '=' as the tab character).
                    let mut attached = OsString::with_capacity(text.len() + 1);
                    attached.push(&text[..value_start]);
                    attached.push("=");
                    attached.push(&text[value_start..]);
                    arg = attached;
                } else if !opt.is_require_equals_set()
                    && value_start == text.len()
                    && opt.get_num_args().is_some_and(|n| n.min_values() >= 1)
                {
                    pending_value = Some(opt);
                }
            }
        }
        clap_args.push(arg);
    }
    clap_args.extend(args);
    (clap_args, operands)
}

/// Find the value-taking option and the start of any attached short value.
fn value_option<'a>(cmd: &'a Command, arg: &str) -> Option<(&'a Arg, usize)> {
    if let Some(name) = arg.strip_prefix("--") {
        // A bare long name can be an unambiguous prefix, as in clap.
        if name.is_empty() || name.contains('=') {
            return None;
        }
        let named = |opt: &&Arg| {
            opt.get_long() == Some(name)
                || opt.get_all_aliases().is_some_and(|aliases| aliases.contains(&name))
        };
        let prefixed = |opt: &&Arg| {
            opt.get_long().is_some_and(|long| long.starts_with(name))
                || opt
                    .get_all_aliases()
                    .is_some_and(|aliases| aliases.iter().any(|long| long.starts_with(name)))
        };
        let opt = cmd.get_arguments().find(named).or_else(|| {
            let mut opts = cmd.get_arguments().filter(prefixed);
            opts.next().filter(|_| opts.next().is_none())
        })?;
        return opt.get_action().takes_values().then_some((opt, arg.len()));
    }

    // In a short cluster, the first value-taking option owns the rest (`-se` is `-s e`).
    for (index, flag) in arg.strip_prefix('-')?.char_indices() {
        let opt = cmd
            .get_arguments()
            .find(|opt| opt.get_short() == Some(flag))
            .or_else(|| {
                cmd.get_arguments().find(|opt| {
                    opt.get_all_short_aliases()
                        .is_some_and(|aliases| aliases.contains(&flag))
                })
            })?;
        if opt.get_action().takes_values() {
            return Some((opt, 1 + index + flag.len_utf8()));
        }
    }
    None
}

#[derive(Default)]
struct ColumnPageOperands {
    column: Option<String>,
    page: Option<String>,
}

/// Return the digits from a whole-token `-COLUMN` operand.
fn as_column_operand(arg: &str) -> Option<&str> {
    arg.strip_prefix('-')
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// Return the spec from a whole-token `+FIRST[:LAST]` operand.
///
/// GNU takes a spec that is not a page range for a file name, and
/// everything else that starts with `+` for a page operand, valid or not.
fn as_page_operand(arg: &str) -> Option<&str> {
    arg.strip_prefix('+')
        .filter(|spec| !matches!(parse_page_spec(spec), Err(PageSpecError::NotARange)))
}

/// Why a `FIRST[:LAST]` page spec gives no page range. The first three are
/// errors in a number; a spec that is not a range is a file name as a `+`
/// operand and an error as `--pages`.
enum PageSpecError {
    NotANumber,
    InvalidSuffix,
    TooLarge,
    NotARange,
}

/// Read `FIRST[:LAST]` the way GNU does: a number is the digits up to the
/// end or to what follows them, and a page range starts at 1 and does not
/// go backwards.
fn parse_page_spec(spec: &str) -> Result<(usize, Option<usize>), PageSpecError> {
    use PageSpecError::{InvalidSuffix, NotANumber, NotARange, TooLarge};
    fn number(part: &str) -> Result<(usize, &str), PageSpecError> {
        let digits_end = part
            .bytes()
            .position(|b| !b.is_ascii_digit())
            .unwrap_or(part.len());
        let (digits, rest) = part.split_at(digits_end);
        if digits.is_empty() {
            return Err(NotANumber);
        }
        match digits.parse::<usize>() {
            Ok(n) => Ok((n, rest)),
            Err(_) if rest.is_empty() => Err(TooLarge),
            Err(_) => Err(InvalidSuffix),
        }
    }
    let (first, rest) = number(spec)?;
    if first == 0 {
        return Err(NotARange);
    }
    let Some(rest) = rest.strip_prefix(':') else {
        return if rest.is_empty() {
            Ok((first, None))
        } else {
            Err(NotARange)
        };
    };
    let (last, rest) = number(rest)?;
    if !rest.is_empty() {
        Err(InvalidSuffix)
    } else if last < first {
        Err(NotARange)
    } else {
        Ok((first, Some(last)))
    }
}

fn print_error(matches: &ArgMatches, err: &PrError) {
    if !matches.get_flag(options::NO_FILE_WARNINGS) {
        let _ = writeln!(stderr(), "{err}");
    }
}

fn value_too_large(option_message: &str, raw: &str) -> String {
    translate!("pr-error-value-too-large", "message" => option_message, "value" => raw.quote())
}

fn out_of_range(option_message: &str, raw: &str) -> String {
    translate!("pr-error-value-out-of-range", "message" => option_message, "value" => raw.quote())
}

/// Whether `raw` is a `-` followed by digits.
fn is_negative_number(raw: &str) -> bool {
    raw.strip_prefix('-')
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// Parse the value of a numeric option, reported as GNU does: a value that
/// is not a number is quoted after `option_message`, one that does not fit
/// gets the errno text. A leading `+` is accepted.
fn parse_number(raw: &str, option_message: &str) -> Result<usize, PrError> {
    match raw.strip_prefix('+').unwrap_or(raw).parse::<usize>() {
        Ok(n @ ..=MAX_INT_VALUE) => Ok(n),
        Ok(_) => Err(PrError::EncounteredErrors {
            msg: value_too_large(option_message, raw),
        }),
        Err(e) if *e.kind() == IntErrorKind::PosOverflow => Err(PrError::EncounteredErrors {
            msg: value_too_large(option_message, raw),
        }),
        Err(_) => Err(PrError::EncounteredErrors {
            msg: translate!("pr-error-invalid-value", "message" => option_message, "value" => raw.quote()),
        }),
    }
}

/// Like [`parse_number`], for an option that wants a number from 1 up:
/// zero and negative numbers are numbers out of range.
fn parse_positive(raw: &str, option_message: &str) -> Result<usize, PrError> {
    match parse_number(raw, option_message) {
        Ok(0) => Err(PrError::EncounteredErrors {
            msg: out_of_range(option_message, raw),
        }),
        Err(_) if is_negative_number(raw) => Err(PrError::EncounteredErrors {
            msg: out_of_range(option_message, raw),
        }),
        result => result,
    }
}

fn parse_usize(
    matches: &ArgMatches,
    opt: &str,
    option_message: &str,
) -> Option<Result<usize, PrError>> {
    matches
        .get_one::<String>(opt)
        .map(|raw| parse_number(raw, option_message))
}

fn parse_positive_option(
    matches: &ArgMatches,
    opt: &str,
    option_message: &str,
) -> Option<Result<usize, PrError>> {
    matches
        .get_one::<String>(opt)
        .map(|raw| parse_positive(raw, option_message))
}

/// Parse `FIRST[:LAST]` from `--pages` or a `+` operand, named by `option`
/// in the messages, as GNU reports it.
fn parse_page_range(spec: &str, option: &str) -> Result<(usize, Option<usize>), PrError> {
    parse_page_spec(spec).map_err(|err| PrError::EncounteredErrors {
        msg: match err {
            PageSpecError::NotANumber => {
                translate!("pr-error-invalid-pages-argument", "option" => option, "spec" => spec.quote())
            }
            PageSpecError::InvalidSuffix => {
                translate!("pr-error-invalid-pages-suffix", "option" => option, "spec" => spec.quote())
            }
            PageSpecError::TooLarge => {
                translate!("pr-error-pages-argument-too-large", "option" => option, "spec" => spec.quote())
            }
            PageSpecError::NotARange => {
                translate!("pr-error-invalid-pages-range", "range" => spec.quote())
            }
        },
    })
}

fn get_date_format(matches: &ArgMatches) -> String {
    match matches.get_one::<String>(options::DATE_FORMAT) {
        Some(format) => format,
        None => {
            // Replicate behavior from GNU manual.
            if std::env::var("POSIXLY_CORRECT").is_ok()
                // TODO: This needs to be moved to uucore and handled by icu?
                && (std::env::var_os("LC_TIME").as_deref() == Some(OsStr::new("POSIX"))
                    || std::env::var_os("LC_ALL").as_deref() == Some(OsStr::new("POSIX")))
            {
                "%b %e %H:%M %Y"
            } else {
                format::LONG_ISO
            }
        }
    }
    .to_string()
}

#[allow(clippy::cognitive_complexity)]
fn build_options(
    matches: &ArgMatches,
    paths: &[&OsStr],
    operands: &ColumnPageOperands,
) -> Result<OutputOptions, PrError> {
    let form_feed_used = matches.get_flag(options::FORM_FEED);

    let is_merge_mode = matches.get_flag(options::MERGE);

    if is_merge_mode && (matches.contains_id(options::COLUMNS) || operands.column.is_some()) {
        return Err(PrError::EncounteredErrors {
            msg: translate!("pr-error-column-merge-conflict"),
        });
    }

    if is_merge_mode && matches.get_flag(options::ACROSS) {
        return Err(PrError::EncounteredErrors {
            msg: translate!("pr-error-across-merge-conflict"),
        });
    }

    let merge_files_print = if matches.get_flag(options::MERGE) {
        Some(paths.len())
    } else {
        None
    };

    let header = matches.get_one::<String>(options::HEADER).map_or_else(
        || {
            if is_merge_mode || paths[0] == FILE_STDIN {
                OsString::new()
            } else {
                paths[0].to_os_string()
            }
        },
        OsString::from,
    );

    let default_first_number = NumberingMode::default().first_number;
    let first_number = parse_usize(
        matches,
        options::FIRST_LINE_NUMBER,
        &translate!("pr-error-invalid-first-line-number"),
    )
    .unwrap_or(Ok(default_first_number))?;

    let number = matches
        .get_one::<String>(options::NUMBER_LINES)
        .map(|i| {
            let invalid = |arg: &str| PrError::EncounteredErrors {
                msg: format!(
                    "{}\n{}",
                    translate!("pr-error-invalid-number-argument", "arg" => arg.quote()),
                    translate!("pr-try-help-message")
                ),
            };

            let invalid_too_large = |arg: &str| PrError::EncounteredErrors {
                msg: format!(
                    "{}\n{}",
                    value_too_large(
                        "'-n' extra characters or invalid number in the argument",
                        arg
                    ),
                    translate!("pr-try-help-message")
                ),
            };

            let parse_result = i.parse::<usize>();

            if matches!(
                &parse_result,
                Err(e) if *e.kind() == IntErrorKind::PosOverflow
            ) {
                return Err(invalid_too_large(i));
            }

            let separator = if parse_result.is_err() {
                match i.chars().next() {
                    Some(c) if c.is_ascii() => c.to_string(),
                    Some(_) | None => return Err(invalid(i)),
                }
            } else {
                NumberingMode::default().separator
            };

            let width = match parse_result {
                Ok(res @ ..=MAX_INT_VALUE) => res,
                Ok(_) => return Err(invalid_too_large(i)),
                Err(_) => {
                    let digits = i.get(1..).unwrap_or_default();
                    match digits.parse::<usize>() {
                        Ok(res @ ..=MAX_INT_VALUE) => res,
                        Ok(_) => return Err(invalid_too_large(digits)),
                        Err(e) if *e.kind() == IntErrorKind::PosOverflow => {
                            return Err(invalid_too_large(digits));
                        }
                        Err(_) => NumberingMode::default().width,
                    }
                }
            };

            Ok(NumberingMode {
                width,
                separator,
                first_number,
            })
        })
        .transpose()?;

    let mut expand_tabs = matches
        .get_one::<String>(options::EXPAND_TABS)
        .map(|s| {
            s.chars()
                .next()
                .map_or(Ok(ExpandTabsOptions::default()), |c| {
                    let invalid = |arg: &str| PrError::EncounteredErrors {
                        msg: format!(
                            "{}\n{}",
                            translate!("pr-error-invalid-expand-tab-argument", "arg" => arg.quote()),
                            translate!("pr-try-help-message")
                        ),
                    };
                    if c.is_ascii_digit() {
                        let width: i32 = s.parse().map_err(|_e| invalid(s))?;
                        if width <= 0 {
                            return Err(invalid(s));
                        }
                        Ok(ExpandTabsOptions {
                            input_char: TAB,
                            width,
                        })
                    } else if !c.is_ascii() {
                        Err(invalid(s))
                    } else if s.len() > 1 {
                        let width: i32 = s[1..].parse().map_err(|_e| invalid(&s[1..]))?;
                        if width <= 0 {
                            return Err(invalid(&s[1..]));
                        }
                        Ok(ExpandTabsOptions {
                            input_char: c,
                            width,
                        })
                    } else {
                        Ok(ExpandTabsOptions {
                            input_char: c,
                            width: 8,
                        })
                    }
                })
        })
        .transpose()?;

    let double_space = matches.get_flag(options::DOUBLE_SPACE);

    let content_line_separator = if double_space {
        "\n".repeat(2)
    } else {
        "\n".to_string()
    };

    let line_separator = "\n".to_string();

    let last_modified_time = {
        let time = if is_merge_mode || paths[0] == FILE_STDIN {
            Some(SystemTime::now())
        } else {
            metadata(paths.first().unwrap())
                .ok()
                .and_then(|i| i.modified().ok())
        };
        time.and_then(|time| {
            let mut v = Vec::new();
            format_system_time(
                &mut v,
                time,
                &get_date_format(matches),
                FormatSystemTimeFallback::Integer,
            )
            .ok()
            .map(|()| String::from_utf8_lossy(&v).to_string())
        })
        .unwrap_or_default()
    };

    // +page option is less priority than --pages
    let plus_range = operands
        .page
        .as_deref()
        .map(|spec| parse_page_range(spec, "+"))
        .transpose()?;
    let (start_page, end_page) = match matches.get_one::<String>(options::PAGES) {
        Some(spec) => parse_page_range(spec, "--pages")?,
        None => plus_range.unwrap_or((1, None)),
    };

    let default_lines_per_page = if form_feed_used {
        LINES_PER_PAGE_FOR_FORM_FEED
    } else {
        LINES_PER_PAGE
    };

    let page_length = parse_positive_option(
        matches,
        options::PAGE_LENGTH,
        &translate!("pr-error-invalid-page-length"),
    )
    .unwrap_or(Ok(default_lines_per_page))?;

    // `pr --help` states the rule twice: a page length of 10 or less implies
    // `-t`. At exactly 10 the old `<` left the header and trailer in place and
    // subtracted them from the page, so the page had no room for content at all.
    let page_length_le_ht = page_length <= (HEADER_LINES_PER_PAGE + TRAILER_LINES_PER_PAGE);

    let display_header_and_trailer = !page_length_le_ht
        && !matches.get_flag(options::OMIT_HEADER)
        && !matches.get_flag(options::OMIT_PAGINATION);

    let content_lines_per_page = if display_header_and_trailer {
        page_length - (HEADER_LINES_PER_PAGE + TRAILER_LINES_PER_PAGE)
    } else {
        page_length
    };

    let page_separator_char = if matches.get_flag(options::FORM_FEED) {
        let bytes = vec![FF];
        String::from_utf8(bytes).unwrap()
    } else {
        "\n".to_string()
    };

    let across_mode = matches.get_flag(options::ACROSS);

    let column_char_separator = matches.get_one::<String>(options::COLUMN_CHAR_SEPARATOR);
    let column_string_separator = matches.get_one::<String>(options::COLUMN_STRING_SEPARATOR);

    let requested_width = parse_positive_option(
        matches,
        options::COLUMN_WIDTH,
        &translate!("pr-error-invalid-column-width"),
    )
    .transpose()?;
    let column_width = requested_width.unwrap_or(DEFAULT_COLUMN_WIDTH);

    let page_width = parse_positive_option(
        matches,
        options::PAGE_WIDTH,
        &translate!("pr-error-invalid-page-width"),
    )
    .transpose()?;

    // --columns has more priority than -column
    let column_option_value = match matches.get_one::<String>(options::COLUMNS) {
        Some(raw) => Some(parse_positive(
            raw,
            &translate!("pr-error-invalid-number-of-columns"),
        )?),
        None => operands
            .column
            .as_deref()
            .map(|digits| parse_positive(digits, &translate!("pr-error-invalid-number-of-columns")))
            .transpose()?,
    };

    let column_mode_options = column_option_value.map(|columns| ColumnModeOptions {
        columns,
        across_mode,
    });

    // Store the count. Spaces are streamed at print time to avoid huge allocations.
    let offset_spaces = match matches.get_one::<String>(options::INDENT) {
        None => 0,
        Some(raw) => {
            let option_message = translate!("pr-error-invalid-line-offset");
            match parse_number(raw, &option_message) {
                // A negative margin is reported like one that does not fit;
                // a negative zero is zero.
                Err(_) if is_negative_number(raw) => {
                    if raw.parse::<i64>() != Ok(0) {
                        return Err(PrError::EncounteredErrors {
                            msg: value_too_large(&option_message, raw),
                        });
                    }
                    0
                }
                result => result?,
            }
        }
    };

    let columns_to_print =
        merge_files_print.unwrap_or_else(|| column_mode_options.as_ref().map_or(1, |i| i.columns));
    let has_column_option = merge_files_print.is_some() || column_mode_options.is_some();
    let join_lines = matches.get_flag(options::JOIN_LINES)
        || (has_column_option
            && column_char_separator.is_some()
            && column_string_separator.is_none()
            && requested_width.is_none()
            && page_width.is_none());
    let mut col_sep_for_printing = if let Some(separator) = column_string_separator {
        separator.clone()
    } else if let Some(separator) = column_char_separator {
        separator.chars().next().map_or_else(
            || if join_lines { "\t" } else { "" }.to_string(),
            |c| c.to_string(),
        )
    } else if join_lines {
        "\t".to_string()
    } else {
        " ".to_string()
    };
    if columns_to_print > 1 && !join_lines && col_sep_for_printing == "\t" {
        col_sep_for_printing = " ".to_string();
    }
    if columns_to_print > 1 && col_sep_for_printing != "\t" {
        expand_tabs.get_or_insert_with(ExpandTabsOptions::default);
    }

    let line_width = if join_lines {
        None
    } else if has_column_option {
        Some(page_width.unwrap_or(column_width))
    } else {
        page_width
    };
    let column_width = line_width.map(|width| {
        let numbering_width = if merge_files_print.is_some() {
            number.as_ref().map_or(0, NumberingMode::display_width)
        } else {
            0
        };
        width.saturating_sub(numbering_width).saturating_sub(
            col_sep_for_printing
                .len()
                .saturating_mul(columns_to_print - 1),
        ) / columns_to_print
    });
    if column_width == Some(0) {
        return Err(PrError::EncounteredErrors {
            msg: "page width too narrow".to_string(),
        });
    }
    let control_mode = if matches.get_flag(options::SHOW_NONPRINTING) {
        ControlMode::Octal
    } else if matches.get_flag(options::SHOW_CONTROL_CHARS) {
        ControlMode::Caret
    } else {
        ControlMode::Literal
    };

    Ok(OutputOptions {
        number,
        header,
        double_space,
        line_separator,
        content_line_separator,
        last_modified_time,
        start_page,
        end_page,
        display_header_and_trailer,
        content_lines_per_page,
        page_separator_char,
        column_mode_options,
        merge_files_print,
        offset_spaces,
        form_feed_used,
        retain_form_feeds: !matches.get_flag(options::OMIT_PAGINATION),
        col_sep_for_printing,
        line_width,
        expand_tabs,
        column_width,
        control_mode,
        printable: printable_bytes(),
    })
}

/// Read the entire contents of the given path into memory.
///
/// If `name` is `"-"`, then read from stdin.
fn read_to_end(name: &OsStr) -> Result<Vec<u8>, PrError> {
    if name == "-" {
        let mut f = stdin();
        let mut buf = vec![];
        f.read_to_end(&mut buf).map_err(PrError::Read)?;
        Ok(buf)
    } else {
        let path = PathBuf::from(name);
        std::fs::read(&path).map_err(|error| PrError::ReadPath { path, error })
    }
}

fn input_tab_width(
    position: usize,
    byte: u8,
    expand: Option<&ExpandTabsOptions>,
) -> Option<usize> {
    let stop = match expand {
        Some(tabs) if byte == tabs.input_char as u8 => tabs.width as usize,
        _ if byte == b'\t' => 8,
        _ => return None,
    };
    Some(stop - position % stop)
}

fn pr(name: &OsStr, options: &OutputOptions) -> Result<i32, PrError> {
    // Read the entire contents of the file into a buffer.
    //
    // TODO Read incrementally.
    let buf = read_to_end(name)?;

    let mut writer = stdout().lock();
    let (pages, page_count) = get_pages(options, 0, &buf)?;
    if options.start_page > page_count {
        show_error!(
            "{}",
            translate!(
                "pr-error-starting-page-exceeds-page-count",
                "start" => options.start_page,
                "count" => page_count
            )
        );
        return Ok(0);
    }

    // Split the text into pages, and then print each line in each page.
    for page_with_page_number in pages {
        let page_number = page_with_page_number.0 + 1;
        let page = page_with_page_number.1;
        write_page(&mut writer, &page, options, page_number).map_err(PrError::Write)?;
    }

    Ok(0)
}

/// A page of lines, along with its page number.
type NumberedPage = (usize, Vec<FileLine>);

/// Group lines of a file into pages.
///
/// Returns a list of the form `(page_num, lines)` and the total page count.
fn get_pages(
    options: &OutputOptions,
    file_id: usize,
    buf: &[u8],
) -> Result<(Vec<NumberedPage>, usize), PrError> {
    let start_page = options.start_page;
    let end_page = options.end_page;
    let lines_needed_per_page = lines_to_read_for_page(options);

    // Keep a running total of the number of lines read, starting with
    // 0 or another specified number.
    let mut line_num = get_start_line_number(options);

    // We will collect each page into a list of pages, along with
    // its page number.
    let mut pages: Vec<(usize, Vec<FileLine>)> = vec![];

    // We will build each page iteratively, since one page may
    // contain multiple lines and may be interrupted by either a
    // form feed or by reaching a line limit.
    let mut page = vec![];
    let mut page_num = 0;

    // Remember the index of the end of the last line to use as the
    // beginning of the next line.
    let mut prev = 0;

    // Search for either the form feed character `\f` or the newline
    // character `\n`. The newline character marks the end of a line,
    // and a page comprises several lines. A form feed character marks
    // the end of a page regardless of how many lines have been read.
    for i in memchr::memchr2_iter(FF, NL, buf) {
        if buf[i] == FF {
            // Treat everything up to (but not including) the form feed
            // character as the last line of the page.
            if i > prev {
                let mut file_line =
                    FileLine::from_buf(file_id, page_num, line_num, &buf[prev..i], options)?;
                file_line.terminated = false;
                page.push(file_line);
                line_num += 1;
            }
            if page.is_empty() {
                let mut marker = FileLine::from_buf(file_id, page_num, line_num, b"", options)?;
                marker.has_record = false;
                page.push(marker);
            }
            page.last_mut().unwrap().form_feed = true;

            // Remember where the last line ended.
            prev = i + 1;

            // The page is finished, so we add it to the list of
            // pages and clear the `page` buffer for the next
            // iteration.
            //
            // TODO Optimization opportunity: don't bother pushing
            // lines and pages if we aren't going to display it.
            if start_page <= page_num + 1 && end_page.is_none_or(|e| page_num < e) {
                pages.push((page_num, std::mem::take(&mut page)));
            }
            page_num += 1;
            page.clear();
        } else {
            // Add everything up to (but not including) the newline
            // character as one line of the page.
            if i > 0 && i == prev && buf[i - 1] == FF {
                // If the file has the pattern `\f\n`, don't treat the
                // `\n` as its own line; instead ignore the empty line.
            } else {
                let file_line =
                    FileLine::from_buf(file_id, page_num, line_num, &buf[prev..i], options)?;
                page.push(file_line);
                line_num += 1;
            }

            // Remember where the last line ended.
            prev = i + 1;

            // If the page is finished, add it to the list of pages
            // and clear the `page` buffer for the next iteration.
            if page.len() >= lines_needed_per_page {
                if start_page <= page_num + 1 && end_page.is_none_or(|e| page_num < e) {
                    pages.push((page_num, std::mem::take(&mut page)));
                }
                page_num += 1;
                page.clear();
            }
        }
    }

    // Consider all trailing bytes as the last line.
    if prev < buf.len() {
        let mut file_line =
            FileLine::from_buf(file_id, page_num, line_num, &buf[prev..], options)?;
        file_line.terminated = false;
        page.push(file_line);
    }

    // Consider all trailing lines as the last page.
    if !page.is_empty() && start_page <= page_num + 1 && end_page.is_none_or(|e| page_num < e) {
        pages.push((page_num, std::mem::take(&mut page)));
    }

    Ok((pages, page_num + 1))
}

/// Key used to group lines together according to their file and page number.
fn group_key(num_files: usize, line: &FileLine) -> usize {
    (line.page_number + 1) * num_files + line.file_id
}

/// Group each line by its file and page number.
///
/// The input list of `lines` must be already sorted according to the
/// `group_key`.
fn group_lines(num_files: usize, lines: Vec<FileLine>) -> Vec<(usize, Vec<FileLine>)> {
    let mut result: Vec<(usize, Vec<FileLine>)> = vec![];
    let mut current_key: Option<usize> = None;
    let mut current_group: Vec<FileLine> = vec![];

    for file_line in lines {
        match current_key {
            None => {
                current_key = Some(group_key(num_files, &file_line));
                current_group.push(file_line);
            }
            Some(key) if group_key(num_files, &file_line) == key => {
                current_group.push(file_line);
            }
            Some(key) => {
                result.push((key, std::mem::take(&mut current_group)));
                current_key = Some(group_key(num_files, &file_line));
                current_group.push(file_line);
            }
        }
    }
    if let Some(k) = current_key {
        result.push((k, current_group));
    }
    result
}

/// Group each line by its file and page number.
///
/// Each group can then be merged into columns of a single page.
fn get_file_line_groups(
    options: &OutputOptions,
    paths: &[&OsStr],
) -> Result<Vec<(usize, Vec<FileLine>)>, PrError> {
    let num_files = paths.len();
    let mut all_lines = vec![];
    for (file_id, path) in paths.iter().enumerate() {
        // Read the entire contents of the file into a buffer.
        //
        // TODO Read incrementally.
        let buf = read_to_end(path)?;

        // Split the text into pages and collect each line for
        // subsequent grouping.
        let (pages, _) = get_pages(options, file_id, &buf)?;
        for (_, mut page) in pages {
            all_lines.append(&mut page);
        }
    }
    // Sort each line by group number and then by line number.
    all_lines.sort_by_key(|l| (group_key(num_files, l), l.line_number));

    Ok(group_lines(num_files, all_lines))
}

fn mpr(paths: &[&OsStr], options: &OutputOptions) -> Result<i32, PrError> {
    let file_line_groups = get_file_line_groups(options, paths)?;

    if file_line_groups.is_empty() {
        return Ok(0);
    }

    let mut writer = stdout().lock();
    let start_page = options.start_page;
    let mut lines = Vec::new();
    let mut page_counter = start_page;

    for (_key, file_line_group) in file_line_groups {
        for file_line in file_line_group {
            let new_page_number = file_line.page_number + 1;
            if page_counter != new_page_number {
                write_page(&mut writer, &lines, options, page_counter).map_err(PrError::Write)?;
                lines = Vec::new();
                page_counter = new_page_number;
            }
            lines.push(file_line);
        }
    }

    write_page(&mut writer, &lines, options, page_counter).map_err(PrError::Write)?;

    Ok(0)
}

fn write_page(
    writer: &mut impl Write,
    lines: &[FileLine],
    options: &OutputOptions,
    page: usize,
) -> io::Result<()> {
    let line_separator = options.line_separator.as_bytes();
    let page_separator = options.page_separator_char.as_bytes();

    let header = header_content(options, page);
    let trailer_content = trailer_content(options);

    for x in header {
        writer.write_all(&x)?;
        writer.write_all(line_separator)?;
    }

    write_columns(writer, lines, options)?;

    for (index, x) in trailer_content.iter().enumerate() {
        writer.write_all(x.as_bytes())?;
        if index + 1 != trailer_content.len() {
            writer.write_all(line_separator)?;
        }
    }
    if options.display_header_and_trailer || options.form_feed_used {
        writer.write_all(page_separator)?;
    } else if options.retain_form_feeds && lines.iter().any(|line| line.form_feed) {
        writer.write_all(&[FF])?;
    }
    writer.flush()?;
    Ok(())
}

/// Group the lines of the input file in columns read left-to-right.
fn to_table_across(
    content_lines_per_page: usize,
    columns: usize,
    lines: &[FileLine],
) -> Vec<Vec<Option<&FileLine>>> {
    (0..content_lines_per_page)
        .map(|i| (0..columns).map(|j| lines.get(i * columns + j)).collect())
        .collect()
}

/// Group the lines of the input files in columns, one column per file.
fn to_table_merged(
    content_lines_per_page: usize,
    columns: usize,
    lines: &[FileLine],
) -> Vec<Vec<Option<&FileLine>>> {
    let mut table = vec![vec![None; columns]; content_lines_per_page];
    let mut file_id = None;
    let mut row = 0;
    for line in lines {
        if !line.has_record {
            continue;
        }
        if file_id != Some(line.file_id) {
            file_id = Some(line.file_id);
            row = 0;
        }
        table[row][line.file_id] = Some(line);
        row += 1;
    }
    table
}

/// Group lines of the file in columns, going top-to-bottom then left-to-right.
///
/// This function should be applied when there are more lines than the
/// total number of cells in the table.
fn to_table(
    content_lines_per_page: usize,
    columns: usize,
    lines: &[FileLine],
) -> Vec<Vec<Option<&FileLine>>> {
    (0..content_lines_per_page)
        .map(|i| {
            (0..columns)
                .map(|j| lines.get(content_lines_per_page * j + i))
                .collect()
        })
        .collect()
}

/// Group lines of the file in columns, going top-to-bottom then left-to-right.
///
/// This function should be applied when there are fewer lines than the
/// total number of cells in the table.
///
/// The lines are spread over the columns the way `pr` fills a page it cannot
/// fill completely: every column takes the ceiling of what is still unplaced
/// divided by the number of columns left to fill, so the leftmost columns are
/// the long ones and no line is left over.
fn to_table_short_file(
    content_lines_per_page: usize,
    columns: usize,
    lines: &[FileLine],
) -> Vec<Vec<Option<&FileLine>>> {
    let mut bounds = Vec::with_capacity(columns + 1);
    bounds.push(0);
    let mut placed = 0;
    for column in 0..columns {
        placed += (lines.len() - placed).div_ceil(columns - column);
        bounds.push(placed);
    }

    let num_rows = (0..columns)
        .map(|j| bounds[j + 1] - bounds[j])
        .max()
        .unwrap_or(0);
    let mut table: Vec<Vec<_>> = (0..num_rows)
        .map(|i| {
            (0..columns)
                .map(|j| {
                    let index = bounds[j] + i;
                    (index < bounds[j + 1]).then(|| &lines[index])
                })
                .collect()
        })
        .collect();
    // Fill the rest with Nones.
    for _ in num_rows..content_lines_per_page {
        table.push(vec![None; columns]);
    }
    table
}

/// Write `n` space characters to `out` in fixed-size chunks, so the indent is
/// streamed rather than allocated up front.
fn write_offset_spaces(out: &mut impl Write, mut n: usize) -> io::Result<()> {
    const SPACES: [u8; 256] = [b' '; 256];
    while n > 0 {
        let chunk = n.min(SPACES.len());
        out.write_all(&SPACES[..chunk])?;
        n -= chunk;
    }
    Ok(())
}

fn write_columns(
    writer: &mut impl Write,
    lines: &[FileLine],
    options: &OutputOptions,
) -> io::Result<()> {
    if !lines.iter().any(|line| line.has_record) {
        return Ok(());
    }
    let line_separator = options.content_line_separator.as_bytes();
    let content_lines_per_page = if options.double_space {
        (options.content_lines_per_page / 2).max(1)
    } else {
        options.content_lines_per_page
    };
    let columns = options
        .merge_files_print
        .unwrap_or_else(|| get_columns(options));
    let merge = options.merge_files_print.is_some();
    let across_mode = options
        .column_mode_options
        .as_ref()
        .is_some_and(|i| i.across_mode);
    let table = if merge {
        to_table_merged(content_lines_per_page, columns, lines)
    } else if across_mode {
        to_table_across(content_lines_per_page, columns, lines)
    } else if lines.len() < content_lines_per_page * columns {
        to_table_short_file(content_lines_per_page, columns, lines)
    } else {
        to_table(content_lines_per_page, columns, lines)
    };

    let no_trailer = options.form_feed_used || !options.display_header_and_trailer;
    for row in table {
        let Some(last_filled) = row.iter().rposition(Option::is_some) else {
            if no_trailer {
                break;
            }
            writer.write_all(line_separator)?;
            continue;
        };
        let cells = if merge { columns } else { last_filled + 1 };
        let merge_line_number = row
            .iter()
            .flatten()
            .map(|line| line.line_number)
            .max()
            .unwrap_or(0);
        let merge_number_width = if merge {
            options
                .number
                .as_ref()
                .map_or(0, NumberingMode::display_width)
        } else {
            0
        };
        let mut output = ColumnWriter {
            writer: &mut *writer,
            printable: &options.printable,
            position: 0,
            pending_spaces: 0,
            tabify: columns > 1,
        };
        output.spaces(options.offset_spaces)?;
        for (index, cell) in row.iter().take(cells).enumerate() {
            let number = options.number.as_ref().filter(|_| !merge || index == 0);
            if index > 0 {
                if let Some(width) = options.column_width {
                    let before_separator = options.offset_spaces
                        + merge_number_width
                        + index * width
                        + (index - 1) * options.col_sep_for_printing.len();
                    output.pad_to(before_separator)?;
                }
                output.bytes(options.col_sep_for_printing.as_bytes())?;
                // Empty cells and the terminal column still occupy their place in the row.
                if number.is_some()
                    || index + 1 == columns
                    || cell.is_none_or(|line| line.line_content.is_empty())
                {
                    output.flush_spaces()?;
                }
            }
            if let Some(number) = number {
                let line_number = if merge {
                    merge_line_number
                } else {
                    cell.map_or(0, |line| line.line_number)
                };
                write_line_number(&mut output, number, line_number, columns > 1)?;
            }
            if let Some(line) = cell {
                let input_position = if merge || options.column_width.is_none() {
                    0
                } else {
                    number.map_or(0, NumberingMode::display_width)
                };
                write_content(&mut output, &line.line_content, options, input_position)?;
            }
        }
        // A form feed or EOF can end a record without an input newline to double.
        if options.double_space
            && row
                .iter()
                .flatten()
                .any(|line| !line.terminated || line.form_feed)
        {
            output.writer.write_all(b"\n")?;
        } else {
            output.writer.write_all(line_separator)?;
        }
    }
    Ok(())
}

struct ColumnWriter<'a, W> {
    writer: &'a mut W,
    printable: &'a [bool; 256],
    position: usize,
    pending_spaces: usize,
    tabify: bool,
}

impl<W: Write> ColumnWriter<'_, W> {
    fn spaces(&mut self, count: usize) -> io::Result<()> {
        if self.tabify {
            self.pending_spaces += count;
        } else {
            write_offset_spaces(self.writer, count)?;
            self.position += count;
        }
        Ok(())
    }

    fn pad_to(&mut self, position: usize) -> io::Result<()> {
        self.spaces(position.saturating_sub(self.position + self.pending_spaces))
    }

    fn flush_spaces(&mut self) -> io::Result<()> {
        let goal = self.position + self.pending_spaces;
        while goal - self.position > 1 {
            let next_tab = self.position + 8 - self.position % 8;
            if next_tab > goal {
                break;
            }
            self.writer.write_all(b"\t")?;
            self.position = next_tab;
        }
        write_offset_spaces(self.writer, goal - self.position)?;
        self.position = goal;
        self.pending_spaces = 0;
        Ok(())
    }

    fn byte(&mut self, byte: u8) -> io::Result<()> {
        if byte == b' ' {
            return self.spaces(1);
        }
        self.flush_spaces()?;
        self.writer.write_all(&[byte])?;
        self.position = match byte {
            b'\t' => self.position + 8 - self.position % 8,
            b'\x08' => self.position.saturating_sub(1),
            _ => self.position + usize::from(self.printable[usize::from(byte)]),
        };
        Ok(())
    }

    fn bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        for &byte in bytes {
            self.byte(byte)?;
        }
        Ok(())
    }
}

fn write_line_number(
    output: &mut ColumnWriter<'_, impl Write>,
    number: &NumberingMode,
    mut value: usize,
    multiple_columns: bool,
) -> io::Result<()> {
    let mut digits = [0_u8; 20];
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    let digits = &digits[start.max(digits.len().saturating_sub(number.width))..];
    output.spaces(number.width - digits.len())?;
    output.bytes(digits)?;
    if multiple_columns && number.separator == "\t" {
        output.spaces(number.display_width() - number.width)
    } else {
        output.bytes(number.separator.as_bytes())
    }
}

fn write_content(
    output: &mut ColumnWriter<'_, impl Write>,
    content: &[u8],
    options: &OutputOptions,
    mut position: usize,
) -> io::Result<()> {
    let expand = options.expand_tabs.as_ref();
    for &byte in content {
        if let Some(width) = input_tab_width(position, byte, expand) {
            if options
                .column_width
                .is_some_and(|limit| position + width > limit)
            {
                break;
            }
            if expand.is_some() {
                output.spaces(width)?;
            } else {
                output.byte(byte)?;
            }
            position += width;
            continue;
        }

        let printable = options.printable[usize::from(byte)];
        let width = if printable {
            1
        } else {
            match options.control_mode {
                ControlMode::Octal => 4,
                ControlMode::Caret if byte < 0x80 => 2,
                ControlMode::Caret => 4,
                ControlMode::Literal => 0,
            }
        };
        if options
            .column_width
            .is_some_and(|limit| position + width > limit)
        {
            break;
        }
        if !printable && !matches!(options.control_mode, ControlMode::Literal) {
            if matches!(options.control_mode, ControlMode::Caret) && byte < 0x80 {
                output.bytes(&[b'^', byte ^ 0x40])?;
            } else {
                output.bytes(&[
                    b'\\',
                    b'0' + (byte >> 6),
                    b'0' + ((byte >> 3) & 7),
                    b'0' + (byte & 7),
                ])?;
            }
        } else if byte == b'\x08' {
            if position == 0 {
                continue;
            }
            position -= 1;
            output.byte(byte)?;
            continue;
        } else {
            output.byte(byte)?;
        }
        position += width;
    }
    Ok(())
}

/// Returns a five line header content if displaying header is not disabled by
/// using `NO_HEADER_TRAILER_OPTION` option.
fn header_content(options: &OutputOptions, page: usize) -> Vec<Vec<u8>> {
    if !options.display_header_and_trailer {
        return Vec::new();
    }

    // The header should be formatted with proper spacing:
    // - Date/time on the left
    // - Filename centered
    // - "Page X" on the right
    let date_part = &options.last_modified_time;
    let filename = &options.header;
    let page_part = format!("{} {page}", translate!("pr-page"));

    // Use the line width if available, otherwise use default of 72
    let total_width = options.line_width.unwrap_or(DEFAULT_COLUMN_WIDTH);

    let date_len = date_part.chars().count();
    let filename_len = filename.to_string_lossy().chars().count();
    let page_len = page_part.chars().count();

    let header_line = if date_len + filename_len + page_len + 2 < total_width {
        // The filename should be centered between the date and page parts
        let space_for_filename = total_width - date_len - page_len;
        let padding_before_filename = (space_for_filename - filename_len) / 2;
        let padding_after_filename = space_for_filename - filename_len - padding_before_filename;

        let mut line = Vec::with_capacity(total_width);
        line.extend_from_slice(date_part.as_bytes());
        line.extend(std::iter::repeat_n(b' ', padding_before_filename));
        line.extend_from_slice(filename.as_encoded_bytes());
        line.extend(std::iter::repeat_n(b' ', padding_after_filename));
        line.extend_from_slice(page_part.as_bytes());
        line
    } else {
        // If content is too long, just use single spaces
        [
            date_part.as_bytes(),
            b" ",
            filename.as_encoded_bytes(),
            b" ",
            page_part.as_bytes(),
        ]
        .concat()
    };

    vec![Vec::new(), Vec::new(), header_line, Vec::new(), Vec::new()]
}

/// Returns five empty lines as trailer content if displaying trailer
/// is not disabled by using `NO_HEADER_TRAILER_OPTION`option.
fn trailer_content(options: &OutputOptions) -> Vec<String> {
    if options.display_header_and_trailer && !options.form_feed_used {
        vec![
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ]
    } else {
        Vec::new()
    }
}

/// Returns starting line number for the file to be printed.
/// If -N is specified the first line number changes otherwise
/// default is 1.
fn get_start_line_number(opts: &OutputOptions) -> usize {
    opts.number.as_ref().map_or(1, |i| i.first_number)
}

/// Returns number of lines to read from input for constructing one page of pr output.
/// If double space -d is used lines are halved.
/// If columns --columns is used the lines are multiplied by the value.
fn lines_to_read_for_page(opts: &OutputOptions) -> usize {
    let content_lines_per_page = opts.content_lines_per_page;
    let columns = get_columns(opts);
    if opts.double_space {
        (content_lines_per_page / 2).max(1) * columns
    } else {
        content_lines_per_page * columns
    }
}

/// Returns number of columns to output
fn get_columns(opts: &OutputOptions) -> usize {
    opts.column_mode_options.as_ref().map_or(1, |i| i.columns)
}
