use std::io::Write;
use std::path::{Component, Path, PathBuf};

use brush_core::{ErrorKind, ExecutionResult, builtins, error};

/// Change the current shell working directory.
#[derive(winnow_args::Args)]
#[arg(disable_help_short, disable_version_flag, disable_help_subcommand)]
pub(crate) struct CdCommand {
    /// Force following symlinks.
    #[arg(short = 'L', overrides = "-P")]
    force_follow_symlinks: bool,

    /// Use physical dir structure without following symlinks.
    #[arg(short = 'P', overrides = "-L")]
    use_physical_dir: bool,

    /// Exit with non zero exit status if current working directory resolution fails.
    #[arg(short = 'e')]
    _exit_on_failed_cwd_resolution: bool,

    /// Show file with extended attributes as a dir with extended
    /// attributes.
    #[arg(short = '@')]
    file_with_xattr_as_dir: bool,

    /// By default it is the value of the HOME shell variable. If `TARGET_DIR` is "-", it is
    /// converted to $OLDPWD.
    #[arg(positional, stop_flags)]
    target_dir: Option<PathBuf>,
}

brush_winnow_args_adapter::impl_parse_args!(CdCommand);

impl<SE: brush_core::ShellExtensions> builtins::Builtin<SE> for CdCommand {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: brush_core::ExecutionContext<'_, SE>,
    ) -> Result<ExecutionResult, Self::Error> {
        // TODO(cd): implement 'cd -@'
        if self.file_with_xattr_as_dir {
            return error::unimp("cd -@");
        }

        let (target_dir, use_oldpwd) = match self.target_dir {
            Some(target) if target.as_os_str() == "-" => {
                let Some(oldpwd) = context.shell.env_str("OLDPWD") else {
                    writeln!(context.stderr(), "OLDPWD not set")?;
                    return Ok(ExecutionResult::general_error());
                };
                (PathBuf::from(oldpwd.into_owned()), true)
            }
            Some(target) => (target, false),
            None => {
                let Some(home) = context.shell.env_str("HOME") else {
                    writeln!(context.stderr(), "HOME not set")?;
                    return Ok(ExecutionResult::general_error());
                };
                (PathBuf::from(home.into_owned()), false)
            }
        };

        if target_dir.as_os_str().is_empty() {
            writeln!(context.stderr(), "{}: null directory", context.command_name)?;
            return Ok(ExecutionResult::general_error());
        }

        let physical = self.use_physical_dir
            || (!self.force_follow_symlinks
                && context
                    .shell
                    .options()
                    .do_not_resolve_symlinks_when_changing_dir);

        if !use_oldpwd
            && matches!(target_dir.components().next(), Some(Component::Normal(_)))
            && let Some(cdpath) = context
                .shell
                .env_str("CDPATH")
                .map(|path| path.into_owned())
        {
            for entry in cdpath.split(':').filter(|entry| !entry.is_empty()) {
                let candidate = Path::new(entry).join(&target_dir);
                let result = change_directory(context.shell, &candidate, physical);
                if matches!(
                    result.as_ref().err().map(|err| err.kind()),
                    Some(ErrorKind::IoError(_) | ErrorKind::NotADirectory(_))
                ) {
                    continue;
                }
                result?;
                writeln!(
                    context.stdout(),
                    "{}",
                    context.shell.working_dir().display()
                )?;
                return Ok(ExecutionResult::success());
            }
        }

        change_directory(context.shell, &target_dir, physical)?;
        if use_oldpwd {
            writeln!(context.stdout(), "{}", target_dir.display())?;
        }

        Ok(ExecutionResult::success())
    }
}

fn change_directory(
    shell: &mut brush_core::Shell<impl brush_core::ShellExtensions>,
    target: &Path,
    physical: bool,
) -> Result<(), brush_core::Error> {
    if physical {
        // The shell only changes its virtual directory after it has resolved the target,
        // so a physical resolution failure already has the behavior required by `-e`.
        shell.set_working_dir(shell.absolute_path(target).canonicalize()?)
    } else {
        shell.set_working_dir(target)
    }
}
