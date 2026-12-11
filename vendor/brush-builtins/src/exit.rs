use brush_core::{ExecutionControlFlow, ExecutionResult, builtins};
use std::io::Write as _;

/// Exit the shell.
#[derive(winnow_args::Args)]
#[arg(disable_help_short, disable_version_flag, disable_help_subcommand)]
pub(crate) struct ExitCommand {
    /// The exit code to return.
    #[arg(positional, allow_negative_numbers)]
    code: Option<i64>,
}

brush_winnow_args_adapter::impl_parse_args!(ExitCommand);

impl<SE: brush_core::ShellExtensions> builtins::Builtin<SE> for ExitCommand {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: brush_core::ExecutionContext<'_, SE>,
    ) -> Result<brush_core::ExecutionResult, Self::Error> {
        Ok(exit_result(self.code, context.shell.last_exit_status()))
    }
}

/// Exit a login shell.
#[derive(winnow_args::Args)]
#[arg(disable_help_short, disable_version_flag, disable_help_subcommand)]
pub(crate) struct LogoutCommand {
    /// The exit code to return.
    #[arg(positional, allow_negative_numbers)]
    code: Option<i64>,
}

brush_winnow_args_adapter::impl_parse_args!(LogoutCommand);

impl<SE: brush_core::ShellExtensions> builtins::Builtin<SE> for LogoutCommand {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: brush_core::ExecutionContext<'_, SE>,
    ) -> Result<ExecutionResult, Self::Error> {
        if !context.shell.options().login_shell || context.shell.is_subshell() {
            writeln!(context.stderr(), "logout: not login shell: use `exit'")?;
            return Ok(ExecutionResult::general_error());
        }
        Ok(exit_result(self.code, context.shell.last_exit_status()))
    }
}

fn exit_result(code: Option<i64>, previous_status: u8) -> ExecutionResult {
    ExecutionResult {
        exit_code: code.map_or(previous_status, |n| n.to_le_bytes()[0]).into(),
        next_control_flow: ExecutionControlFlow::ExitShell,
    }
}
