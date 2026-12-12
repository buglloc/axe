use std::collections::VecDeque;
use std::ops::Range;
use std::time::{Duration, Instant};

use brush_core::{ErrorKind, ExecutionContext, builtins, env, error, expansion, variables};

use brush_core::sys::poll::InputReadiness;
#[cfg(unix)]
use brush_core::sys::poll::{InputPoll, poll_for_input_or_signal};
use std::io::{Read, Write};
use utf8_chars::BufReadCharsExt;

/// Exit code returned when `read` times out.
/// This is 128 + SIGALRM (14) = 142, matching bash behavior.
const TIMEOUT_EXIT_CODE: u8 = 142;

/// ASCII control character for Ctrl+C (ETX - End of Text).
const CTRL_C: char = '\x03';
/// ASCII control character for Ctrl+D (EOT - End of Transmission).
const CTRL_D: char = '\x04';
/// Backslash character used for escape processing.
const BACKSLASH: char = '\\';
/// Default line delimiter (newline).
const DEFAULT_DELIMITER: char = '\n';
/// NUL character used as delimiter when `-d ''` is specified.
const NUL_DELIMITER: char = '\0';

/// Parse standard input.
#[derive(winnow_args::Args)]
#[arg(disable_help_short, disable_version_flag, disable_help_subcommand)]
pub(crate) struct ReadCommand {
    /// Use readline-like input.
    #[arg(short = 'e')]
    use_readline: bool,

    /// Read input in raw mode; no escape sequences.
    #[arg(short = 'r')]
    raw_mode: bool,

    /// Do not echo input.
    #[arg(short = 's')]
    silent: bool,

    /// Optionally, name of an array variable to receive read words
    /// of input.
    #[arg(short = 'a', value_name = "VAR_NAME")]
    array_variable: Option<String>,

    /// Optionally, a delimiter to use other than a newline character.
    #[arg(short = 'd')]
    delimiter: Option<String>,

    /// Provide text to use as initial input for readline.
    #[arg(short = 'i', value_name = "STR")]
    initial_text: Option<String>,

    /// Read only the first N characters or until a specified
    /// delimiter is reached, whichever happens first.
    #[arg(short = 'n', value_name = "COUNT")]
    return_after_n_chars: Option<usize>,

    /// Read exactly N characters, ignoring any specified delimiter.
    #[arg(short = 'N', value_name = "COUNT")]
    return_after_n_chars_no_delimiter: Option<usize>,

    /// Prompt to display before reading.
    #[arg(short = 'p')]
    prompt: Option<String>,

    /// Specify timeout in seconds; fail if the timeout elapses before
    /// input is completed.
    #[arg(short = 't', value_name = "SECONDS", allow_hyphen_values)]
    timeout_in_seconds: Vec<String>,

    /// File descriptor to read from instead of stdin.
    #[arg(short = 'u', value_name = "FD")]
    fd_num_to_read: Vec<u8>,

    /// Optionally, names of variables to receive read input.
    #[arg(positional)]
    variable_names: Vec<String>,
}

brush_winnow_args_adapter::impl_parse_args!(ReadCommand);

impl<SE: brush_core::ShellExtensions> builtins::Builtin<SE> for ReadCommand {
    type Error = brush_core::Error;

