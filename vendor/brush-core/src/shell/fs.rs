//! Filesystem interaction in the shell.

use std::borrow::Cow;
use std::ops::ControlFlow;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use normalize_path::NormalizePath as _;

use crate::{
    ExecutionParameters, ExecutionResult, ShellFd,
    env::{EnvironmentLookup, EnvironmentScope},
    error, openfiles, pathcache, pathsearch,
    sys::users,
    variables,
};

static EMPTY_PATH_CACHE: LazyLock<pathcache::PathCache> =
    LazyLock::new(pathcache::PathCache::default);

enum OpenFileTarget<'a> {
    Open(std::io::Result<openfiles::OpenFile>),
    Path(Cow<'a, Path>),
}

fn require_directory(path: &Path) -> Result<(), error::Error> {
    if std::fs::metadata(path)?.is_dir() {
        Ok(())
    } else {
        Err(error::ErrorKind::NotADirectory(path.to_owned()).into())
    }
}

fn resolve_logical_dir(path: &Path) -> Result<PathBuf, error::Error> {
    let mut resolved = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            require_directory(&resolved)?;
            resolved.pop();
        } else {
            resolved.push(part.as_os_str());
        }
    }
    require_directory(&resolved)?;
    Ok(resolved)
}

impl<SE: crate::extensions::ShellExtensions> crate::Shell<SE> {
    /// Sets the shell's current working directory to the given path.
    ///
    /// # Arguments
    ///
    /// * `target_dir` - The path to set as the working directory.
    pub fn set_working_dir(&mut self, target_dir: impl AsRef<Path>) -> Result<(), error::Error> {
        let abs_path = self.absolute_path(target_dir.as_ref());

        let cleaned_path = if abs_path
            .components()
            .any(|part| part == Component::ParentDir)
        {
            match resolve_logical_dir(&abs_path) {
                Ok(path) => path,
                // In non-POSIX mode, Bash retries the original path physically if logical
                // resolution fails.
                Err(_) if !self.options().posix_mode => {
                    let physical = abs_path.canonicalize()?;
                    require_directory(&physical)?;
                    physical
                }
                Err(err) => return Err(err),
            }
        } else {
            require_directory(&abs_path)?;
            abs_path.normalize()
        };

        let oldpwd = self.env_str("PWD").map_or_else(
            || self.working_dir().to_string_lossy().into_owned(),
            Cow::into_owned,
        );
        let pwd = cleaned_path.to_string_lossy().into_owned();
        *self.working_dir_mut() = cleaned_path;

        // A readonly PWD or OLDPWD makes cd fail, but cannot undo the directory change
        // or prevent the other variable from being updated.
        let oldpwd_result = self.env.update_or_add(
            "OLDPWD",
            variables::ShellValueLiteral::Scalar(oldpwd),
            |_| Ok(()),
            EnvironmentLookup::Anywhere,
            EnvironmentScope::Global,
        );
        let pwd_result = self.env.update_or_add(
            "PWD",
            variables::ShellValueLiteral::Scalar(pwd),
            |_| Ok(()),
            EnvironmentLookup::Anywhere,
            EnvironmentScope::Global,
        );
        oldpwd_result.and(pwd_result)
    }

    /// Tilde-shortens the given string, replacing the user's home directory with a tilde.
    ///
    /// # Arguments
    ///
    /// * `s` - The string to shorten.
    pub fn tilde_shorten(&self, s: String) -> String {
        if let Some(home_dir) = self.home_dir()
            && let Some(stripped) = s.strip_prefix(home_dir.to_string_lossy().as_ref())
            // Home must match whole path components: /home/user is not a prefix of /home/users.
            && (stripped.is_empty() || stripped.starts_with(std::path::is_separator))
        {
            return format!("~{stripped}");
        }
        s
    }

    /// Returns the shell's current home directory, if available.
    pub(crate) fn home_dir(&self) -> Option<PathBuf> {
        if let Some(home) = self.env.get_str("HOME", self) {
            Some(PathBuf::from(home.to_string()))
        } else {
            // HOME isn't set, so let's sort it out ourselves.
            users::get_current_user_home_dir()
        }
    }

