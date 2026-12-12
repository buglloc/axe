use std::io::Write;

use brush_core::{ExecutionResult, builtins};

#[derive(Debug, thiserror::Error)]
pub(crate) enum DirError {
    /// Directory stack is empty.
    #[error("directory stack is empty")]
    DirStackEmpty,

    /// There is no other directory to exchange with the current one.
    #[error("no other directory")]
    NoOtherDirectory,

    #[error("{0}: directory stack index out of range")]
    IndexOutOfRange(String),

    #[error("{0}: invalid directory stack index")]
    InvalidIndex(String),

    /// A shell error occurred.
    #[error(transparent)]
    ShellError(#[from] brush_core::Error),
}

impl From<&DirError> for brush_core::ExecutionExitCode {
    fn from(value: &DirError) -> Self {
        match value {
            DirError::DirStackEmpty | DirError::NoOtherDirectory | DirError::IndexOutOfRange(_) => {
                Self::GeneralError
            }
            DirError::InvalidIndex(_) => Self::InvalidUsage,
            DirError::ShellError(e) => e.into(),
        }
    }
}

impl brush_core::BuiltinError for DirError {}

impl From<std::io::Error> for DirError {
    fn from(error: std::io::Error) -> Self {
        Self::ShellError(error.into())
    }
}

pub(crate) struct StackIndex {
    from_right: bool,
    offset: usize,
}

impl StackIndex {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix(['+', '-'])?;
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }

        Some(Self {
            from_right: text.starts_with('-'),
            offset: digits.parse().unwrap_or(usize::MAX),
        })
    }

    // The displayed stack starts with PWD, followed by saved directories in reverse order.
    pub(crate) fn display_index(&self, saved_count: usize, text: &str) -> Result<usize, DirError> {
        if self.offset > saved_count {
            if saved_count == 0 {
                return Err(DirError::DirStackEmpty);
            }
            return Err(DirError::IndexOutOfRange(text.into()));
        }
        Ok(if self.from_right {
            saved_count - self.offset
        } else {
            self.offset
        })
    }
}

/// Manage the current directory stack.
#[derive(Default, winnow_args::Args)]
#[arg(disable_help_short, disable_version_flag, disable_help_subcommand)]
pub(crate) struct DirsCommand {
    /// Clear the directory stack.
    #[arg(short = 'c')]
    clear: bool,

    /// Don't tilde-shorten paths.
    #[arg(short = 'l')]
    tilde_long: bool,

    /// Print one directory per line instead of all on one line.
    #[arg(short = 'p')]
    print_one_per_line: bool,

    /// Print one directory per line with its index.
    #[arg(short = 'v')]
    print_one_per_line_with_index: bool,

    /// Show one entry: `+N` from the left, `-N` from the right. The last index wins.
    #[arg(positional, allow_negative_numbers, value_name = "+N|-N")]
    indices: Vec<String>,

    /// Ignore arguments after `--`.
    #[arg(positional, double_dash = "required", value_name = "ARG", hide)]
    _ignored: Vec<String>,
}

brush_winnow_args_adapter::impl_parse_args!(DirsCommand);

impl<SE: brush_core::ShellExtensions> builtins::Builtin<SE> for DirsCommand {
    type Error = DirError;

    async fn execute(
        self,
        context: brush_core::ExecutionContext<'_, SE>,
    ) -> Result<ExecutionResult, Self::Error> {
        let mut selected = None;
        for text in &self.indices {
            let index =
                StackIndex::parse(text).ok_or_else(|| DirError::InvalidIndex(text.clone()))?;
            selected = Some((index, text));
        }

        if self.clear {
            context.shell.directory_stack_mut().clear();
            return Ok(ExecutionResult::success());
        }

        let stack = context.shell.directory_stack();
        let one_per_line = self.print_one_per_line || self.print_one_per_line_with_index;
        let dirs = std::iter::once(context.shell.working_dir())
            .chain(stack.iter().rev().map(|dir| dir.as_path()));
        let selection = selected
            .map(|(index, text)| index.display_index(stack.len(), text))
            .transpose()?;
        let mut stdout = context.stdout();
        for (i, dir) in dirs.enumerate() {
            if selection.is_some_and(|selected| selected != i) {
                continue;
            }
            if i > 0 && !one_per_line && selection.is_none() {
                write!(stdout, " ")?;
            }
            if self.print_one_per_line_with_index {
                write!(stdout, "{i:2}  ")?;
            }

            let path = dir.to_string_lossy();
            if self.tilde_long {
                write!(stdout, "{path}")?;
            } else {
                write!(stdout, "{}", context.shell.tilde_shorten(path.into_owned()))?;
            }

            if one_per_line || selection.is_some() || i == stack.len() {
                writeln!(stdout)?;
            }
        }
        Ok(ExecutionResult::success())
    }
}
