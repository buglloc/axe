use brush_core::{ExecutionResult, builtins};

use crate::dirs::{DirError, DirsCommand, StackIndex};

/// Push a path onto the current directory stack.
#[derive(winnow_args::Args)]
#[arg(disable_help_short, disable_version_flag, disable_help_subcommand)]
pub(crate) struct PushdCommand {
    /// Push the path without changing the current working directory.
    #[arg(short = 'n')]
    no_directory_change: bool,

    /// Directory to push, or +N/-N to rotate the stack from the left/right.
    /// Without an operand, exchange the top two directories.
    #[arg(positional, allow_negative_numbers)]
    dir: Option<String>,
}

brush_winnow_args_adapter::impl_parse_args!(PushdCommand);

impl<SE: brush_core::ShellExtensions> builtins::Builtin<SE> for PushdCommand {
    type Error = DirError;

    async fn execute(
        self,
        context: brush_core::ExecutionContext<'_, SE>,
    ) -> Result<ExecutionResult, Self::Error> {
        if let Some(dir) = &self.dir {
            if let Some(index) = StackIndex::parse(dir) {
                let stack = context.shell.directory_stack();
                let display_index = index.display_index(stack.len(), dir)?;
                let previous = context.shell.working_dir().to_path_buf();
                if display_index == 0 {
                    if !self.no_directory_change {
                        context.shell.set_working_dir(&previous)?;
                    }
                } else {
                    let index = stack.len() - display_index;
                    if !self.no_directory_change {
                        let next = stack[index].clone();
                        context.shell.set_working_dir(&next)?;
                    }
                    let stack = context.shell.directory_stack_mut();
                    stack.remove(index);
                    stack.push(previous);
                    stack.rotate_left(index);
                }

                if self.no_directory_change {
                    return Ok(ExecutionResult::success());
                }
            } else if self.no_directory_change {
                context
                    .shell
                    .directory_stack_mut()
                    .push(std::path::PathBuf::from(dir));
            } else {
                let prev_working_dir = context.shell.working_dir().to_path_buf();

                let dir = std::path::Path::new(dir);
                context.shell.set_working_dir(dir)?;

                context.shell.directory_stack_mut().push(prev_working_dir);
            }
        } else {
            // With no directory, exchange the current directory with the one on top of
            // the stack.
            let Some(top) = context.shell.directory_stack().last().cloned() else {
                return Err(DirError::NoOtherDirectory);
            };

            // As in bash, -n leaves both the stack and the current directory alone here.
            if self.no_directory_change {
                return Ok(ExecutionResult::success());
            }

            let prev_working_dir = context.shell.working_dir().to_path_buf();
            context.shell.set_working_dir(&top)?;

            let stack = context.shell.directory_stack_mut();
            stack.pop();
            stack.push(prev_working_dir);
        }

        // Display dirs.
        let dirs_cmd = DirsCommand::default();
        // The change to the stack decides the status, not the listing.
        let _ = dirs_cmd.execute(context).await?;

        Ok(ExecutionResult::success())
    }
}