    async fn execute(
        self,
        mut context: ExecutionContext<'_, SE>,
    ) -> Result<brush_core::ExecutionResult, Self::Error> {
        if self.use_readline {
            return error::unimp("read -e");
        }
        if self.initial_text.is_some() {
            return error::unimp("read -i");
        }

        // Every -t and -u given is checked before reading, and the last one is used.
        let mut timeout = None;
        for spec in &self.timeout_in_seconds {
            let Some(parsed) = parse_timeout(spec) else {
                writeln!(
                    context.stderr(),
                    "{}: {spec}: invalid timeout specification",
                    context.command_name
                )?;
                return Ok(brush_core::ExecutionResult::general_error());
            };
            timeout = Some(parsed);
        }

        let mut fd_num = brush_core::openfiles::OpenFiles::STDIN_FD;
        for fd in &self.fd_num_to_read {
            fd_num = brush_core::ShellFd::from(*fd);
            context
                .try_fd(fd_num)
                .ok_or_else(|| ErrorKind::BadFileDescriptor(fd_num))?;
        }

        // Retrieve the file.
        let input_stream = context
            .try_fd(fd_num)
            .ok_or_else(|| ErrorKind::BadFileDescriptor(fd_num))?;

        if timeout == Some(Duration::ZERO) {
            return Ok(
                if brush_core::sys::poll::poll_for_input(&input_stream, Duration::ZERO)
                    .unwrap_or(false)
                {
                    brush_core::ExecutionResult::success()
                } else {
                    brush_core::ExecutionResult::general_error()
                },
            );
        }

        let (line, result) = match self.read_line(input_stream, &mut context, timeout).await? {
            #[cfg(unix)]
            ReadResult::Unassigned(result) => return Ok(result),
            ReadResult::Line(line) => (line, brush_core::ExecutionResult::success()),
            ReadResult::Eof(line) => (line, brush_core::ExecutionResult::general_error()),
            ReadResult::Interrupted => (
                ReadLine::default(),
                brush_core::ExecutionResult::general_error(),
            ),
            ReadResult::TimedOut(line) => {
                (line, brush_core::ExecutionResult::new(TIMEOUT_EXIT_CODE))
            }
        };

        let ifs = if self.return_after_n_chars_no_delimiter.is_some() {
            // `-N` does not split or trim the input.
            std::borrow::Cow::Borrowed("")
        } else {
            context.shell.ifs()
        }
        .into_owned();
        if !assign_input_to_variables(
            &mut context,
            line,
            &ifs,
            self.array_variable.as_deref(),
            &self.variable_names,
        )
        .await?
        {
            return Ok(brush_core::ExecutionResult::general_error());
        }

        Ok(result)
    }
}

async fn assign_input_to_variables(
    context: &mut ExecutionContext<'_, impl brush_core::ShellExtensions>,
    line: ReadLine,
    ifs: &str,
    array_variable: Option<&str>,
    variable_names: &[String],
) -> Result<bool, brush_core::Error> {
    if let Some(name) = array_variable {
        if !env::valid_variable_name(name) {
            return invalid_identifier(context, name);
        }
        let values = line
            .fields(ifs)
            .map(|field| (None, line.text[field].to_owned()))
            .collect();
        let lookup = env::EnvironmentLookup::Anywhere;
        let mut value = variables::ShellValueLiteral::Array(variables::ArrayLiteral::new(values));
        if context.shell.assignment_is_integer(name, lookup) {
            value.evaluate_as_integer(context.shell)?;
        }
        context.shell.env_mut().update_or_add(
            name,
            value,
            |_| Ok(()),
            lookup,
            env::EnvironmentScope::Global,
        )?;
        return Ok(true);
    }

    if let Some((last, names)) = variable_names.split_last() {
        if names.is_empty() && ifs.is_empty() {
            return assign_scalar(context, last, line.text).await;
        }
        let mut fields = line.fields(ifs);
        for name in names {
            let value = fields
                .next()
                .map_or_else(String::new, |field| line.text[field].to_owned());
            if !assign_scalar(context, name, value).await? {
                return Ok(false);
            }
        }
        let value = fields.next().map_or_else(String::new, |field| {
            if fields.next().is_some() {
                // A remainder spanning multiple fields retains the original separators.
                line.text[field.start..line.trimmed_end(ifs)].to_owned()
            } else {
                line.text[field].to_owned()
            }
        });
        assign_scalar(context, last, value).await
    } else {
        assign_scalar(context, "REPLY", line.text).await
    }
}

