use std::io::Write;

use brush_core::{ExecutionResult, builtins};

/// Remove background jobs from the shell's job table.
#[derive(winnow_args::Args)]
#[arg(disable_help_short, disable_version_flag, disable_help_subcommand)]
pub(crate) struct DisownCommand {
    /// Remove all jobs if no job or PID was specified.
    #[arg(short = 'a')]
    all: bool,

    /// Keep each job in the table but do not send it SIGHUP on shell exit.
    #[arg(short = 'h')]
    mark_only: bool,

    /// Only remove running jobs if no job or PID was specified.
    #[arg(short = 'r')]
    running_only: bool,

    /// Job specifications or process IDs to remove. Defaults to the current job.
    #[arg(positional)]
    operands: Vec<String>,
}

brush_winnow_args_adapter::impl_parse_args!(DisownCommand);

impl<SE: brush_core::ShellExtensions> builtins::Builtin<SE> for DisownCommand {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: brush_core::ExecutionContext<'_, SE>,
    ) -> Result<ExecutionResult, Self::Error> {
        if self.operands.is_empty() && (self.all || self.running_only) {
            context
                .shell
                .jobs_mut()
                .disown_jobs(self.running_only, self.mark_only);
            return Ok(ExecutionResult::success());
        }

        let mut result = ExecutionResult::success();
        let operands = self
            .operands
            .iter()
            .map(|operand| Some(operand.as_str()))
            .chain(self.operands.is_empty().then_some(None));
        for operand in operands {
            if !context.shell.jobs_mut().disown_job(operand, self.mark_only) {
                writeln!(
                    context.stderr(),
                    "{}: {}: no such job",
                    context.command_name,
                    operand.unwrap_or("current")
                )?;
                result = ExecutionResult::general_error();
            }
        }
        Ok(result)
    }
}
