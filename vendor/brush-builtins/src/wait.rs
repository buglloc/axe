use std::{collections::HashSet, io::Write};

use brush_core::{
    ErrorKind, ExecutionExitCode, ExecutionResult, builtins,
    env::{self, EnvironmentLookup, EnvironmentScope},
    error, jobs,
    variables::ShellValueLiteral,
};

/// Wait for jobs to terminate.
#[derive(winnow_args::Args)]
#[arg(disable_help_short, disable_version_flag, disable_help_subcommand)]
pub(crate) struct WaitCommand {
    /// Wait for specified job to terminate (instead of change status).
    #[arg(short = 'f')]
    wait_for_terminate: bool,

    /// Wait for one of the specified jobs, or any job if none are specified.
    #[arg(short = 'n')]
    wait_for_first_or_next: bool,

    /// Store the completed job's PID or shell job specification in this variable.
    #[arg(short = 'p', value_name = "VAR_NAME")]
    variable_to_receive_id: Option<String>,

    /// Process IDs or job specs to wait for.
    #[arg(positional)]
    ids: Vec<String>,
}

brush_winnow_args_adapter::impl_parse_args!(WaitCommand);

impl<SE: brush_core::ShellExtensions> builtins::Builtin<SE> for WaitCommand {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: brush_core::ExecutionContext<'_, SE>,
    ) -> Result<ExecutionResult, Self::Error> {
        if self.wait_for_terminate {
            return error::unimp("wait -f");
        }
        if let Some(name) = self.variable_to_receive_id.as_deref() {
            if !env::valid_variable_name(name) {
                writeln!(
                    context.stderr(),
                    "{}: `{name}': not a valid identifier",
                    context.command_name
                )?;
                return Ok(ExecutionResult::general_error());
            }
            if let Err(error) = context.shell.env_mut().unset(name) {
                if matches!(error.kind(), ErrorKind::ReadonlyVariable) {
                    writeln!(
                        context.stderr(),
                        "{}: {name}: cannot unset: readonly variable",
                        context.command_name
                    )?;
                    return Ok(ExecutionResult::general_error());
                }
                return Err(error);
            }
        }

        #[cfg(unix)]
        if let Some(fd) = context.shell.traps().process_signal_fd() {
            return tokio::select! {
                biased;
                signal = brush_core::sys::signal::wait_for_trap(fd) => {
                    Ok(ExecutionResult::new(128 + signal?))
                }
                result = self.wait(context) => result,
            };
        }
        self.wait(context).await
    }
}

impl WaitCommand {
    async fn wait(
        &self,
        mut context: brush_core::ExecutionContext<'_, impl brush_core::ShellExtensions>,
    ) -> Result<ExecutionResult, brush_core::Error> {
        if self.wait_for_first_or_next {
            let ids = if self.ids.is_empty() {
                None
            } else {
                let mut ids = HashSet::with_capacity(self.ids.len());
                for operand in &self.ids {
                    if let Ok(id) = resolve_operand(&mut context, operand)? {
                        ids.insert(id);
                    }
                }
                Some(ids)
            };
            return match context.shell.jobs_mut().wait_next(ids.as_ref()).await? {
                Some((reference, result)) => self.report(&mut context, reference, result),
                None => Ok(ExecutionExitCode::NotFound.into()),
            };
        }

        if self.ids.is_empty() {
            let jobs = context.shell.jobs_mut().wait_all().await?;

            if context.shell.options().enable_job_control {
                for job in jobs {
                    writeln!(context.stdout(), "{job}")?;
                }
            }
            return Ok(ExecutionResult::success());
        }

        let mut completed = None;
        let mut missing_status = ExecutionExitCode::NotFound;
        for operand in &self.ids {
            match resolve_operand(&mut context, operand)? {
                Ok(id) => {
                    if let Some(waited) = context.shell.jobs_mut().wait_job(id).await? {
                        completed = Some(waited);
                    }
                }
                Err(status) => missing_status = status,
            }
        }

        match completed {
            Some((reference, result)) => self.report(&mut context, reference, result),
            None => Ok(missing_status.into()),
        }
    }
}

impl WaitCommand {
    fn report(
        &self,
        context: &mut brush_core::ExecutionContext<'_, impl brush_core::ShellExtensions>,
        reference: jobs::JobReference,
        result: ExecutionResult,
    ) -> Result<ExecutionResult, brush_core::Error> {
        if let Some(name) = self.variable_to_receive_id.as_deref() {
            context.shell.env_mut().update_or_add(
                name,
                ShellValueLiteral::Scalar(reference.to_string()),
                |_| Ok(()),
                EnvironmentLookup::Anywhere,
                EnvironmentScope::Global,
            )?;
        }

        // A background job's control flow belongs to that job, not to the waiter.
        Ok(result.exit_code.into())
    }
}

fn resolve_operand(
    context: &mut brush_core::ExecutionContext<'_, impl brush_core::ShellExtensions>,
    operand: &str,
) -> Result<Result<usize, ExecutionExitCode>, brush_core::Error> {
    let jobs = context.shell.jobs_mut();
    let (job, reason, status) = if operand.starts_with('%') {
        (
            jobs.resolve_job_spec(operand),
            "no such job",
            ExecutionExitCode::NotFound,
        )
    } else if let Ok(pid) = operand.parse::<i32>() {
        (
            jobs.resolve_process_id(pid),
            "not a child of this shell",
            ExecutionExitCode::NotFound,
        )
    } else {
        (
            None,
            "not a pid or valid job spec",
            ExecutionExitCode::GeneralError,
        )
    };
    if let Some(job) = job
        && !matches!(job.state, jobs::JobState::Done)
    {
        Ok(Ok(job.id))
    } else {
        writeln!(
            context.stderr(),
            "{}: {operand}: {reason}",
            context.command_name
        )?;
        Ok(Err(status))
    }
}