async fn assign_scalar(
    context: &mut ExecutionContext<'_, impl brush_core::ShellExtensions>,
    name: &str,
    mut value: String,
) -> Result<bool, brush_core::Error> {
    if env::valid_variable_name(name) {
        let lookup = env::EnvironmentLookup::Anywhere;
        if context.shell.assignment_is_integer(name, lookup) {
            brush_core::arithmetic::evaluate_assignment(context.shell, &mut value)?;
        }
        context.shell.env_mut().update_or_add(
            name,
            variables::ShellValueLiteral::Scalar(value),
            |_| Ok(()),
            lookup,
            env::EnvironmentScope::Global,
        )?;
    } else if matches!(
        brush_parser::word::parse_parameter(name, &context.shell.parser_options()),
        Ok(brush_parser::word::Parameter::NamedWithIndex { name, index })
            if env::valid_variable_name(&name) && !index.is_empty()
    ) {
        expansion::assign_to_named_parameter(context.shell, &context.params, name, value).await?;
    } else {
        return invalid_identifier(context, name);
    }
    Ok(true)
}

fn invalid_identifier(
    context: &ExecutionContext<'_, impl brush_core::ShellExtensions>,
    name: &str,
) -> Result<bool, brush_core::Error> {
    writeln!(
        context.stderr(),
        "{}: `{name}': not a valid identifier",
        context.command_name
    )?;
    Ok(false)
}

#[derive(Default)]
struct ReadLine {
    text: String,
    // Byte offsets of backslash-quoted characters, which never split a field.
    quoted: Vec<usize>,
}

impl ReadLine {
    fn fields<'a>(&'a self, ifs: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        let mut quoted = self.quoted.iter().copied().peekable();
        let mut chars = self
            .text
            .char_indices()
            .map(move |(offset, ch)| {
                let separator = quoted.next_if_eq(&offset).is_none() && ifs.contains(ch);
                (offset, separator, separator && is_ifs_whitespace(ch))
            })
            .peekable();

        std::iter::from_fn(move || {
            while chars.next_if(|&(_, _, whitespace)| whitespace).is_some() {}
            let start = chars.peek()?.0;
            while chars.next_if(|&(_, separator, _)| !separator).is_some() {}
            let end = chars
                .peek()
                .map_or(self.text.len(), |&(offset, _, _)| offset);

            // IFS whitespace next to a non-whitespace separator is part of that separator.
            while chars.next_if(|&(_, _, whitespace)| whitespace).is_some() {}
            chars.next_if(|&(_, separator, _)| separator);

            Some(start..end)
        })
    }

    fn trimmed_end(&self, ifs: &str) -> usize {
        let mut quoted = self.quoted.iter().copied().rev().peekable();
        self.text
            .char_indices()
            .rev()
            .find(|&(offset, ch)| {
                quoted.next_if_eq(&offset).is_some() || !is_ifs_whitespace(ch) || !ifs.contains(ch)
            })
            .map_or(0, |(offset, ch)| offset + ch.len_utf8())
    }
}

const fn is_ifs_whitespace(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n')
}

enum ReadResult {
    Line(ReadLine),
    Eof(ReadLine),
    Interrupted,
    TimedOut(ReadLine),
    #[cfg(unix)]
    Unassigned(brush_core::ExecutionResult),
}

struct InputReader {
    /// The input source.
    input: std::io::BufReader<PolledInput>,
    /// Bytes from a malformed UTF-8 sequence, still owed to the caller one at a time.
    pending: VecDeque<char>,
    readiness: InputReadiness,
    /// Restores terminal settings on drop. Present only for raw terminal input.
    term_mode: Option<brush_core::terminal::AutoModeGuard>,
}

/// Events that can occur when reading input.
enum InputEvent {
    /// A regular character was read.
    Char(char),
    /// End of file was reached.
    Eof,
    /// The read operation timed out.
    Timeout,
    /// Ctrl+C was pressed.
    CtrlC,
    /// Ctrl+D was pressed.
    CtrlD,
    /// The current worker's signal pipe is readable.
    #[cfg(unix)]
    Signal,
    /// No input is available yet, but more may come (e.g., an empty in-memory pipe on
    /// wasm whose writer, another task, hasn't finished).
    WouldBlock,
}

