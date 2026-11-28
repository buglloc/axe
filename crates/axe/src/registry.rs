use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::sync::OnceLock;

use brush_shell::bundled::{BundledCommand, BundledFn, InProcessFn, ShellExecution};
use serde::Serialize;

pub(crate) const INDEX_CACHE_ONLY_ENV: &str = "__AXE_STORE_INDEX_CACHE_ONLY";

#[derive(Clone, Copy, Debug)]
pub enum BuildMode {
    CacheOnly,
    RevalidateIfStale,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum StoreMode {
    #[default]
    Auto,
    CacheOnly,
    Off,
}

impl StoreMode {
    pub(crate) fn from_environment() -> Result<Self, String> {
        let Some(value) = std::env::var_os("AXE_STORE_MODE") else {
            return Ok(Self::Auto);
        };
        let value = value
            .to_str()
            .ok_or_else(|| "AXE_STORE_MODE is not valid UTF-8".to_string())?;
        value.parse()
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::CacheOnly => "cache-only",
            Self::Off => "off",
        }
    }

    pub(crate) fn restrict(self, requested: Self) -> Self {
        match (self, requested) {
            (Self::Off, _) | (_, Self::Off) => Self::Off,
            (Self::CacheOnly, _) | (_, Self::CacheOnly) => Self::CacheOnly,
            (Self::Auto, Self::Auto) => Self::Auto,
        }
    }
}

impl std::fmt::Display for StoreMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::str::FromStr for StoreMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "auto" => Ok(Self::Auto),
            "cache-only" => Ok(Self::CacheOnly),
            "off" => Ok(Self::Off),
            _ => Err(format!(
                "invalid AXE Store mode {value:?}; expected auto, cache-only, or off"
            )),
        }
    }
}

