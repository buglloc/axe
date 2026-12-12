use brush_core::{ExecutionResult, builtins, error, history};
use std::io::Write;

/// Process command history list.
#[derive(winnow_args::Args)]
#[arg(disable_help_short, disable_version_flag, disable_help_subcommand)]
pub(crate) struct FcCommand {
    /// Editor to use (only relevant when not listing or substituting).
    #[arg(short = 'e', value_name = "ENAME", allow_hyphen_values)]
    editor: Option<String>,

    /// List commands instead of editing them.
    #[arg(short = 'l')]
    list: bool,

    /// Suppress line numbers when listing.
    #[arg(short = 'n', requires = "-l")]
    no_line_numbers: bool,

    /// Reverse the order of commands.
    #[arg(short = 'r')]
    reverse: bool,

    /// Re-execute command after substitution (old=new format).
    #[arg(short = 's')]
    substitute: bool,

    /// First command in range (number or string prefix).
    #[arg(positional, value_name = "FIRST", allow_negative_numbers)]
    first: Option<String>,

    /// Last command in range (number or string prefix).
    #[arg(positional, value_name = "LAST", allow_negative_numbers)]
    last: Option<String>,
}

brush_winnow_args_adapter::impl_parse_args!(FcCommand);

impl<SE: brush_core::ShellExtensions> builtins::Builtin<SE> for FcCommand {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: brush_core::ExecutionContext<'_, SE>,
    ) -> Result<ExecutionResult, Self::Error> {
        if self.substitute {
            return self.do_execute(context).await;
        }

        if self.list {
            return self.do_list(&context);
        }

        error::unimp("fc editor mode is not yet implemented")
    }
}

impl FcCommand {
    fn do_list(
        &self,
        context: &brush_core::ExecutionContext<'_, impl brush_core::ShellExtensions>,
    ) -> Result<ExecutionResult, brush_core::Error> {
        let Some(history) = context.shell.history() else {
            return Ok(ExecutionResult::success());
        };
        let selection = HistorySelection::new(history);
        if history.is_empty() {
            return Ok(ExecutionResult::success());
        }
        let (first_idx, last_idx, reverse) = self.resolve_range(&selection)?;
        let mut stdout = context.stdout();
        let write_entry = |idx| {
            if let Some((number, item)) = selection.listing_entry(idx) {
                if self.no_line_numbers {
                    writeln!(stdout, "\t {}", item.command_line)?;
                } else {
                    writeln!(stdout, "{number}\t {}", item.command_line)?;
                }
            }
            Ok::<_, std::io::Error>(())
        };
        let mut indices = first_idx..=last_idx;
        if reverse {
            indices.rev().try_for_each(write_entry)?;
        } else {
            indices.try_for_each(write_entry)?;
        }

        Ok(ExecutionResult::success())
    }

    async fn do_execute(
        &self,
        context: brush_core::ExecutionContext<'_, impl brush_core::ShellExtensions>,
    ) -> Result<ExecutionResult, brush_core::Error> {
        let history = context
            .shell
            .history()
            .ok_or(error::ErrorKind::HistoryItemNotFound)?;
        let selection = HistorySelection::new(history);
        let count = selection.count();
        if count == 0 {
            return Err(error::ErrorKind::HistoryItemNotFound.into());
        }

        // Parse the first argument for pattern=replacement
        let (pattern, replacement) = self
            .first
            .as_ref()
            .and_then(|s| s.split_once('='))
            .map_or((None, None), |(p, r)| (Some(p), Some(r)));

        // Determine which command to re-execute
        let cmd_spec = if pattern.is_some() {
            // If we have a pattern, the command spec is in 'last' if present
            self.last.as_deref()
        } else {
            // Otherwise, it's in 'first'
            self.first.as_deref()
        };

        let idx = match cmd_spec {
            Some(spec) => Self::resolve_position(&selection, spec)?,
            None => count - 1,
        };
        let (_, item) = selection
            .entry(idx)
            .ok_or(error::ErrorKind::HistoryItemNotFound)?;

        // Apply substitution if present
        let final_cmd = if let (Some(pat), Some(rep)) = (pattern, replacement) {
            item.command_line.replace(pat, rep)
        } else {
            item.command_line.clone()
        };

        // Echo the command to stderr.
        writeln!(context.stderr(), "{final_cmd}")?;

        context.shell.record_history_replay(&final_cmd)?;

        let source_info = brush_core::SourceInfo::from("(history)");

        // Execute the command
        context
            .shell
            .run_string(final_cmd, &source_info, &context.params)
            .await
    }

