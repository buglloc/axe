use brush_core::{ExecutionResult, builtins};

use crate::dirs::{DirError, DirsCommand, StackIndex};

/// Pop a path from the current directory stack.
#[derive(winnow_args::Args)]
#[arg(disable_help_short, disable_version_flag, disable_help_subcommand)]
pub(crate) struct PopdCommand {
    /// Pop the path without changing the current working directory.
    #[arg(short = 'n')]
    no_directory_change: bool,

    /// Remove the directory +N/-N positions from the left/right.
    #[arg(positional, allow_negative_numbers)]
    index: Option<String>,
}

brush_winnow_args_adapter::impl_parse_args!(PopdCommand);

impl<SE: brush_core::ShellExtensions> builtins::Builtin<SE> for PopdCommand {
    type Error = DirError;

    async fn execute(
        self,
        context: brush_core::ExecutionContext<'_, SE>,
    ) -> Result<ExecutionResult, Self::Error> {
        let index = self
            .index
            .as_deref()
            .map(|text| StackIndex::parse(text).ok_or_else(|| DirError::InvalidIndex(text.into())))
            .transpose()?;
        let stack = context.shell.directory_stack();
        let Some(top) = stack.last() else {
            return Err(DirError::DirStackEmpty);
        };
        let display_index = index
            .zip(self.index.as_deref())
            .map_or(Ok(0), |(index, text)| index.display_index(stack.len(), text))?;

        if display_index == 0 {
            if !self.no_directory_change {
                let next = top.clone();
                context.shell.set_working_dir(&next)?;
            }
            context.shell.directory_stack_mut().pop();
        } else {
            let index = stack.len() - display_index;
            context.shell.directory_stack_mut().remove(index);
        }

        DirsCommand::default().execute(context).await
    }
}