pub struct Registry {
    pub commands: HashMap<String, BundledCommand>,
    pub blocking_index_error: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CommandSource {
    Bundled,
    Store,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct CommandInfo {
    pub name: String,
    pub canonical_name: String,
    pub source: CommandSource,
    pub category: String,
    pub alias_of: Option<String>,
    pub synopsis: String,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct StoreErrorInfo {
    pub class: &'static str,
    pub stage: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum StoreInfo {
    Disabled,
    Available {
        channel: String,
        index_generation: u64,
    },
    Blocked {
        channel: String,
        index_generation: u64,
        error: StoreErrorInfo,
    },
}

impl StoreInfo {
    fn blocking_error(&self) -> Option<String> {
        match self {
            Self::Blocked { error, .. } => Some(format!(
                "store {} error ({}: {})",
                error.class, error.stage, error.message
            )),
            _ => None,
        }
    }
}

pub(crate) fn bridge_command_names(store_mode: StoreMode) -> Vec<String> {
    let metadata = metadata();
    let mut names: Vec<_> = installed_commands()
        .keys()
        .filter(|name| {
            store_mode != StoreMode::Off
                || !matches!(metadata.get(*name), Some(CommandMetadata::Store { .. }))
        })
        .cloned()
        .collect();
    names.sort_unstable();
    names
}

enum CommandMetadata {
    Bundled {
        canonical_name: Option<&'static str>,
        alias_of: Option<&'static str>,
        synopsis: Option<&'static str>,
    },
    Store {
        canonical_name: Option<String>,
        category: String,
        synopsis: Option<String>,
    },
}

#[derive(Default)]
pub(crate) struct RegistryBuilder {
    commands: HashMap<String, BundledCommand>,
    metadata: HashMap<String, CommandMetadata>,
}

impl RegistryBuilder {
    pub(crate) fn insert_bundled(
        &mut self,
        name: impl Into<String>,
        synopsis: Option<&'static str>,
        entry: BundledFn,
    ) {
        self.insert_local(name.into(), synopsis, entry, ShellExecution::Spawn);
    }

    pub(crate) fn insert_builtin_bundled(
        &mut self,
        name: impl Into<String>,
        synopsis: &'static str,
        entry: BundledFn,
        callback: InProcessFn,
    ) {
        self.insert_local(
            name.into(),
            Some(synopsis),
            entry,
            ShellExecution::Builtin(callback),
        );
    }

    fn insert_local(
        &mut self,
        name: String,
        synopsis: Option<&'static str>,
        entry: BundledFn,
        shell_execution: ShellExecution,
    ) {
        if let Some(synopsis) = synopsis {
            self.metadata.insert(
                name.clone(),
                CommandMetadata::Bundled {
                    canonical_name: None,
                    alias_of: None,
                    synopsis: Some(synopsis),
                },
            );
        } else {
            self.metadata.remove(&name);
        }
        self.commands.insert(
            name,
            BundledCommand {
                entry,
                shell_execution,
            },
        );
    }

    pub(crate) fn insert_bundled_if_vacant(
        &mut self,
        name: &str,
        synopsis: Option<&'static str>,
        entry: BundledFn,
    ) {
        if !self.commands.contains_key(name) {
            self.insert_bundled(name, synopsis, entry);
        }
    }

    fn extend_bundled(&mut self, commands: impl IntoIterator<Item = (String, BundledFn)>) {
        for (name, entry) in commands {
            self.insert_bundled(name, None, entry);
        }
    }

    pub(crate) fn insert_store_if_vacant(
        &mut self,
        name: &str,
        canonical_name: &str,
        category: &str,
        synopsis: Option<&str>,
        entry: BundledFn,
    ) {
        if self.commands.contains_key(name) {
            return;
        }

        self.metadata.insert(
            name.to_owned(),
            CommandMetadata::Store {
                canonical_name: (name != canonical_name).then(|| canonical_name.to_owned()),
                category: category.to_owned(),
                synopsis: synopsis.map(str::to_owned),
            },
        );
        self.commands
            .insert(name.to_owned(), BundledCommand::spawn(entry));
    }

    fn contains_key(&self, name: &str) -> bool {
        self.commands.contains_key(name)
    }

    fn canonical_name<'a>(&self, name: &'a str) -> &'a str {
        match self.metadata.get(name) {
            Some(CommandMetadata::Bundled {
                canonical_name: Some(canonical),
                ..
            }) => canonical,
            _ => name,
        }
    }

    fn entry(&self, name: &str) -> Option<BundledFn> {
        self.commands.get(name).map(|command| command.entry)
    }

    fn insert_alias(&mut self, name: &str, target: &'static str, synopsis: Option<&'static str>) {
        let inherited_synopsis = match self.metadata.get(target) {
            Some(CommandMetadata::Bundled { synopsis, .. }) => *synopsis,
            _ => None,
        };
        let shell_execution = self.commands[target].shell_execution;
        self.metadata.insert(
            name.to_owned(),
            CommandMetadata::Bundled {
                canonical_name: Some(self.canonical_name(target)),
                alias_of: Some(target),
                synopsis: synopsis.or(inherited_synopsis),
            },
        );
        self.commands.insert(
            name.to_owned(),
            BundledCommand {
                entry: alias_entry as BundledFn,
                shell_execution,
            },
        );
    }
}

fn bundled_category(name: &str) -> &'static str {
    match name {
        "basename" | "cp" | "dir" | "dirname" | "find" | "fsnotifywait" | "fsnotifywatch"
        | "inotifywait" | "inotifywatch" | "install" | "link" | "ln" | "ls" | "mkdir"
        | "mkfifo" | "mknod" | "mktemp" | "mv" | "namei" | "pathchk" | "pwd" | "readlink"
        | "realpath" | "rm" | "rmdir" | "stat" | "touch" | "tree" | "truncate" | "unlink"
        | "vdir" => "files",
        "awk" | "b2sum" | "base32" | "base64" | "basenc" | "cat" | "cksum" | "cmp" | "comm"
        | "csplit" | "cut" | "diff" | "expand" | "factor" | "fmt" | "fold" | "grep" | "head"
        | "hexdump" | "join" | "jq" | "md5sum" | "nl" | "numfmt" | "od" | "paste" | "pr"
        | "ptx" | "sed" | "seq" | "sha1sum" | "sha224sum" | "sha256sum" | "sha384sum"
        | "sha512sum" | "sdiff" | "shuf" | "sort" | "split" | "sum" | "tac" | "tail" | "tee"
        | "tr" | "tsort" | "unexpand" | "uniq" | "wc" => "text",
        "bunzip2" | "bzcat" | "bzip2" | "gzip" | "tar" | "unxz" | "xz" | "xzcat" | "zstd" => {
            "archives"
        }
        "blkid" | "blockdev" | "dd" | "df" | "du" | "iostat" | "lsblk" | "lslocks" | "mount"
        | "mountpoint" | "sync" | "umount" => "storage",
        "fuser" | "hugetop" | "kill" | "killall" | "lsof" | "nice" | "nohup" | "pgrep"
        | "pidof" | "pidwait" | "pkill" | "pmap" | "ps" | "pstree" | "pwdx" | "skill" | "snice"
        | "timeout" | "top" | "watch" | "xargs" => "process",
        "arch" | "date" | "dmesg" | "free" | "hostid" | "hostname" | "ipcs" | "last"
        | "logname" | "lsmod" | "lspci" | "lsscsi" | "lsusb" | "modinfo" | "nproc" | "pinky"
        | "slabtop" | "sysctl" | "tload" | "uname" | "uptime" | "users" | "vmstat" | "vzik"
        | "w" | "who" => "system",
        "arp" | "host" | "http" | "ifconfig" | "ipcalc" | "nslookup" | "ping" | "ping6"
        | "route" | "traceroute" | "traceroute6" => "network",
        "chroot" => "containers",
        "file" | "goblin" | "strings" => "debugging",
        "chgrp" | "chmod" | "chown" | "groups" | "id" | "shred" | "whoami" => "security",
        "[" | "dircolors" | "echo" | "env" | "expr" | "false" | "more" | "printenv" | "printf"
        | "sleep" | "stty" | "test" | "true" | "tty" | "which" | "yes" => "terminal",
        "clean-tools" | "commands" | "doctor" | "refresh-tools" | "sshd" => "axe",
        _ => panic!("bundled command '{name}' is missing a category"),
    }
}

fn bundled_synopsis(name: &str) -> &'static str {
    match name {
        "[" | "test" => "Evaluate expressions and file predicates",
        "arch" => "Print the machine architecture",
        "arp" => "Inspect and modify the ARP cache",
        "awk" => "Process text with pattern-action programs",
        "b2sum" => "Compute and verify BLAKE2 checksums",
        "base32" => "Encode or decode Base32 data",
        "base64" => "Encode or decode Base64 data",
        "basename" => "Strip directory and suffix components from paths",
        "basenc" => "Encode or decode data with printable base encodings",
        "blkid" => "Inspect block device attributes and filesystem signatures",
        "blockdev" => "Inspect and configure block device parameters",
        "bunzip2" | "bzcat" | "bzip2" => "Compress or decompress bzip2 data",
        "cat" => "Concatenate files and write them to standard output",
        "chgrp" => "Change file group ownership",
        "chmod" => "Change file permission modes",
        "chown" => "Change file owner and group",
        "chroot" => "Run a command with a different root directory",
        "cksum" => "Compute and verify file checksums",
        "cmp" => "Compare two files byte by byte",
        "comm" => "Compare sorted files line by line",
        "cp" => "Copy files and directories",
        "csplit" => "Split files at context-defined boundaries",
        "cut" => "Select fields or byte ranges from input lines",
        "date" => "Display or set the system date and time",
        "dd" => "Copy and convert raw data streams",
        "df" => "Report filesystem space usage",
        "diff" => "Compare files line by line",
        "sdiff" => "Merge files side by side",
        "dir" | "ls" | "vdir" => "List directory contents",
        "dircolors" => "Generate color settings for directory listings",
        "dirname" => "Strip the final component from paths",
        "dmesg" => "Inspect the kernel message buffer",
        "du" => "Estimate file and directory space usage",
        "echo" => "Write arguments to standard output",
        "env" => "Inspect or modify the environment for a command",
        "expand" => "Convert tabs to spaces",
        "expr" => "Evaluate arithmetic and string expressions",
        "factor" => "Print prime factors of integers",
        "false" => "Return an unsuccessful exit status",
        "file" => "Identify file formats from their contents",
        "find" => "Search directory trees and apply predicates",
        "fmt" => "Reformat text paragraphs",
        "fold" => "Wrap input lines to a specified width",
        "free" => "Report system memory usage",
        "goblin" => "Inspect ELF, PE, Mach-O, and archive binaries",
        "grep" => "Search text for matching patterns",
        "groups" => "Print group memberships",
        "gzip" => "Compress or decompress gzip data",
        "head" => "Print the beginning of files",
        "hexdump" => "Display file contents in hexadecimal and other formats",
        "host" => "Resolve DNS names and addresses",
        "hostid" => "Print the numeric host identifier",
        "http" => "Make bounded HTTP requests with structured output",
        "hostname" => "Display or set the system hostname",
        "hugetop" => "Report huge page usage by process",
        "id" => "Print user and group identifiers",
        "ifconfig" => "Inspect and configure network interfaces",
        "fsnotifywait" => "Wait for filesystem events with fanotify",
        "fsnotifywatch" => "Collect fanotify event statistics",
        "fuser" => "Identify processes using files, filesystems, or sockets",
        "lsblk" => "List Linux block devices and their relationships",
        "lslocks" => "List Linux file locks",
        "namei" => "Resolve pathname components and symbolic links",
        "pstree" => "Display the Linux process hierarchy",
        "inotifywait" => "Wait for filesystem events",
        "inotifywatch" => "Collect filesystem event statistics",
        "install" => "Copy files while setting attributes",
        "iostat" => "Report CPU and device I/O statistics",
        "ipcalc" => "Calculate IPv4 and IPv6 network parameters",
        "ipcs" => "Report System V IPC resources",
        "route" => "Inspect Linux routing tables (read-only)",
        "join" => "Join lines from files on a common field",
        "jq" => "Process and transform JSON data",
        "kill" => "Send signals to processes",
        "killall" => "Send signals to processes with exact command names",
        "last" => "Show recent login sessions",
        "link" => "Create a hard link to a file",
        "ln" => "Create hard or symbolic links",
        "logname" => "Print the current login name",
        "lsof" => "List open files and their owning processes",
        "lsmod" => "List loaded Linux kernel modules",
        "lspci" => "List PCI devices",
        "lsscsi" => "List SCSI devices",
        "lsusb" => "List USB devices",
        "md5sum" => "Compute and verify MD5 checksums",
        "mkdir" => "Create directories",
        "mkfifo" => "Create named pipes",
        "mknod" => "Create block, character, or FIFO special files",
        "mktemp" => "Create temporary files or directories",
        "modinfo" => "Display Linux kernel module information",
        "more" => "Page through text one screen at a time",
        "mount" => "List, mount, remount, bind, and move filesystems",
        "umount" => "Unmount filesystems",
        "mountpoint" => "Check whether a path is a mount point",
        "mv" => "Move or rename files and directories",
        "nice" => "Run a command with adjusted scheduling priority",
        "nl" => "Number lines from input files",
        "nohup" => "Run a command immune to hangups",
        "nproc" => "Print the number of available processing units",
        "nslookup" => "Query DNS name servers",
        "numfmt" => "Convert numbers to and from human-readable units",
        "od" => "Dump file contents in octal and other formats",
        "paste" => "Merge corresponding lines from files",
        "pathchk" => "Check pathnames for portability and validity",
        "pgrep" => "Find process IDs by name and attributes",
        "pidof" => "Find process IDs by executable name",
        "pidwait" => "Wait for selected processes to exit",
        "ping" | "ping6" => "Test network reachability with ICMP echo requests",
        "pinky" => "Print concise user login information",
        "pkill" => "Send signals to processes selected by name",
        "pmap" => "Report process memory maps",
        "pr" => "Paginate or columnate files for printing",
        "printenv" => "Print environment variables",
        "printf" => "Format and write data",
        "ps" => "Report process status",
        "ptx" => "Produce a permuted index of file contents",
        "pwd" => "Print the current working directory",
        "pwdx" => "Report process working directories",
        "readlink" => "Print resolved symbolic link targets",
        "realpath" => "Resolve paths to canonical absolute form",
        "rm" => "Remove files and directories",
        "rmdir" => "Remove empty directories",
        "sed" => "Transform text streams with editing expressions",
        "seq" => "Print numeric sequences",
        "sha1sum" => "Compute and verify SHA-1 checksums",
        "sha224sum" => "Compute and verify SHA-224 checksums",
        "sha256sum" => "Compute and verify SHA-256 checksums",
        "sha384sum" => "Compute and verify SHA-384 checksums",
        "sha512sum" => "Compute and verify SHA-512 checksums",
        "shred" => "Overwrite files to obscure their contents",
        "shuf" => "Randomly permute input lines",
        "skill" => "Send signals to processes selected interactively",
        "slabtop" => "Display Linux kernel slab cache usage",
        "sleep" => "Delay execution for a duration",
        "snice" => "Adjust scheduling priority for selected processes",
        "sort" => "Sort lines of text",
        "split" => "Split files into pieces",
        "sshd" => "Serve certificate-authenticated SSH and SFTP sessions",
        "stat" => "Display file or filesystem status",
        "strings" => "Extract printable strings from files",
        "stty" => "Inspect and change terminal settings",
        "sum" => "Compute file checksums and block counts",
        "sync" => "Flush buffered filesystem data",
        "sysctl" => "Inspect and modify kernel parameters",
        "tac" => "Concatenate files in reverse line order",
        "tail" => "Print the end of files",
        "tar" => "Create, inspect, and extract tar archives",
        "tee" => "Copy standard input to files and standard output",
        "timeout" => "Run a command with a time limit",
        "tload" => "Display a terminal graph of system load",
        "top" => "Display live process and system statistics",
        "touch" => "Update timestamps or create empty files",
        "tr" => "Translate or delete characters",
        "traceroute" | "traceroute6" => "Trace the network path to a host",
        "tree" => "Display directory trees",
        "true" => "Return a successful exit status",
        "truncate" => "Shrink or extend files to a specified size",
        "tsort" => "Topologically sort dependency pairs",
        "tty" => "Print the terminal connected to standard input",
        "uname" => "Print system information",
        "unexpand" => "Convert spaces to tabs",
        "uniq" => "Report or remove adjacent duplicate lines",
        "unlink" => "Remove one filesystem name",
        "unxz" | "xz" | "xzcat" => "Compress or decompress xz data",
        "zstd" => "Compress or decompress Zstandard data",
        "uptime" => "Report system uptime and load averages",
        "users" => "Print logged-in user names",
        "vmstat" => "Report virtual memory statistics",
        "w" => "Show logged-in users and their processes",
        "watch" => "Run a command repeatedly and display its output",
        "wc" => "Count lines, words, and bytes",
        "which" => "Locate executables resolved through PATH",
        "who" => "Show logged-in users",
        "whoami" => "Print the effective user name",
        "xargs" => "Build and run commands from standard input",
        "yes" => "Repeat a string until interrupted",
        _ => panic!("bundled command '{name}' is missing a synopsis"),
    }
}