    fn path_value(&self) -> Option<Cow<'_, str>> {
        let (_, var) = self.env.get("PATH")?;
        (!matches!(var.value(), variables::ShellValue::Unset(_)))
            .then(|| var.value().to_cow_str(self))
    }

    fn path_dirs<'a>(&'a self, value: Option<&'a str>) -> impl Iterator<Item = PathBuf> + 'a {
        value
            .into_iter()
            .flat_map(crate::sys::fs::split_paths)
            .map(|dir| {
                if dir.is_relative() {
                    self.working_dir().join(dir)
                } else {
                    dir
                }
            })
    }

    fn path_is_temporary(&self) -> bool {
        self.env
            .get("PATH")
            .is_some_and(|(scope, _)| scope == EnvironmentScope::Command)
    }

    pub(crate) fn current_path_cache(&self) -> &pathcache::PathCache {
        if self
            .program_location_cache
            .is_current(self.env.path_revision(), self.working_dir())
        {
            &self.program_location_cache
        } else {
            &EMPTY_PATH_CACHE
        }
    }

    pub(crate) fn current_path_cache_mut(&mut self) -> &mut pathcache::PathCache {
        let generation = self.env.path_revision();
        if !self
            .program_location_cache
            .is_current(generation, self.working_dir())
        {
            let relative = self.path_is_temporary()
                || self.path_value().is_some_and(|path| {
                    crate::sys::fs::split_paths(path.as_ref()).any(|dir| dir.is_relative())
                });
            let cwd = relative.then(|| self.working_dir().to_owned());
            self.program_location_cache.update_context(generation, cwd);
        }
        &mut self.program_location_cache
    }

    /// Finds executables with the given name in the shell's current PATH, yielding each match
    /// in search order.
    ///
    /// # Arguments
    ///
    /// * `filename` - The name of the executable to look for.
    pub fn find_executables_in_path<'a>(
        &'a self,
        filename: &'a str,
    ) -> impl Iterator<Item = PathBuf> + 'a {
        let path = self.path_value();
        pathsearch::search_for_executable(self.path_dirs(path.as_deref()), filename)
    }

    /// Finds executables in the shell's current default PATH, with filenames matching the
    /// given prefix.
    ///
    /// # Arguments
    ///
    /// * `filename_prefix` - The prefix to match against executable filenames.
    pub fn find_executables_in_path_with_prefix(
        &self,
        filename_prefix: &str,
        case_insensitive: bool,
    ) -> impl Iterator<Item = PathBuf> {
        let path = self.path_value();
        pathsearch::search_for_executable_with_prefix(
            self.path_dirs(path.as_deref()),
            filename_prefix,
            case_insensitive,
        )
    }

    /// Determines whether the given filename is the name of an executable in one of the
    /// directories in the shell's current PATH. If found, returns the path.
    ///
    /// # Arguments
    ///
    /// * `candidate_name` - The name of the file to look for.
    pub fn find_first_executable_in_path<S: AsRef<str>>(
        &self,
        candidate_name: S,
    ) -> Option<PathBuf> {
        self.find_executables_in_path(candidate_name.as_ref())
            .next()
    }

    /// Uses the shell's hash-based path cache to check whether the given filename is the name
    /// of an executable in one of the directories in the shell's current PATH. If found,
    /// ensures the path is in the cache and returns it.
    ///
    /// # Arguments
    ///
    /// * `candidate_name` - The name of the file to look for.
    pub fn find_first_executable_in_path_using_cache<S: AsRef<str>>(
        &mut self,
        candidate_name: S,
    ) -> Option<PathBuf>
    where
        String: From<S>,
    {
        if self.path_is_temporary() {
            return self.find_first_executable_in_path(candidate_name);
        }
        if let Some(path) = self.current_path_cache().get(&candidate_name) {
            return Some(path);
        }

        let path = self.find_first_executable_in_path(&candidate_name)?;
        self.current_path_cache_mut()
            .set(candidate_name, path.clone());
        Some(path)
    }

    /// Resolves a command name by searching the shell's current PATH.
    ///
    /// Unlike [`Self::find_first_executable_in_path`], a non-executable entry in the PATH
    /// resolves as the command; the shell reports it as the command and then fails to run it.
    /// See [`pathsearch::resolve_command`].
    ///
    /// # Arguments
    ///
    /// * `candidate_name` - The name of the command to resolve.
    pub fn resolve_command_in_path<S: AsRef<str>>(&self, candidate_name: S) -> Option<PathBuf> {
        let path = self.path_value();
        pathsearch::resolve_command(self.path_dirs(path.as_deref()), candidate_name.as_ref())
    }

    /// Like [`Self::resolve_command_in_path`], but consults the shell's hash-based path cache
    /// first and caches whatever a search turns up.
    ///
    /// # Arguments
    ///
    /// * `candidate_name` - The name of the command to resolve.
    pub fn resolve_command_in_path_using_cache<S: AsRef<str>>(
        &mut self,
        candidate_name: S,
    ) -> Option<PathBuf>
    where
        String: From<S>,
    {
        if self.path_is_temporary() {
            return self.resolve_command_in_path(candidate_name);
        }
        if let Some(cached_path) = self.current_path_cache().get(&candidate_name) {
            return Some(cached_path);
        }

        let found_path = self.resolve_command_in_path(candidate_name.as_ref())?;
        self.current_path_cache_mut()
            .set(candidate_name, found_path.clone());

        Some(found_path)
    }

    /// Resolves the name of an external command to the program to run, as running
    /// the command would: a name with a path separator is a path, relative to the
    /// working directory; any other is looked up in `PATH`, as
    /// [`Self::resolve_command_in_path_using_cache`] does.
    ///
    /// # Arguments
    ///
    /// * `name` - The name of the command.
    pub fn resolve_external_command(&mut self, name: &str) -> Option<PathBuf> {
        if crate::sys::fs::contains_path_separator(name) {
            Some(crate::sys::fs::resolve_executable_path(
                PathBuf::from(name),
                self.working_dir(),
            ))
        } else {
            self.resolve_command_in_path_using_cache(name).map(|path| {
                if path.is_relative() {
                    self.working_dir().join(path)
                } else {
                    path
                }
            })
        }
    }

    /// Gets the absolute form of the given path.
    ///
    /// # Arguments
    ///
    /// * `path` - The path to get the absolute form of.
    pub fn absolute_path(&self, path: impl AsRef<Path>) -> PathBuf {
        let path = path.as_ref();
        if path.as_os_str().is_empty() || path.is_absolute() {
            path.to_owned()
        } else {
            self.working_dir().join(path)
        }
    }

    /// Opens the given file, using the context of this shell and the provided execution parameters.
    ///
    /// # Arguments
    ///
    /// * `options` - The options to use opening the file.
    /// * `path` - The path to the file to open; may be relative to the shell's working directory.
    /// * `params` - Execution parameters.
    pub(crate) fn open_file(
        &self,
        options: &std::fs::OpenOptions,
        path: impl AsRef<Path>,
        params: &ExecutionParameters,
    ) -> Result<openfiles::OpenFile, std::io::Error> {
        match self.resolve_open_file(path.as_ref(), params) {
            OpenFileTarget::Open(file) => file,
            OpenFileTarget::Path(path) => options.open(path).map(Into::into),
        }
    }

    pub(crate) async fn open_redirect(
        &mut self,
        mode: crate::sys::fs::RedirectMode,
        path: &Path,
        params: &ExecutionParameters,
    ) -> Result<ControlFlow<ExecutionResult, openfiles::OpenFile>, error::Error> {
        let redirect_error = |path: &Path, err: std::io::Error| {
            error::ErrorKind::RedirectionFailure(path.to_string_lossy().into_owned(), err.to_string())
        };
        let path = match self.resolve_open_file(path, params) {
            OpenFileTarget::Open(file) => {
                return Ok(ControlFlow::Continue(
                    file.map_err(|err| redirect_error(path, err))?,
                ));
            }
            OpenFileTarget::Path(path) => path,
        };
        let redirect_error = |err| redirect_error(&path, err);

        #[cfg(unix)]
        {
            use crate::sys::fs::{InterruptibleRedirect, PathExt as _, RedirectMode};

            let mask = self.configured_umask();
            if let Some(signal) = self.traps().process_signal_fd()
                && !matches!(mode, RedirectMode::WriteNew)
                && path.exists_and_is_fifo()
            {
                if let Some(result) = self.dispatch_pending_signals(params).await? {
                    return Ok(ControlFlow::Break(result));
                }
                params.release_background_launcher();
                let mut pending =
                    InterruptibleRedirect::start(&path, mode, mask, signal).map_err(redirect_error)?;
                loop {
                    let opened = pending.wait().await;
                    if let Some(result) = self.dispatch_pending_signals(params).await? {
                        return Ok(ControlFlow::Break(result));
                    }
                    if let Some(file) = opened.map_err(redirect_error)? {
                        return Ok(ControlFlow::Continue(file.into()));
                    }
                }
            }
            if params.awaits_background_pid() {
                let file = crate::sys::fs::open_background_redirect(&path, mode, mask, || {
                    params.release_background_launcher();
                })
                .map_err(redirect_error)?;
                return Ok(ControlFlow::Continue(file.into()));
            }
            if let Some(mask) = mask {
                let file = crate::sys::fs::open_with_umask(&path, mode, mask, 0o666)
                    .map_err(redirect_error)?;
                return Ok(ControlFlow::Continue(file.into()));
            }
        }
        let file = mode.open(&path).map_err(redirect_error)?;
        Ok(ControlFlow::Continue(file.into()))
    }

    fn resolve_open_file<'a>(
        &self,
        path: &'a Path,
        params: &ExecutionParameters,
    ) -> OpenFileTarget<'a> {
        // Give platform-specific code a chance to handle special files
        // (e.g. /dev/null on Windows, which needs to open NUL instead).
        // This is checked before absolute_path so that paths like /dev/null
        // are intercepted on platforms where they aren't valid native paths.
        if let Some(result) = crate::sys::fs::try_open_special_file(path) {
            return OpenFileTarget::Open(result.map(openfiles::OpenFile::from));
        }

        let path_to_open = if path.as_os_str().is_empty() || path.is_absolute() {
            Cow::Borrowed(path)
        } else {
            Cow::Owned(self.working_dir().join(path))
        };

        // See if this is a reference to a file descriptor. These paths should
        // reflect the shell's current execution fds, which can differ from the
        // host process fds after redirections like here-docs.
        if let Some(fd_num) = shell_fd_path_to_fd(&path_to_open)
            && let Some(open_file) = params.try_fd(self, fd_num)
        {
            return OpenFileTarget::Open(Ok(open_file));
        }

        OpenFileTarget::Path(path_to_open)
    }

    /// Replaces the shell's currently configured open files with the given set.
    /// Typically only used by exec-like builtins.
    ///
    /// # Arguments
    ///
    /// * `open_files` - The new set of open files to use.
    pub fn replace_open_files(
        &mut self,
        open_fds: impl Iterator<Item = (ShellFd, openfiles::OpenFile)>,
    ) {
        self.open_files = openfiles::OpenFiles::from(open_fds);
    }

    pub(crate) const fn persistent_open_files(&self) -> &openfiles::OpenFiles {
        &self.open_files
    }
}

fn shell_fd_path_to_fd(path: &Path) -> Option<ShellFd> {
    match path.to_str()? {
        "/dev/stdin" => return Some(openfiles::OpenFiles::STDIN_FD),
        "/dev/stdout" => return Some(openfiles::OpenFiles::STDOUT_FD),
        "/dev/stderr" => return Some(openfiles::OpenFiles::STDERR_FD),
        _ => {}
    }

    if let Some(parent) = path.parent()
        && parent == Path::new("/dev/fd")
        && let Some(filename) = path.file_name()
    {
        filename.to_string_lossy().parse::<ShellFd>().ok()
    } else {
        None
    }
}