impl InputReader {
    /// Creates a new input reader with optional timeout.
    fn new(
        input: brush_core::openfiles::OpenFile,
        timeout: Option<Duration>,
        term_mode: Option<brush_core::terminal::AutoModeGuard>,
        #[cfg(unix)] signal_fd: Option<std::os::fd::BorrowedFd<'static>>,
    ) -> Self {
        #[cfg(unix)]
        let should_poll = timeout.is_some() || signal_fd.is_some();
        #[cfg(not(unix))]
        let should_poll = timeout.is_some();
        Self {
            input: std::io::BufReader::with_capacity(
                1,
                PolledInput {
                    nonblocking: should_poll && brush_core::sys::poll::is_nonblocking(&input),
                    input,
                    // A deadline too far off to represent is no deadline at all.
                    deadline: timeout.and_then(|t| Instant::now().checked_add(t)),
                    unread: VecDeque::new(),
                    #[cfg(unix)]
                    signal_fd,
                    #[cfg(unix)]
                    signal_pending: false,
                },
            ),
            pending: VecDeque::new(),
            readiness: InputReadiness::default(),
            term_mode,
        }
    }

    /// Reads the next input event, interpreting terminal controls only on a terminal.
    fn read_event(&mut self) -> Result<InputEvent, brush_core::Error> {
        let ch = loop {
            if let Some(ch) = self.pending.pop_front() {
                break ch;
            }

            match self.input.read_char_raw() {
                Ok(Some(ch)) => break ch,
                Ok(None) => return Ok(InputEvent::Eof),
                Err(e) if e.as_io_error().kind() == std::io::ErrorKind::WouldBlock => {
                    // Retry an incomplete UTF-8 sequence verbatim once its tail arrives.
                    let input = self.input.get_mut();
                    input.unread.extend(e.as_bytes());
                    #[cfg(unix)]
                    if std::mem::take(&mut input.signal_pending) {
                        return Ok(InputEvent::Signal);
                    }
                    return Ok(InputEvent::WouldBlock);
                }
                Err(e) => {
                    // Hand back the bytes it consumed, one at a time; the byte that broke
                    // the sequence was left unconsumed, for the next call to re-read.
                    //
                    // TODO(utf-8): `line` is a `String`, so an invalid byte can't
                    // round-trip; bash preserves it verbatim, we re-encode it.
                    if e.as_bytes().is_empty() {
                        if e.as_io_error().kind() == std::io::ErrorKind::TimedOut {
                            return Ok(InputEvent::Timeout);
                        }
                        return Err(e.into_io_error().into());
                    }
                    self.pending
                        .extend(e.as_bytes().iter().copied().map(char::from));
                }
            }
        };

        Ok(match ch {
            CTRL_C if self.term_mode.is_some() => InputEvent::CtrlC,
            CTRL_D if self.term_mode.is_some() => InputEvent::CtrlD,
            _ => InputEvent::Char(ch),
        })
    }

    async fn wait_input(&mut self) -> Result<Option<InputEvent>, brush_core::Error> {
        let input = self.input.get_ref();
        let ready = self.readiness.wait(&input.input, input.deadline);
        #[cfg(unix)]
        let ready = if let Some(fd) = input.signal_fd {
            tokio::select! {
                biased;
                signal = brush_core::sys::signal::wait_for_trap(fd) => {
                    signal?;
                    return Ok(Some(InputEvent::Signal));
                }
                ready = ready => ready?,
            }
        } else {
            ready.await?
        };
        #[cfg(not(unix))]
        let ready = ready.await?;
        Ok((!ready).then_some(InputEvent::Timeout))
    }
}