struct RuntimeAlias {
    entry: BundledFn,
    argv: Vec<OsString>,
    help: &'static [&'static str],
}

static ALIASES: OnceLock<HashMap<String, RuntimeAlias>> = OnceLock::new();
static COMMAND_METADATA: OnceLock<HashMap<String, CommandMetadata>> = OnceLock::new();
static COMMAND_INFO: OnceLock<Vec<CommandInfo>> = OnceLock::new();

fn metadata() -> &'static HashMap<String, CommandMetadata> {
    COMMAND_METADATA
        .get()
        .expect("command metadata is initialized with the registry")
}

fn installed_commands() -> &'static HashMap<String, BundledCommand> {
    brush_shell::bundled::registry().expect("applet registry is installed")
}

pub(crate) fn command_info() -> &'static [CommandInfo] {
    COMMAND_INFO.get_or_init(|| {
        let metadata = metadata();
        let mut info: Vec<_> = installed_commands()
            .keys()
            .map(|name| match metadata.get(name) {
                Some(CommandMetadata::Store {
                    canonical_name,
                    category,
                    synopsis,
                }) => CommandInfo {
                    name: name.clone(),
                    canonical_name: canonical_name.as_ref().unwrap_or(name).clone(),
                    source: CommandSource::Store,
                    category: category.clone(),
                    alias_of: canonical_name.clone(),
                    synopsis: synopsis
                        .clone()
                        .unwrap_or_else(|| format!("Run the {name} AXE Store tool")),
                },
                bundled => {
                    let (canonical_name, alias_of, synopsis) = match bundled {
                        Some(CommandMetadata::Bundled {
                            canonical_name,
                            alias_of,
                            synopsis,
                        }) => (canonical_name.unwrap_or(name), *alias_of, *synopsis),
                        _ => (name.as_str(), None, None),
                    };
                    CommandInfo {
                        name: name.clone(),
                        canonical_name: canonical_name.to_owned(),
                        source: CommandSource::Bundled,
                        category: bundled_category(canonical_name).to_owned(),
                        alias_of: alias_of.map(str::to_owned),
                        synopsis: synopsis
                            .unwrap_or_else(|| bundled_synopsis(canonical_name))
                            .to_owned(),
                    }
                }
            })
            .collect();
        info.sort_unstable_by(|left, right| left.name.cmp(&right.name));
        info
    })
}

