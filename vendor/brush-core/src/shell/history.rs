//! History management for shells.

use std::{collections::BTreeSet, path::PathBuf};

use crate::{error, history::HistoryControl, openfiles};

impl<SE: crate::extensions::ShellExtensions> crate::Shell<SE> {
    pub(super) fn load_history(&self) -> Result<Option<crate::history::History>, error::Error> {
        const MAX_FILE_SIZE_FOR_HISTORY_IMPORT: u64 = 1024 * 1024 * 1024; // 1 GiB

        let Some(history_path) = self.history_file_path() else {
            return Ok(None);
        };

        let mut options = std::fs::File::options();
        options.read(true);

        let mut history_file =
            self.open_file(&options, history_path, &self.default_exec_params())?;

        // Check on the file's size.
        if let openfiles::OpenFile::File(file) = &mut history_file {
            let file_metadata = file.metadata()?;
            let file_size = file_metadata.len();

            // If the file is empty, no reason to try reading it. Note that this will also
            // end up excluding non-regular files that report a 0 file size but appear
            // to have contents when read.
            if file_size == 0 {
                return Ok(None);
            }

            // Bail if the file is unrealistically large. For now we just refuse to import it.
            if file_size > MAX_FILE_SIZE_FOR_HISTORY_IMPORT {
                return Err(error::ErrorKind::HistoryFileTooLargeToImport.into());
            }
        }

        let history = crate::history::History::import(history_file)?;
        Ok(Some(history))
    }

    /// Returns the path to the history file used by the shell, if one is set.
    pub fn history_file_path(&self) -> Option<PathBuf> {
        self.env_str("HISTFILE")
            .filter(|s| !s.is_empty())
            .map(|s| PathBuf::from(s.into_owned()))
    }

    /// Returns the path to the history file used by the shell, if one is set.
    pub fn history_time_format(&self) -> Option<String> {
        self.env_str("HISTTIMEFORMAT").map(|s| s.into_owned())
    }

    /// Saves history back to any backing storage.
    pub fn save_history(&mut self) -> Result<(), error::Error> {
        if let Some(history_file_path) = self.history_file_path()
            && self.history.is_some()
        {
            // See if there's *any* time format configured. That triggers writing out
            // timestamps.
            let write_timestamps = self.env.is_set("HISTTIMEFORMAT");

            // TODO(history): Observe options.append_to_history_file
            self.flush_history(
                &history_file_path,
                true, /* append? */
                write_timestamps,
            )?;
        }

        Ok(())
    }

    /// Writes history to a file, appending only unsaved entries or replacing its contents.
    pub fn flush_history(
        &mut self,
        path: &std::path::Path,
        append: bool,
        write_timestamps: bool,
    ) -> Result<(), error::Error> {
        let file = self.open_history_file(path, append)?;
        self.ensure_history().flush(file, append, write_timestamps)
    }

    fn open_history_file(
        &self,
        path: &std::path::Path,
        append: bool,
    ) -> std::io::Result<std::fs::File> {
        let path = self.absolute_path(path);
        let mut options = std::fs::File::options();
        #[cfg(unix)] // ast-grep-ignore: platform-cfg-outside-sys
        {
            use std::os::unix::fs::OpenOptionsExt as _;

            if let Some(mask) = self.configured_umask() {
                use crate::sys::fs::{RedirectMode, open_with_umask};

                let mode = if append {
                    RedirectMode::Append
                } else {
                    RedirectMode::Write
                };
                return open_with_umask(&path, mode, mask, 0o600);
            }
            options.mode(0o600);
        }
        options
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(path)
    }

    /// Returns the in-memory history, creating it for explicit builtin access.
    pub fn ensure_history(&mut self) -> &mut crate::history::History {
        self.history.get_or_insert_with(Default::default)
    }

    /// Adds a command to history. Like bash, an interactive shell leaves it out or makes room
    /// for it as the colon-separated values of `HISTCONTROL` say:
    ///
    /// - `ignorespace`: leave it out if it starts with a space.
    /// - `ignoredups`: leave it out if it's the same as the last entry.
    /// - `ignoreboth`: both of those.
    /// - `erasedups`: first remove any earlier entries the same as it.
    pub fn add_to_history(&mut self, command: &str) -> Result<(), error::Error> {
        let current_input = self.record_history(command)?;
        if let Some(history) = &mut self.history {
            history.set_current_input(current_input);
        }

        Ok(())
    }

    /// Records a command replayed by `fc`, replacing its input line only if it was recorded.
    pub fn record_history_replay(&mut self, command: &str) -> Result<(), error::Error> {
        if !self.options.enable_command_history {
            return Ok(());
        }

        let mut replaced_input = false;
        if let Some(history) = &mut self.history
            && let Some(index) = history.current_input_position()
        {
            replaced_input = history.remove_nth_item(index);
            history.set_current_input(None);
        }

        if replaced_input || self.options.interactive {
            self.record_history(command)?;
        }

        Ok(())
    }

    fn record_history(&mut self, command: &str) -> Result<Option<i64>, error::Error> {
        if !self.options.enable_command_history {
            return Ok(None);
        }

        let controls = if self.options.interactive {
            self.env_str("HISTCONTROL")
                .map(|value| HistoryControl::parse_list(&value))
                .unwrap_or_default()
        } else {
            BTreeSet::new()
        };

        if controls.contains(&HistoryControl::IgnoreSpace) && command.starts_with(' ') {
            return Ok(None);
        }

        // Like bash, save the command as typed, surrounding whitespace and all, but leave out
        // blank ones.
        if command.trim().is_empty() {
            return Ok(None);
        }

        if controls.contains(&HistoryControl::IgnoreDups)
            && self
                .history()
                .and_then(crate::history::History::last)
                .is_some_and(|last| last.command_line == command)
        {
            return Ok(None);
        }
        let history = self.ensure_history();
        if controls.contains(&HistoryControl::EraseDups) {
            history.retain(|item| item.command_line != command);
        }

        let id = history.add(crate::history::Item {
            id: 0,
            command_line: command.to_owned(),
            timestamp: Some(crate::history::ItemTimestamp::now()),
            dirty: true,
        })?;

        Ok(Some(id))
    }
}