    fn resolve_range(
        &self,
        selection: &HistorySelection<'_>,
    ) -> Result<(usize, usize, bool), brush_core::Error> {
        let count = selection.count();
        let max_idx = count.saturating_sub(1);
        let listing_end = selection.current_input.map_or(max_idx, |_| count);
        let resolve = |spec: &String| {
            Self::resolve_position(selection, spec).map(|idx| idx.min(listing_end))
        };

        // Resolve first index
        let first_idx = self
            .first
            .as_ref()
            .map(resolve)
            .transpose()?
            .unwrap_or_else(|| {
                if self.list {
                    count.saturating_sub(16) // Default for listing: -16
                } else {
                    max_idx // Default for editing: previous command
                }
            });

        // Resolve last index (default depends on mode and first_idx). Only -0
        // is past max_idx, and by default it is listed alone.
        let default_last = if self.list {
            max_idx.max(first_idx)
        } else {
            first_idx
        };
        let last_idx = self
            .last
            .as_ref()
            .map(resolve)
            .transpose()?
            .unwrap_or(default_last);

        // If first > last, swap them and indicate reversal
        let (first_idx, last_idx, force_reverse) = if first_idx > last_idx {
            (last_idx, first_idx, true)
        } else {
            (first_idx, last_idx, false)
        };

        Ok((first_idx, last_idx, force_reverse || self.reverse))
    }

    /// Resolves a position specifier (number or string prefix) to a history index.
    /// NOTE: The returned index may still be out of range if the history is empty.
    ///
    /// # Arguments
    ///
    /// * `selection` - The entries eligible for selection.
    /// * `spec` - The position specifier (number or string prefix).
    fn resolve_position(
        selection: &HistorySelection<'_>,
        spec: &str,
    ) -> Result<usize, brush_core::Error> {
        let count = selection.count();
        // A leading plus is part of a history prefix, not a numeric sign.
        if spec.starts_with('+') {
            return Self::find_command_by_prefix(selection, spec);
        }

        // Try to parse it as a number. If it's not parseable, then we need to assume
        // it's a string prefix we need to search for.
        let num = match spec.parse::<i64>() {
            Ok(num) => num,
            // A number too large for i64 is still a number, and past either end anyway.
            Err(e) if *e.kind() == std::num::IntErrorKind::PosOverflow => i64::MAX,
            Err(e) if *e.kind() == std::num::IntErrorKind::NegOverflow => i64::MIN,
            // Not a number, treat as string prefix
            Err(_) => return Self::find_command_by_prefix(selection, spec),
        };

        #[expect(clippy::cast_sign_loss)]
        #[expect(clippy::cast_possible_truncation)]
        let result = match num.cmp(&0) {
            // -0 is the current command: the fc command itself.
            std::cmp::Ordering::Equal if spec.starts_with('-') => count,
            std::cmp::Ordering::Equal => count.saturating_sub(1),
            std::cmp::Ordering::Greater => {
                // Positive references use the same event numbers as `history`.
                selection.position_of_event((num - 1) as usize).unwrap_or(0)
            }
            std::cmp::Ordering::Less => {
                // Negative: offset from end (relative to effective count)
                let offset = usize::try_from(num.unsigned_abs()).unwrap_or(usize::MAX);
                count.saturating_sub(offset)
            }
        };

        Ok(result)
    }

    /// Finds the most recent command starting with the given prefix. Returns
    /// the index of the command in the history. Returns an error if no such
    /// command can be found in the history.
    ///
    /// # Arguments
    ///
    /// * `selection` - The entries eligible for selection.
    /// * `prefix` - The command prefix to search for.
    fn find_command_by_prefix(
        selection: &HistorySelection<'_>,
        prefix: &str,
    ) -> Result<usize, brush_core::Error> {
        for idx in (0..selection.count()).rev() {
            if let Some((_, item)) = selection.entry(idx) {
                if item.command_line.starts_with(prefix) {
                    return Ok(idx);
                }
            }
        }

        Err(brush_core::Error::from(
            error::ErrorKind::HistoryItemNotFound,
        ))
    }
}

struct HistorySelection<'a> {
    history: &'a history::History,
    current_input: Option<usize>,
}

impl<'a> HistorySelection<'a> {
    fn new(history: &'a history::History) -> Self {
        Self {
            history,
            current_input: history.current_input_position(),
        }
    }

    fn count(&self) -> usize {
        self.history.count() - usize::from(self.current_input.is_some())
    }

    fn entry(&self, idx: usize) -> Option<(usize, &'a history::Item)> {
        let index = idx + usize::from(self.current_input.is_some_and(|input| idx >= input));
        self.history.get(index).map(|item| (index + 1, item))
    }

    fn listing_entry(&self, idx: usize) -> Option<(usize, &'a history::Item)> {
        if idx == self.count() {
            let index = self.current_input?;
            self.history.get(index).map(|item| (index + 1, item))
        } else {
            self.entry(idx)
        }
    }

    fn position_of_event(&self, idx: usize) -> Option<usize> {
        if idx >= self.history.count() || self.current_input == Some(idx) {
            return None;
        }
        Some(idx - usize::from(self.current_input.is_some_and(|input| idx > input)))
    }
}