pub fn build(
    mode: BuildMode,
    preferred_local: Option<&str>,
    store_mode: StoreMode,
) -> Result<Registry, String> {
    let mut commands = RegistryBuilder::default();
    commands.insert_bundled(
        "commands",
        Some("List commands available through AXE"),
        crate::applets::commands as BundledFn,
    );
    commands.insert_builtin_bundled(
        "doctor",
        "Diagnose the current AXE runtime, shell, isolation, and restrictions",
        crate::applets::doctor as BundledFn,
        crate::applets::doctor_builtin,
    );
    commands.extend_bundled(brush_coreutils_builtins::bundled_commands());
    commands.extend_bundled(crate::applets::admin_coreutils::commands());
    commands.insert_bundled("awk", None, crate::applets::awk as BundledFn);
    commands.insert_bundled("grep", None, crate::applets::grep as BundledFn);
    commands.insert_bundled("sed", None, crate::applets::sed as BundledFn);
    {
        commands.insert_bundled("find", None, crate::applets::find as BundledFn);
        commands.insert_bundled("xargs", None, crate::applets::xargs as BundledFn);
    }
    {
        commands.insert_bundled("diff", None, crate::applets::diff as BundledFn);
        commands.insert_bundled("cmp", None, crate::applets::cmp as BundledFn);
        commands.insert_bundled("sdiff", None, crate::applets::sdiff as BundledFn);
    }
    commands.insert_bundled("file", None, crate::applets::file as BundledFn);
    commands.insert_bundled("goblin", None, crate::applets::goblin as BundledFn);
    commands.insert_bundled("jq", None, crate::applets::jq as BundledFn);
    commands.insert_bundled("strings", None, crate::applets::strings as BundledFn);
    commands.insert_bundled("tar", None, crate::applets::tar as BundledFn);
    commands.insert_bundled("gzip", None, crate::applets::gzip as BundledFn);
    {
        for name in ["bzip2", "bunzip2", "bzcat"] {
            commands.insert_bundled(name, None, crate::applets::bzip2 as BundledFn);
        }
        for name in ["xz", "unxz", "xzcat"] {
            commands.insert_bundled(name, None, crate::applets::xz as BundledFn);
        }
        commands.insert_bundled("zstd", None, crate::applets::zstd as BundledFn);
    }
    commands.insert_bundled("http", None, crate::applets::http as BundledFn);
    #[cfg(target_os = "linux")]
    commands.extend_bundled(crate::applets::linux_storage::commands());
    #[cfg(target_os = "linux")]
    commands.extend_bundled(crate::applets::linux_inspect::commands());
    #[cfg(target_os = "linux")]
    commands.extend_bundled(crate::applets::linux_diagnostics::commands());
    #[cfg(target_os = "linux")]
    {
        commands.insert_bundled("host", None, crate::applets::host as BundledFn);
        commands.insert_bundled("nslookup", None, crate::applets::nslookup as BundledFn);
        commands.insert_bundled("ping", None, crate::applets::ping as BundledFn);
        commands.insert_bundled("ping6", None, crate::applets::ping6 as BundledFn);
        commands.insert_bundled("traceroute", None, crate::applets::traceroute as BundledFn);
        commands.insert_bundled(
            "traceroute6",
            None,
            crate::applets::traceroute6 as BundledFn,
        );
        commands.extend_bundled(crate::applets::linux_network::commands());
    }
    #[cfg(target_os = "linux")]
    {
        commands.insert_bundled(
            "fsnotifywait",
            None,
            crate::applets::fsnotifywait as BundledFn,
        );
        commands.insert_bundled(
            "fsnotifywatch",
            None,
            crate::applets::fsnotifywatch as BundledFn,
        );
        commands.insert_bundled(
            "inotifywait",
            None,
            crate::applets::inotifywait as BundledFn,
        );
        commands.insert_bundled(
            "inotifywatch",
            None,
            crate::applets::inotifywatch as BundledFn,
        );
    }
    #[cfg(target_os = "linux")]
    commands.extend_bundled([
        ("free".into(), crate::applets::free as BundledFn),
        ("hugetop".into(), crate::applets::hugetop as BundledFn),
        ("killall".into(), crate::applets::killall as BundledFn),
        ("pgrep".into(), crate::applets::pgrep as BundledFn),
        ("pidof".into(), crate::applets::pidof as BundledFn),
        ("pidwait".into(), crate::applets::pidwait as BundledFn),
        ("pkill".into(), crate::applets::pkill as BundledFn),
        ("pmap".into(), crate::applets::pmap as BundledFn),
        ("ps".into(), crate::applets::ps as BundledFn),
        ("pwdx".into(), crate::applets::pwdx as BundledFn),
        ("skill".into(), crate::applets::skill as BundledFn),
        ("slabtop".into(), crate::applets::slabtop as BundledFn),
        ("snice".into(), crate::applets::snice as BundledFn),
        ("sysctl".into(), crate::applets::sysctl as BundledFn),
        ("tload".into(), crate::applets::tload as BundledFn),
        ("top".into(), crate::applets::top as BundledFn),
        ("vmstat".into(), crate::applets::vmstat as BundledFn),
        ("w".into(), crate::applets::w as BundledFn),
        ("watch".into(), crate::applets::watch as BundledFn),
    ]);
    commands.extend_bundled(crate::applets::util_linux::commands());
    commands.insert_bundled("tree", None, crate::applets::tree as BundledFn);
    commands.insert_bundled("which", None, crate::applets::which as BundledFn);
    commands.insert_bundled("sshd", None, crate::applets::sshd as BundledFn);
    commands.insert_bundled(
        "vzik",
        Some("Collect bounded host and container evidence as JSONL"),
        crate::applets::vzik as BundledFn,
    );

    crate::ondemand::register_controls(&mut commands);

    let mut aliases = HashMap::with_capacity(crate::embedded::INPUTS.aliases.len());
    for alias in crate::embedded::INPUTS.aliases {
        let name = alias.name;
        if commands.contains_key(name) {
            return Err(format!("alias '{name}' duplicates an applet"));
        }
        let target = alias.argv[0];
        let entry = commands
            .entry(target)
            .ok_or_else(|| format!("alias '{name}' targets unknown applet '{target}'"))?;
        aliases.insert(
            name.to_owned(),
            RuntimeAlias {
                entry,
                argv: alias.argv.iter().map(OsString::from).collect(),
                help: alias.help,
            },
        );
        commands.insert_alias(name, target, alias.synopsis);
    }
    ALIASES
        .set(aliases)
        .map_err(|_| "applet registry was built more than once".to_string())?;

    let store_info = if store_mode == StoreMode::Off {
        StoreInfo::Disabled
    } else {
        let local = preferred_local.filter(|name| commands.contains_key(name));
        let canonical = local.map(|name| commands.canonical_name(name));
        if canonical.is_some_and(|name| !matches!(name, "commands" | "sshd")) {
            StoreInfo::Disabled
        } else {
            let mode = if canonical == Some("sshd") {
                BuildMode::CacheOnly
            } else {
                mode
            };
            crate::ondemand::register(&mut commands, mode)?
        }
    };
    let blocking_index_error = store_info.blocking_error();
    COMMAND_METADATA
        .set(commands.metadata)
        .map_err(|_| "command metadata was built more than once".to_string())?;

    Ok(Registry {
        commands: commands.commands,
        blocking_index_error,
    })
}

/// Reports whether `name` is in the registry installed into Brush.
pub(crate) fn is_installed(name: &str) -> bool {
    brush_shell::bundled::registry().is_some_and(|commands| commands.contains_key(name))
}

fn alias_entry(args: Vec<OsString>) -> i32 {
    let Some(name) = args.first().and_then(|value| value.to_str()) else {
        eprintln!("axe: alias name is not valid UTF-8");
        return 127;
    };
    let Some(alias) = ALIASES.get().and_then(|aliases| aliases.get(name)) else {
        eprintln!("axe: unknown alias: {name}");
        return 127;
    };
    if !alias.help.is_empty()
        && args.len() == 2
        && (args[1] == OsStr::new("--help") || args[1] == OsStr::new("-h"))
    {
        for line in alias.help {
            println!("{line}");
        }
        return 0;
    }
    let mut argv = Vec::with_capacity(alias.argv.len() + args.len().saturating_sub(1));
    argv.extend(alias.argv.iter().cloned());
    argv.extend(args.into_iter().skip(1));
    (alias.entry)(argv)
}
