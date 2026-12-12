//! State transfer to a re-executed background shell.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::ops::ControlFlow;
use std::time::SystemTime;

use brush_parser::ast::{self, AndOrList};
use serde::{Deserialize, Serialize};

use crate::interp::{Execute as _, setup_redirect};
use crate::traps::{TrapHandlerConfig, TrapSignal};
use crate::{ExecutionParameters, ProcessGroupPolicy, callstack, completion, history};

use super::{
    RuntimeOptions, Shell, ShellEnvironment, builtins, error, extensions, functions, pathcache,
};

// Only shell data crosses exec. The worker's initialized shell supplies its runtime
// extensions, builtin function pointers and the descriptor table installed by the host.
#[derive(Serialize, Deserialize)]
struct Packet<A, B, S> {
    command: A,
    builtins: B,
    shell: S,
}

struct BuiltinStates<'a, SE: extensions::ShellExtensions>(&'a builtins::Registry<SE>);

impl<SE: extensions::ShellExtensions> Serialize for BuiltinStates<'_, SE> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.enabled_states())
    }
}

#[derive(Serialize, Deserialize)]
struct ShellData<'a> {
    traps: Cow<'a, TrapHandlerConfig>,
    working_dir: Cow<'a, OsStr>,
    env: Cow<'a, ShellEnvironment>,
    funcs: Cow<'a, functions::FunctionEnv>,
    options: Cow<'a, RuntimeOptions>,
    aliases: Cow<'a, HashMap<String, String>>,
    last_exit_status: u8,
    last_exit_status_change_count: usize,
    last_pipeline_statuses: Cow<'a, [u8]>,
    shell_pid: u32,
    last_background_pid: Option<i32>,
    last_background_job_id: Option<usize>,
    depth: usize,
    command_number: usize,
    name: Option<Cow<'a, str>>,
    args: Cow<'a, [String]>,
    version: Option<Cow<'a, str>>,
    product_display_str: Option<Cow<'a, str>>,
    call_stack: Cow<'a, callstack::CallStack>,
    directory_stack: Vec<Cow<'a, OsStr>>,
    completion: Cow<'a, completion::State>,
    #[serde(with = "pathcache::worker_serde")]
    program_location_cache: Cow<'a, pathcache::PathCache>,
    last_stopwatch_time: SystemTime,
    last_stopwatch_offset: u32,
    history: Option<Cow<'a, history::History>>,
    getopts: Option<builtins::GetOptsState>,
}

impl<'a> ShellData<'a> {
    fn capture(shell: &'a Shell<impl extensions::ShellExtensions>) -> Self {
        Self {
            traps: Cow::Borrowed(&shell.traps),
            working_dir: Cow::Borrowed(shell.working_dir.as_os_str()),
            env: Cow::Borrowed(&shell.env),
            funcs: Cow::Borrowed(&shell.funcs),
            options: Cow::Borrowed(&shell.options),
            aliases: Cow::Borrowed(&shell.aliases),
            last_exit_status: shell.last_exit_status,
            last_exit_status_change_count: shell.last_exit_status_change_count,
            last_pipeline_statuses: Cow::Borrowed(&shell.last_pipeline_statuses),
            shell_pid: shell.shell_pid(),
            last_background_pid: shell.jobs.last_background_pid(),
            last_background_job_id: shell.jobs.last_background_job_id(),
            depth: shell.depth,
            command_number: shell.command_number,
            name: shell.name.as_deref().map(Cow::Borrowed),
            args: Cow::Borrowed(&shell.args),
            version: shell.version.as_deref().map(Cow::Borrowed),
            product_display_str: shell.product_display_str.as_deref().map(Cow::Borrowed),
            call_stack: Cow::Borrowed(&shell.call_stack),
            directory_stack: shell
                .directory_stack
                .iter()
                .map(|path| Cow::Borrowed(path.as_os_str()))
                .collect(),
            completion: Cow::Borrowed(&shell.completion),
            program_location_cache: Cow::Borrowed(&shell.program_location_cache),
            last_stopwatch_time: shell.last_stopwatch_time,
            last_stopwatch_offset: shell.last_stopwatch_offset,
            history: shell.history.as_ref().map(Cow::Borrowed),
            getopts: shell
                .builtin_states
                .get::<builtins::GetOptsState>()
                .copied(),
        }
    }