/// Reads the input file one byte at a time, enforcing the deadline on every byte.
///
/// Wrapped in a 1-byte `BufReader`, which gives us both the pushback a byte that turns
/// out not to belong to the current UTF-8 sequence needs, and the guarantee that `read`
/// never consumes more of the descriptor than it asked for -- whatever runs next may
/// want the rest.
struct PolledInput {
    /// The input source.
    input: brush_core::openfiles::OpenFile,
    /// Optional deadline for timeout.
    deadline: Option<Instant>,
    nonblocking: bool,
    /// Bytes given back after a read that would have blocked, to read again first.
    unread: VecDeque<u8>,
    #[cfg(unix)]
    signal_fd: Option<std::os::fd::BorrowedFd<'static>>,
    #[cfg(unix)]
    signal_pending: bool,
}

impl Read for PolledInput {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if !self.unread.is_empty() {
            return self.unread.read(buf);
        }
        #[cfg(unix)]
        if let Some(signal_fd) = self.signal_fd {
            return self.read_with_signals(buf, signal_fd);
        }
        if let Some(deadline) = self.deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero()
                || (!self.nonblocking
                    && !brush_core::sys::poll::poll_for_input(&self.input, remaining)?)
            {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
        }
        self.input.read(buf)
    }
}

#[cfg(unix)]
impl PolledInput {
    fn read_with_signals(
        &mut self,
        buf: &mut [u8],
        signal_fd: std::os::fd::BorrowedFd<'_>,
    ) -> std::io::Result<usize> {
        use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};

        loop {
            if self
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
            {
                return Err(TimedOut.into());
            }
            let deadline = if self.nonblocking {
                Some(Instant::now())
            } else {
                self.deadline
            };
            let fd = self.input.try_borrow_as_fd().ok();
            match poll_for_input_or_signal(fd, signal_fd, deadline)? {
                InputPoll::Ready => (),
                InputPoll::Signal => {
                    // Interrupted would be swallowed by the UTF-8 decoder.
                    self.signal_pending = true;
                    return Err(WouldBlock.into());
                }
                InputPoll::TimedOut if self.nonblocking => return Err(WouldBlock.into()),
                InputPoll::TimedOut => return Err(TimedOut.into()),
            }
            match self.input.read(buf) {
                Err(e) if e.kind() == Interrupted => (),
                result => return result,
            }
        }
    }
}

/// Configuration for line reading behavior.
struct LineReaderConfig {
    /// Character that terminates input (None for -N mode).
    delimiter: Option<char>,
    /// Maximum characters to read (for -n or -N).
    char_limit: Option<usize>,
    /// Whether to process backslash escapes (false for -r mode).
    process_escapes: bool,
}

