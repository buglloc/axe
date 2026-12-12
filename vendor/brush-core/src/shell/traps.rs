//! Trap handling for the shell.

use crate::{ExecutionParameters, ExecutionResult, ProcessGroupPolicy, error, traps::TrapSignal};

impl<SE: crate::extensions::ShellExtensions> crate::Shell<SE> {
    /// Runs coalesced worker signal actions outside the signal handler, in this
    /// shell's execution context. Blocking builtins use the same checkpoint.
    #[cfg(unix)]
    pub async fn dispatch_pending_signals(
        &mut self,
        params: &ExecutionParameters,
    ) -> Result<Option<ExecutionResult>, error::Error> {
        Ok(self.dispatch_pending_signals_with_number(params).await?.0)
    }

    /// Also returns the signal number from the same observation as the action:
    /// POSIX `read` reports 128 + that number even if the trap returned normally.
    #[cfg(unix)]
    pub async fn dispatch_pending_signals_with_number(
        &mut self,
        params: &ExecutionParameters,
    ) -> Result<(Option<ExecutionResult>, Option<u8>), error::Error> {
        if self.traps.process_signal_fd().is_none() {
            return Ok((None, None));
        }
        let mut pending = crate::sys::signal::take_pending();
        let mut first = None;
        loop {
            pending |= std::mem::take(&mut self.traps.deferred);
            let mut deferred = 0;
            while pending != 0 {
                let number = pending.trailing_zeros() as u8;
                let bit = 1u64 << number;
                pending &= !bit;
                let signal = TrapSignal::try_from(i32::from(number))?;
                if self.call_stack().is_trap_signal_active(signal) {
                    deferred |= bit;
                    continue;
                }
                first.get_or_insert(number);
                let result = self.invoke_trap_handler(signal, params).await?;
                if !result.is_normal_flow() {
                    self.traps.deferred |= deferred | pending;
                    return Ok((Some(result), first));
                }
            }
            // A nested checkpoint may have deferred another delivery of the
            // signal whose handler we just left. Don't wake a read inside that
            // handler for a signal it cannot run until it returns.
            pending = std::mem::replace(&mut self.traps.deferred, deferred);
            if pending & !deferred == 0 {
                return Ok((None, first));
            }
        }
    }

    /// Runs any exit steps for the shell.
    ///
    /// Runs the `EXIT` trap, then handles job hangup for an interactive login shell.
    /// If the trap exits the shell, its status becomes the shell's last exit status.
    pub async fn on_exit(&mut self) -> Result<(), error::Error> {
        self.finish_shell().await.map(|_| ())
    }

    pub(crate) async fn finish_shell(&mut self) -> Result<Option<u8>, error::Error> {
        let result = self.run_exit_trap().await;
        #[cfg(unix)] // ast-grep-ignore: platform-cfg-outside-sys
        if self.options.interactive
            && self.options.login_shell
            && self.options.send_sighup_to_all_jobs_on_exit
        {
            self.jobs_mut().hangup();
        }
        result
    }

    /// Invokes the `EXIT` trap handler, if any. If the handler exits the shell, returns
    /// the status it exits with, having made it the shell's last exit status.
    pub(crate) async fn run_exit_trap(&mut self) -> Result<Option<u8>, error::Error> {
        if !self.traps.handles(TrapSignal::Exit) {
            return Ok(None);
        }

        let result = self
            .invoke_trap_handler(TrapSignal::Exit, &self.default_exec_params())
            .await?;

        if result.is_exit() {
            let status = result.exit_code.into();
            self.set_last_exit_status(status);
            Ok(Some(status))
        } else {
            Ok(None)
        }
    }

    /// Invokes the handler registered for `signal`, if any.
    ///
    /// Behavior varies by signal type:
    ///
    /// * **Per-signal recursion guard** — each trap guards against its own self-recursion, but
    ///   different traps *can* fire from within each other's handlers (matching bash semantics).
    ///
    /// * **Inheritance** — in functions and subshells, some traps are only inherited when the
    ///   corresponding shell option is enabled (e.g. `errtrace` / `set -E` for `ERR`, `functrace` /
    ///   `set -T` for `DEBUG`/`RETURN`).
    ///
    /// * **`$?` preservation** — `last_exit_status` is saved before and restored after the handler
    ///   runs so the trap does not clobber the status that triggered it.
    ///
    /// # Arguments
    ///
    /// * `signal`: Signal to run handler for.
    ///
    /// * `params`: Execution parameters to use for handler.
    pub(crate) async fn invoke_trap_handler(
        &mut self,
        signal: TrapSignal,
        params: &ExecutionParameters,
    ) -> Result<ExecutionResult, error::Error> {
        // Per-signal self-recursion guard: don't re-enter a trap that is
        // already being handled. Different traps *can* fire from each
        // other's handlers (e.g. ERR inside EXIT, EXIT inside ERR).
        if self.call_stack().is_trap_signal_active(signal) {
            return Ok(ExecutionResult::success());
        }

        // Don't fire traps that have been explicitly suppressed (e.g. DEBUG
        // during programmable completion).
        if self.call_stack().is_trap_delivery_suppressed() {
            return Ok(ExecutionResult::success());
        }

        // In functions and subshells, some traps are only inherited when the
        // corresponding option is enabled.
        if (self.in_function() || self.is_subshell())
            && !self.is_trap_inherited_in_current_scope(signal)
        {
            return Ok(ExecutionResult::success());
        }

        let Some(handler) = self.traps.get_handler(signal).cloned() else {
            return Ok(ExecutionResult::success());
        };

        let mut params = params.clone();
        params.process_group_policy = ProcessGroupPolicy::SameProcessGroup;

        // The guard leaves the handler, restoring `$?`, once this finishes -- or is cancelled.
        self.enter_trap_handler(signal, Some(&handler))
            .run_string(&handler.command, &handler.source_info, &params)
            .await
    }

    /// Returns whether the given trap signal is inherited in the current
    /// function or subshell scope.
    fn is_trap_inherited_in_current_scope(&self, signal: TrapSignal) -> bool {
        match signal {
            TrapSignal::Err => self.options().shell_functions_inherit_err_trap,
            TrapSignal::Debug | TrapSignal::Return => {
                self.options()
                    .shell_functions_inherit_debug_and_return_traps
            }
            // EXIT and system signals are always inherited — i.e. their visibility is
            // not gated by errtrace/functrace options. (The actual trap *state* for
            // subshells is managed separately via `Shell::clone`.)
            TrapSignal::Exit | TrapSignal::Signal(_) => true,
        }
    }
}