    fn restore(
        self,
        shell: &mut Shell<impl extensions::ShellExtensions>,
    ) -> Result<(), error::Error> {
        let mut env = self.env.into_owned();
        env.restore_dynamic_values(&shell.env)?;

        let mut traps = self.traps.into_owned();
        let reset: Vec<_> = traps
            .iter_handlers()
            .filter_map(|(signal, handler)| match signal {
                TrapSignal::Exit => Some(signal),
                TrapSignal::Signal(_) if !handler.command.is_empty() => Some(signal),
                _ => None,
            })
            .collect();
        for signal in reset {
            traps.remove_handlers(signal)?;
        }

        shell.traps = traps;
        shell.working_dir = self.working_dir.into_owned().into();
        shell.env = env;
        shell.funcs = self.funcs.into_owned();
        shell.options = self.options.into_owned();
        shell.aliases = self.aliases.into_owned();
        shell.last_exit_status = self.last_exit_status;
        shell.last_exit_status_change_count = self.last_exit_status_change_count;
        shell.last_pipeline_statuses = self.last_pipeline_statuses.into_owned();
        shell.inherited_shell_pid = Some(self.shell_pid);
        shell
            .jobs
            .restore_background_cursor(self.last_background_pid, self.last_background_job_id);
        shell.depth = self.depth;
        shell.command_number = self.command_number;
        shell.name = self.name.map(Cow::into_owned);
        shell.args = self.args.into_owned();
        shell.version = self.version.map(Cow::into_owned);
        shell.product_display_str = self.product_display_str.map(Cow::into_owned);
        shell.call_stack = self.call_stack.into_owned();
        shell.directory_stack = self
            .directory_stack
            .into_iter()
            .map(|path| path.into_owned().into())
            .collect();
        shell.completion = self.completion.into_owned();
        shell.program_location_cache = self.program_location_cache.into_owned();
        shell.last_stopwatch_time = self.last_stopwatch_time;
        shell.last_stopwatch_offset = self.last_stopwatch_offset;
        shell.history = self.history.map(Cow::into_owned);
        if let Some(getopts) = self.getopts {
            shell.builtin_states.set(getopts);
        }
        Ok(())
    }
}

impl<SE: extensions::ShellExtensions> Shell<SE> {
    pub(crate) fn clone_for_background_worker(&self) -> Self {
        let mut child = self.clone();
        child.jobs.restore_background_cursor(
            self.jobs.last_background_pid(),
            self.jobs.last_background_job_id(),
        );
        child
    }

    pub(crate) fn write_background_state(
        &self,
        command: &AndOrList,
        writer: impl Write,
    ) -> io::Result<()> {
        let packet = Packet {
            command,
            builtins: BuiltinStates(&self.builtins),
            shell: ShellData::capture(self),
        };
        ciborium::into_writer(&packet, writer).map_err(|error| match error {
            ciborium::ser::Error::Io(error) => error,
            error => io::Error::new(io::ErrorKind::InvalidData, error),
        })
    }

    /// Restores a private background worker payload and runs its parsed command.
    ///
    /// Call only in the re-executed worker, with its normal builtins, well-known
    /// variables, and inherited descriptor table initialized and startup files skipped.
    /// The reader starts with the transport's `errexit` byte, after the descriptor header.
    pub async fn run_background_state(
        &mut self,
        mut reader: impl Read,
    ) -> Result<u8, error::Error> {
        let mut flags = [0];
        reader.read_exact(&mut flags)?;
        let suppress_errexit = match flags[0] {
            0 => false,
            1 => true,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid worker execution flags",
                )
                .into());
            }
        };
        let Packet {
            mut command,
            builtins,
            shell,
        }: Packet<AndOrList, HashMap<String, bool>, ShellData<'static>> =
            ciborium::from_reader(reader).map_err(|error| match error {
                ciborium::de::Error::Io(error) => error,
                error => io::Error::new(io::ErrorKind::InvalidData, error),
            })?;
        shell.restore(self)?;
        self.builtins.restore_enabled_states(&builtins);
        self.traps.enable_process_signals()?;

        let mut params = ExecutionParameters::default();
        params.background = true;
        params.process_group_policy = ProcessGroupPolicy::SameProcessGroup;
        params.suppress_errexit = suppress_errexit;

        let result = async {
            if !self.options.do_not_execute_commands
                && let Some(redirects) = reuse_worker_for_outer_subshell(&mut command)
            {
                self.set_current_cmd(&command);
                for redirect in &redirects.0 {
                    if let ControlFlow::Break(result) =
                        setup_redirect(self, &mut params, redirect).await?
                    {
                        return Ok(result);
                    }
                }
            }
            let mut command_params = params.clone();
            command_params.prepare_worker_command(&command);
            command.execute(self, &command_params).await
        }
        .await;
        let result = self.end_subshell(result, || params.try_stderr(self));
        let status = result.exit_code.into();
        self.set_last_exit_status(status);
        let result = self.invoke_trap_handler(TrapSignal::Exit, &params).await?;
        if result.is_exit() {
            let trap_status = result.exit_code.into();
            self.set_last_exit_status(trap_status);
            return Ok(trap_status);
        }
        Ok(status)
    }
}

// A standalone `( ... ) &` already runs in this subshell. Running it as an
// in-process subshell would add a depth level and leave traps in the clone.
fn reuse_worker_for_outer_subshell(command: &mut AndOrList) -> Option<ast::RedirectList> {
    if command.additional.is_empty()
        && let [ast::Command::Compound(compound, redirects)] = &mut command.first.seq[..]
        && let ast::CompoundCommand::Subshell(subshell) = compound
    {
        let list = std::mem::replace(&mut subshell.list, ast::CompoundList(Vec::new()));
        let loc = subshell.loc.clone();
        *compound = ast::CompoundCommand::BraceGroup(ast::BraceGroupCommand { list, loc });
        return redirects.take();
    }
    None
}