/// Reads a complete line of input using the given reader and configuration.
///
/// Returns a `ReadResult` indicating success, EOF, timeout, or interruption.
///
/// Note on character counting for `-n` limit:
/// Bash counts OUTPUT characters (after escape processing) toward the limit.
/// For example, with `-n 3` and input `a\bc` (4 bytes):
/// - Bash processes: 'a' (output 1), '\b' → 'b' (output 2), 'c' (output 3) → "abc"
/// - The backslash is consumed but doesn't count toward the limit
async fn read_line_with_reader(
    reader: &mut InputReader,
    config: &LineReaderConfig,
    #[cfg(unix)] mut context: Option<&mut ExecutionContext<'_, impl brush_core::ShellExtensions>>,
) -> Result<ReadResult, brush_core::Error> {
    let mut line = ReadLine::default();
    if config.char_limit == Some(0) {
        return Ok(ReadResult::Line(line));
    }

    // The limit counts characters, not the number of bytes in the string.
    let mut output_chars = 0usize;
    let mut pending_backslash = false;

    loop {
        let event = match reader.read_event()? {
            InputEvent::WouldBlock => match reader.wait_input().await? {
                Some(event) => event,
                None => continue,
            },
            event => event,
        };

        match event {
            InputEvent::Eof => {
                // Bash discards pending backslash on EOF.
                return Ok(ReadResult::Eof(line));
            }

            InputEvent::Timeout => {
                // Include pending backslash on timeout (different from EOF).
                if pending_backslash {
                    line.text.push(BACKSLASH);
                }
                return Ok(ReadResult::TimedOut(line));
            }

            InputEvent::CtrlC => {
                return Ok(ReadResult::Interrupted);
            }

            #[cfg(unix)]
            InputEvent::Signal => {
                let Some(context) = context.as_deref_mut() else {
                    unreachable!("only a process worker can receive a signal event");
                };
                let posix = context.shell.options().posix_mode;
                let (result, signal) = context
                    .shell
                    .dispatch_pending_signals_with_number(&context.params)
                    .await?;
                if let Some(result) = result {
                    return Ok(ReadResult::Unassigned(result));
                }
                if posix && let Some(signal) = signal {
                    // POSIX bash interrupts read without assigning the partially read value.
                    return Ok(ReadResult::Unassigned(brush_core::ExecutionResult::new(
                        128 + signal,
                    )));
                }
                reader.input.get_mut().signal_fd = context.shell.traps().process_signal_fd();
            }

            InputEvent::WouldBlock => unreachable!("handled before processing the input event"),

            InputEvent::CtrlD => {
                // At line start = EOF, mid-input = flush current input.
                // Bash discards pending backslash here too.
                return Ok(if line.text.is_empty() && !pending_backslash {
                    ReadResult::Eof(line)
                } else {
                    ReadResult::Line(line)
                });
            }

            InputEvent::Char(ch) => {
                if ch == NUL_DELIMITER && config.delimiter != Some(NUL_DELIMITER) {
                    // A discarded NUL still consumes a preceding escape.
                    pending_backslash = false;
                    continue;
                }
                // Handle backslash escape processing (when enabled).
                if config.process_escapes {
                    if pending_backslash {
                        pending_backslash = false;

                        if ch == DEFAULT_DELIMITER {
                            continue;
                        }
                        if ch != NUL_DELIMITER {
                            line.quoted.push(line.text.len());
                            line.text.push(ch);
                            output_chars += 1;
                            if config.char_limit == Some(output_chars) {
                                return Ok(ReadResult::Line(line));
                            }
                        }
                        continue;
                    }

                    if ch == BACKSLASH {
                        pending_backslash = true;
                        continue;
                    }
                }

                // Check for delimiter.
                if let Some(delim) = config.delimiter
                    && ch == delim
                {
                    return Ok(ReadResult::Line(line));
                }

                line.text.push(ch);
                output_chars += 1;
                if config.char_limit == Some(output_chars) {
                    return Ok(ReadResult::Line(line));
                }
            }
        }
    }
}

impl ReadCommand {
    /// Reads a line of input, optionally with a timeout.
    ///
    /// Handles backslash escape processing:
    /// - Without `-r`: backslash-newline is line continuation, other backslashes escape the next
    ///   char
    /// - With `-r`: backslash is treated as a literal character
    async fn read_line(
        &self,
        input_file: brush_core::openfiles::OpenFile,
        context: &mut ExecutionContext<'_, impl brush_core::ShellExtensions>,
        timeout: Option<Duration>,
    ) -> Result<ReadResult, brush_core::Error> {
        let term_mode = self.setup_terminal_settings(&input_file)?;

        // Display prompt on stderr, but only if input is from a terminal (per bash behavior).
        if let Some(prompt) = &self.prompt {
            if input_file.is_terminal() {
                let mut stderr_file = context.stderr();
                write!(stderr_file, "{prompt}")?;
                stderr_file.flush()?;
            }
        }

        // Determine delimiter based on options.
        let delimiter = if self.return_after_n_chars_no_delimiter.is_some() {
            None
        } else if let Some(delimiter_str) = &self.delimiter {
            if delimiter_str.is_empty() {
                Some(NUL_DELIMITER)
            } else {
                delimiter_str.chars().next()
            }
        } else {
            Some(DEFAULT_DELIMITER)
        };

        let char_limit = self
            .return_after_n_chars_no_delimiter
            .or(self.return_after_n_chars);

        // Create the input reader.
        let mut reader = InputReader::new(
            input_file,
            timeout,
            term_mode,
            #[cfg(unix)]
            context.shell.traps().process_signal_fd(),
        );

        // Configure and perform the read.
        let config = LineReaderConfig {
            delimiter,
            char_limit,
            process_escapes: !self.raw_mode,
        };

        read_line_with_reader(
            &mut reader,
            &config,
            #[cfg(unix)]
            Some(context),
        )
        .await
    }

