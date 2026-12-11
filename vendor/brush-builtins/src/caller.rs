use brush_core::{ExecutionResult, builtins, callstack};
use std::io::Write;

/// Return the context of the current subroutine call.
#[derive(winnow_args::Args)]
#[arg(disable_help_short, disable_version_flag, disable_help_subcommand)]
pub(crate) struct CallerCommand {
    /// The number of call frames to go back.
    // Signed as in bash: a number too large for i64 is invalid, not just a missing frame.
    #[arg(positional)]
    expr: Option<i64>,
}

brush_winnow_args_adapter::impl_parse_args!(CallerCommand);

impl<SE: brush_core::ShellExtensions> builtins::Builtin<SE> for CallerCommand {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: brush_core::ExecutionContext<'_, SE>,
    ) -> Result<ExecutionResult, Self::Error> {
        let stack = context.shell.call_stack();

        let Ok(depth) = usize::try_from(self.expr.unwrap_or(0)) else {
            return Ok(ExecutionResult::general_error());
        };
        let mut frames = stack.iter().filter(|frame| {
            !matches!(
                frame.frame_type,
                callstack::FrameType::Eval | callstack::FrameType::TrapHandler(_)
            )
        });
        let Some(callee) = frames.nth(depth) else {
            return Ok(ExecutionResult::general_error());
        };
        if !callee.frame_type.is_function() && !callee.frame_type.is_script() {
            return Ok(ExecutionResult::general_error());
        }

        let parent = frames.next();
        let line = parent.and_then(|frame| frame.current_line()).unwrap_or(0);
        let named =
            parent.filter(|frame| frame.frame_type.is_function() || frame.frame_type.is_script());
        if self.expr.is_some() {
            let Some(frame) = named else {
                return Ok(ExecutionResult::general_error());
            };
            let function = match &frame.frame_type {
                callstack::FrameType::Function(call) => call.function_name.as_str(),
                callstack::FrameType::Script(call) => match call.call_type {
                    callstack::ScriptCallType::Run => "main",
                    callstack::ScriptCallType::Source => "source",
                },
                _ => unreachable!(),
            };
            writeln!(
                context.stdout(),
                "{line} {function} {}",
                frame.source_info.source
            )?;
        } else {
            let file = named.map_or("NULL", |frame| frame.source_info.source.as_str());
            writeln!(context.stdout(), "{line} {file}")?;
        }

        Ok(ExecutionResult::success())
    }
}