    fn setup_terminal_settings(
        &self,
        file: &brush_core::openfiles::OpenFile,
    ) -> Result<Option<brush_core::terminal::AutoModeGuard>, brush_core::Error> {
        // The terminal settings stubs can create a guard for any file.
        if !file.is_terminal() {
            return Ok(None);
        }

        let mode = brush_core::terminal::AutoModeGuard::new(file.to_owned()).ok();
        if let Some(mode) = &mode {
            let config = brush_core::terminal::Settings::builder()
                .line_input(false)
                .interrupt_signals(false)
                .echo_input(!self.silent)
                .build();

            mode.apply_settings(&config)?;
        }

        Ok(mode)
    }
}

/// Parses a `-t` timeout given in seconds, returning `None` if it isn't a valid timeout.
///
/// TODO(read): Bash uses $TMOUT as a default timeout for `read` when -t is not specified.
fn parse_timeout(spec: &str) -> Option<Duration> {
    let secs: f64 = spec.parse().ok()?;

    // -0 is a zero timeout; other negatives, infinities and NaN are invalid.
    if !secs.is_finite() || secs < 0.0 {
        return None;
    }

    // A timeout too long to represent is as good as one that never expires.
    Some(Duration::try_from_secs_f64(secs).unwrap_or(Duration::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    // ==================== UTF-8 decoding tests ====================

    // Decoding is otherwise covered end-to-end by the compat suite; what can't be
    // expressed there is a partial sequence that never completes, since it needs a
    // writer held open while `read` gives up on it.
    //
    // `-t` needs `poll_for_input`, which only the unix backend implements; elsewhere it
    // reports `Unsupported`, so there's no timeout to observe.
    #[cfg(unix)]
    #[tokio::test]
    async fn test_read_times_out_mid_sequence_without_losing_the_partial_bytes() {
        let (rx, mut tx) = std::io::pipe().unwrap();
        tx.write_all(b"\xc3").unwrap();

        let mut reader = InputReader::new(rx.into(), Some(Duration::from_millis(100)), None, None);
        let config = LineReaderConfig {
            delimiter: Some(DEFAULT_DELIMITER),
            char_limit: None,
            process_escapes: false,
        };

        // Holding `tx` means the continuation byte never arrives, so the deadline has to
        // be enforced on it and not just on the byte that started the sequence.
        let result = read_line_with_reader(&mut reader, &config, None::<&mut ExecutionContext<'_>>)
            .await
            .unwrap();
        drop(tx);

        assert!(matches!(result, ReadResult::TimedOut(line) if line.text == "\u{c3}"));
    }

    // ==================== Input that isn't ready yet ====================

    #[tokio::test]
    async fn test_read_waits_for_input_that_isnt_ready_yet() {
        // Not ready before the line starts, mid-line, and mid-way through a two-byte
        // UTF-8 sequence.
        let file = crate::not_ready::NotReadyYet::file([
            None,
            Some(b"ab".as_slice()),
            None,
            Some(b"c\xc3".as_slice()),
            None,
            Some(b"\xa9d\nrest".as_slice()),
        ]);
        let mut reader = InputReader::new(
            file,
            None,
            None,
            #[cfg(unix)]
            None,
        );
        let config = LineReaderConfig {
            delimiter: Some(DEFAULT_DELIMITER),
            char_limit: None,
            process_escapes: false,
        };

        let result = read_line_with_reader(
            &mut reader,
            &config,
            #[cfg(unix)]
            None::<&mut ExecutionContext<'_>>,
        )
        .await
        .unwrap();
        assert!(matches!(result, ReadResult::Line(line) if line.text == "abc\u{e9}d"));
    }
}
