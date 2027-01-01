# Commands and command resolution

Use an installed `axe` binary to inspect bundled applets and the configured Store:

```bash
axe --list
axe commands
axe commands ps
axe doctor --json
```

`commands` returns a versioned JSON inventory. `availability` is `local`, `on_demand`, or `blocked`; `local_path` is the published applet path, if one exists. Use the shell's `type`, `command`, and `command -v` builtins to inspect aliases, functions, and builtins.

Bundled and Store commands use the same set of categories. Each command has
one primary `category` based on its purpose, and aliases inherit their
target's category. The `source` field tells you whether a command is
bundled or comes from the Store.

## Command resolution

Within the shell, resolution follows this order:

```text
alias/function → shell builtin → bundled applet → AXE Store → PATH
```

Bundled applets take precedence over AXE Store and `PATH`. Commands not
registered by AXE use normal `PATH` lookup. For a Store command, AXE tries a
matching host executable only if delivery is temporarily unsuccessful or
unavailable. It skips its own applet bridge and executable. If no host
executable is usable, the command exits with status 126. Signature, digest,
schema, TLS, integrity, and configuration failures also exit with status
126, without falling back to `PATH`. An unresolved command exits with status 127.

On Unix, asynchronous shell work runs in a child process and `$!` is its PID,
including for functions, builtins, compound commands, and pipelines. The child
inherits the shell's non-exported variables and open file descriptors. `$$`
retains the parent shell PID while `BASHPID` identifies the child shell process.
Use `wait "$!"` to collect its status. A pipeline publishes the PID of its
last stage; `coproc NAME` publishes the same PID in `NAME_PID` and `$!`.
Job specifications such as `%1` remain valid operands for `fg`, `kill`, and
`wait`. `wait -n -p finished` waits for one job, stores its PID
in `finished`, and returns its status. With no eligible jobs it returns 127
and leaves `finished` unset.

`disown` removes a job from the shell's table without stopping it. For a
native process that must stay listed, `disown -h` instead exempts it from
the SIGHUP sent when an interactive login shell exits with `huponexit` set.

A pipeline stage or background list running in a subshell returns only its exit status to the parent. `exit`, `return`, `break`, and expansion or builtin errors end that subshell alone; `errexit` and `pipefail` still determine how the parent handles a failing status. With `lastpipe` enabled, control flow in a final stage running in the parent applies to the parent.

Call a bundled applet by name, explicitly with `--applet`, or from an AXE shell:

```bash
axe jq -- -n '{ok: true}'
axe --applet jq -- -n '{ok: true}'
axe -c 'jq -n "{ok: true}"; vzik capabilities'
```

The first `--` after an applet name belongs to AXE. To pass an option terminator to the applet itself, use two: `axe tree -- -- -h` lists a path named `-h`. Applet symlinks and commands inside an AXE shell use the applet's ordinary argument syntax.

A symlink named after a bundled applet also runs that applet; for example, a link named `jq` to the installed `axe` binary runs the bundled `jq`. Inside the AXE shell, no `axe` prefix is needed. AXE-managed shells and SSH exec sessions export `AXE=true`.

AXE sets up the applet PATH bridge on a best-effort basis. Bundled commands
still resolve without it. See [Runtime survivability](runtime-survivability.md)
for child execution and what happens if the executable is removed, and
[AXE Store](store.md) for Store storage and delivery.

When `axe SCRIPT` cannot open the script, it exits with status 127 if the
file is missing and 126 for other open failures, such as a directory or a permission error.
Shell arguments must be UTF-8; an invalid argument exits with status 2
before the script runs. On Unix, inherited environment entries with a
non-UTF-8 name or value are omitted from the shell environment. Direct
applet invocations receive the original argument bytes.

## Interactive prompt

The default `PS1` is `\n[axe] \u@\H:\w\n\$ `: a blank line separating the
prompt from command output, the user and full hostname, the current directory,
then a new line and `$` for a regular user or `#` for root. The blank line
appears even before the first prompt. The executable's filename does not
affect the prompt.

Prompt date escapes and `HISTTIMEFORMAT` use the time zone AXE starts with.
To choose another zone, set `TZ` before launching AXE; changing it inside the
shell does not affect these formats.

AXE does not automatically load `~/.bashrc` or `~/.brushrc`. An inherited
`PS1`, including an empty value, still takes precedence over the default.
`--rcfile` is also ignored because AXE supplies `--norc`. A login shell
(`axe -l`) may still load `~/.bash_profile`, `~/.bash_login`, or `~/.profile`;
an explicit `source` from those files can load other files.

You can still pass `--norc` and `--noprofile` explicitly. `--noenv` ignores
inherited environment variables; it is separate from AXE's default startup
policy.

## Bundled commands

Bundled commands are built into `axe`; Store commands are signed artifacts
downloaded on demand. A Store command can appear in the inventory even if
its download is unreachable.

Brush builtins handle shell state, jobs, history, completion, and
POSIX/Bash-style control flow. Applets such as `cp`, `sort`, and `date` use
[uutils coreutils 0.13.0](https://github.com/uutils/coreutils/releases/tag/0.13.0)
with AXE compatibility patches where needed. The table groups bundled
applets by purpose.

| Category | Bundled commands |
| --- | --- |
| `files` — Files & search | `basename`, `cp`, `dir`, `dirname`, `find`, `fsnotifywait`, `fsnotifywatch`, `inotifywait`, `inotifywatch`, `install`, `link`, `ln`, `ls`, `mkdir`, `mkfifo`, `mknod`, `mktemp`, `mv`, `namei`, `pathchk`, `pwd`, `readlink`, `realpath`, `rm`, `rmdir`, `stat`, `touch`, `tree`, `truncate`, `unlink`, `vdir` |
| `text` — Text & data | `awk`, `b2sum`, `base32`, `base64`, `basenc`, `cat`, `cksum`, `cmp`, `comm`, `csplit`, `cut`, `diff`, `expand`, `factor`, `fmt`, `fold`, `grep`, `egrep`, `fgrep`, `rgrep`, `head`, `hexdump`, `hd`, `join`, `jq`, `md5sum`, `nl`, `numfmt`, `od`, `paste`, `pr`, `ptx`, `sdiff`, `sed`, `seq`, `sha1sum`, `sha224sum`, `sha256sum`, `sha384sum`, `sha512sum`, `shuf`, `sort`, `split`, `sum`, `tac`, `tail`, `tee`, `tr`, `tsort`, `unexpand`, `uniq`, `wc` |
| `archives` — Archives & compression | `tar`, `gzip`, `gunzip`, `zcat`, `gzcat`, `bzip2`, `bunzip2`, `bzcat`, `xz`, `unxz`, `xzcat`, `zstd` |
| `storage` — Storage & backup | `blkid`, `blockdev`, `dd`, `df`, `du`, `iostat`, `lsblk`, `lslocks`, `mount`, `mountpoint`, `sync`, `umount` |
| `process` — Processes | `hugetop`, `fuser`, `kill`, `killall`, `lsof`, `nice`, `nohup`, `pgrep`, `pidof`, `pidwait`, `pkill`, `pmap`, `ps`, `pstree`, `pwdx`, `skill`, `snice`, `timeout`, `top`, `watch`, `xargs` |
| `system` — Host & system | `arch`, `date`, `dmesg`, `free`, `hostid`, `hostname`, `dnsdomainname`, `ipcs`, `last`, `logname`, `lsmod`, `lspci`, `lsscsi`, `lsusb`, `modinfo`, `nproc`, `pinky`, `slabtop`, `sysctl`, `tload`, `uname`, `uptime`, `users`, `vmstat`, `vzik`, `w`, `who` |
| `network` — Network & remote access | `arp`, `host`, `http`, `ifconfig`, `ipcalc`, `nslookup`, `ping`, `ping6`, `route`, `traceroute`, `traceroute6` |
| `containers` — Containers & orchestration | `chroot` |
| `debugging` — Debugging & binary analysis | `file`, `goblin`, `strings` |
| `security` — Security & permissions | `chgrp`, `chmod`, `chown`, `groups`, `id`, `shred`, `whoami` |
| `terminal` — Shell & terminal | `[`, `dircolors`, `echo`, `env`, `expr`, `false`, `more`, `printenv`, `printf`, `sleep`, `stty`, `test`, `true`, `tty`, `which`, `yes` |
| `runtime` — Runtimes | Store only; see [Store inventory](store.md#package-inventory) |
| `axe` — AXE | `commands`, `doctor`, `clean-tools`, `refresh-tools`, `sshd` |

For the bundled HTTP applet, see [HTTP requests](http.md).

For `sshd` forwarding, environment policy (`--accept-env`), PTYs, signals, and SFTP extensions, see [SSH server and relay](ssh-relay.md).

For passive host context and targeted evidence, see [Vzik](vzik.md).

## Following logs

`tail -f FILE` follows the open file descriptor. Appends remain visible through
symbolic links, hard links, and file bind mounts, and after the file is renamed
or unlinked. Replacing the pathname does not switch the descriptor to the new
file. `tail -f < FILE` also follows a regular file supplied on standard input;
standard input from a pipe is read to EOF without waiting for later writers.

Use `tail -F FILE` to follow a pathname across log rotation. It follows symbolic
links to their current targets and retries when the pathname or target is
temporarily missing. For a rotating symlink such as `server.log` pointing to
`server.log.YYYY-MM-DD`, use `-F`, not `-f`.

## Linux diagnostics

`namei`, `fuser`, `lslocks`, `pstree`, and `lsblk` are Linux-only bundled
applets. They see only the processes, mounts, and devices that the current
namespace exposes and the caller may read.

`dmesg --since` and `--until` select messages strictly between the bounds.
Use `-5m` for five minutes ago or `today` for local midnight. A Unix timestamp
of zero disables that bound, as in util-linux. `dmesg` and `last` also accept
ISO timestamps with an explicit UTC offset.

`last` treats a later login on the same terminal as the end of the earlier
session. Without a closing record, it checks the current system for evidence
of a live login. This also applies to files read with `last -f`, so a log
copied from another host cannot establish which users are still logged in there.

The compatibility baseline is util-linux 2.41.2 for `namei`, `lslocks`, and
`lsblk`, and psmisc 23.7 for `fuser` and `pstree`. `fuser` keeps process IDs on
stdout and sends labels, verbose rows, and diagnostics to stderr. It supports
the upstream signal and write-filter options; `-k` never signals AXE itself.
`lslocks` emits `{"locks": [...]}` for JSON output. `lsblk` emits
`{"blockdevices": [...]}` and returns 32 when all explicit device operands are
missing, or 64 when only some are missing.

`pstree`, `fuser`, `lslocks`, and the `lsof` command field escape process
names, thread names, and `pstree -a` arguments the same way in every locale:
printable ASCII as is, `\` doubled, and every other byte, including UTF-8, as
`\ooo`. This matches psmisc `pstree`; psmisc `fuser`, util-linux `lslocks`, and
`lsof` escape such bytes differently. `lsof` file names keep the `lsof`
escaping. `pstree -a` prints arguments after `comm`, without `argv[0]`.

## Filters and paths

`sed` preserves input and script bytes, including invalid UTF-8, in stream and
in-place operation. `y` is byte-oriented in single-byte locales and
character-oriented in UTF-8 locales; the C library, not the locale variable
name, decides which applies. In-place edits replace the file only after the
input has been read and the output written; `-i[SUFFIX]` accepts clustered
options and byte-oriented backup suffixes. `w` targets are created and
truncated once at startup, and `addr1,+N`/`addr1,~N` ranges are supported.
In-place edits keep ordinary and sticky mode bits but clear set-ID bits. Script
and missing-input errors exit with status 2; runtime stream or in-place I/O
failures exit with status 4.

`awk` preserves bytes in records, string values and file operands. Its program
source must be UTF-8. `strtonum` accepts signed IEEE special-value strings such
as `+inf` and `+nan`. Fatal input errors exit with status 2; stdout write or
flush failures exit with status 1.
`RT` contains the matched input record separator, including separators read by
`getline`, and is empty when a final record ends at EOF without a separator.

Field counts and field indices are limited to 10,000,000; negative, non-finite,
or larger values are fatal runtime errors with status 2.

`jq` keeps its state across input files. `input_filename` is the current
input file, `<stdin>` for standard input, and `null` before input is consumed in
null-input mode. JSON input uses jq-compatible number spellings, invalid UTF-8 is
replaced with U+FFFD, and output is valid JSON. `--tab`, `--indent`, `--seq`,
`--raw-output0`, `--jsonargs`, and `$__loc__` are supported; `halt_error` keeps
string payloads raw and terminates non-string JSON payloads with a newline.
`--stream` reads path/value and container-end events without building the input
document; `--stream-errors` emits parse errors as events. `--unbuffered` flushes
each output value. AXE does not provide `fromstream`, `truncate_stream`, or
`tostream`.
Sequence mode ignores bytes before the first record separator and discards a
final numeric record without a terminator, which may have been truncated.

`diff` compares lines; `-d`/`--minimal` produces a minimal diff. It supports
normal, unified (`-u`/`-U`), context (`-c`/`-C`),
ed (`-e`), side-by-side (`-y`), and `--horizon-lines`, locale-aware case folding,
whitespace modes (`-i`, `-w`, `-b`, `-E`, `-Z`), `-B`, `-I`,
`--strip-trailing-cr`, labels, directory recursion, and
`--unidirectional-new-file`. Side-by-side widths count bytes in the C locale
and locale display columns in UTF-8 locales. `-x`, `-X`, `-D`, `-F`, `-l`, `-p`,
`-H`, `--color`, and custom line-format options are rejected.
`sdiff` prints side-by-side output and merges interactively with `-o FILE`.
Without `-a`, `sdiff` reports differing binary inputs on stdout and exits
with status 1. Identical binary inputs produce no output. As with GNU `sdiff`,
the merge output for binary inputs is empty unless `-a` forces text handling.
`diff`, `cmp`, and `sdiff` distinguish differences or merge decisions from
input errors. `diff -I` accepts byte-oriented BRE patterns with backreferences;
matching does not emulate locale-sensitive collation or equivalence classes.

NUL-delimited pathname output from `find -print0` and `grep -lZ` preserves Unix
filename bytes. `stat` filename formats and `which` PATH lookup also preserve
those bytes. `which` does not parse shell aliases or functions.

`find -printf` and `-fprintf` emit pathname directives byte-for-byte on Unix,
including invalid UTF-8, and `-regex`/`-iregex` accept byte-oriented operands.
Unknown time suffixes print literally (`%TQ` prints `%Q`). For access,
change and modification times, AXE also accepts `f` for nanoseconds, `q`
for the quarter and `v` for a date such as ` 3-Nov-2024`.
Output write failures report an error and return status 1. `xargs` supports
GNU logical EOF options `-E`, legacy `-e`, and `--eof`; the marker is ignored
with `-0` and `-d`.
If quoted input is malformed, `xargs` runs commands with the preceding
complete arguments before reporting failure. `-L` and `-I` keep incomplete
logical records together. Quoted-input mode warns about NUL bytes and passes
only the part of each argument before its first NUL. Use `-0` for
NUL-separated pathnames.

`tree -h` prints compact human-readable sizes before names, for example
`[4.9K]  big`. It accepts clustered and repeated flags; `--help` prints help.
Repeat `-P` or `-I` to include or exclude multiple globs, or join alternatives
with `|` inside quotes. `-I 'src/target|*.log'` skips `src/target` relative to
the listing root and `.log` files at any depth. `--matchdirs` includes files
directly inside directories matching `-P`; `--highlight` underlines direct
matches unless `-n` is set. These filters also work with `--fromfile`.
On disk, `--gitignore` applies `.gitignore` and `.ignore` in each directory.
With `TERM` set, `tree` reads `TREE_COLORS` before `LS_COLORS`. Use `-C` to
force colors even in a pipe, or `-n` or a nonempty `NO_COLOR` to disable
automatic colors. Explicit `-C` takes precedence.
`-N` prints pathname bytes as-is; `-q` replaces non-printable characters with
`?` in UTF-8 locales. JSON (`-J`), following directory symlinks (`-l`), and
`--charset` are not supported.

`rm -r link/` follows a directory symlink named as an operand, empties its target,
and leaves both the link and target directory in place, matching GNU. Without
the trailing slash, `rm` removes the link instead. Links encountered inside a
directory are never traversed. `-f` suppresses the final ENOTDIR for `link/`.

`mkdir -m` preserves all requested permission and special bits, including
sticky, set-user-ID and set-group-ID bits. With `-p`, only newly created
ancestors use the parent policy; the final directory receives the requested
mode.
`hexdump` and its `hd` alias (`hexdump -C`) are bundled on Linux and Darwin.
Both can skip bytes with `-s` even when reading from a pipe. They do not
implement the custom format languages of `-e` and `-f`.

`file` uses bounded content heuristics, not the complete libmagic database. It
samples at most 64 KiB from a regular file but reads all of stdin to detect
JSON there. ELF descriptions include the header class, byte order, machine,
link mode, ABI note, build ID, debug information, and symbol-table stripping
when that information is available. `file` supports `-E`, `-N`,
`--mime-encoding`, and `-h`/`--no-dereference`, but not `-F` or `-k`. It reports
empty regular files as `inode/x-empty` and empty stdin as
`application/x-empty`. It recognizes valid JSON scalars as JSON. AXE's
`strings` adds JSON output but does not support `strings --unicode`.
Wide `strings` encodings use printable ASCII units; `-w` also preserves
whitespace controls, including vertical tabs.
For single-byte plain text on stdin, `strings` streams each run once it reaches
the requested minimum length; JSON output buffers a complete string per record.

Base32/Base64 decoders ignore line feeds, but carriage returns require
`--ignore-garbage`. `basenc --base64url -d` accepts unpadded final groups.

## Archives and compression

The bundled `zstd` keeps input files by default. It supports compression and
decompression (`-d`), stdout (`-c`), explicit output (`-o FILE`), integrity checks
(`-t`), overwrite (`-f`), input removal (`--rm`), levels 1–19, `--ultra` levels
20–22, `--fast[=N]`, and worker counts (`-T N`; zero selects available CPUs).
Compression includes a checksum; decompression accepts concatenated frames.
On success, `-t` reports the decoded byte count on stderr unless quiet mode is
enabled. `-l`/`--list` reports frame counts, sizes, and whether checksums are
present, without decompressing payloads. It includes concatenated and
skippable frames and requires file operands rather than stdin. Listing
checks structure, not payload integrity or checksum validity. Use `-t` to
check integrity.
`zstd -dcf` copies non-frame plaintext to stdout, including a plaintext tail
after complete frames. Recognized corrupt frame headers remain errors.

File-to-file compression and decompression replace the destination only on
success, so a failed decode leaves an existing destination intact. This does not
protect a file truncated by shell stdout redirection. ACL, extended-attribute
and ownership preservation are not promised.
After a failed decode, the amount of partial stdout can differ from the original
codec; always check the exit status.

`gzip -dcf` copies non-gzip input to stdout. Force mode does not rename plain
files during file-to-file decompression, and `-l` still requires gzip data.
`-S SUF`/`--suffix=SUF` selects an additional compressed-file suffix (and the
suffix used for compression); `-r`/`--recursive` processes directory trees for
gzip and XZ. Empty suffixes and suffixes containing `/` are rejected.
Concatenated members are decoded in order; trailing non-gzip bytes produce status
2 unless force-to-stdout mode copies them. XZ plaintext passthrough requires
explicit stdout mode (`-c` or a cat alias), not merely stdin's default output.
With force and stdout, `bzip2` copies plaintext stdin even in cases where the
reference implementation prints nothing.
File-to-file outputs preserve source ownership when the operating system permits
it; ACL and extended-attribute preservation are not promised. Unsupported
options include bzip2 `-s`/`-T` and XZ `-e`/`--check`/`--single-stream`;
these are rejected, not silently ignored.

`tar` accepts old-style clusters such as `tar cfz archive.tgz directory`;
argument-taking options consume following words, and `-C` is positional.
`-T FILE`/`--files-from=FILE` adds byte-exact names from a newline-delimited list;
`--null` switches lists to NUL delimiters. List entries may include `-C DIR`
or `--directory=DIR` directives, and files-from operands combine with positional
members and `--exclude`.
`tar` lists entries as it reads them. `--strip-components=N` affects
extraction, not listing. Extraction checks member paths, parent directories
and hardlink targets against the destination. `tar` exits with status 2 if
requested members are missing. With `--keep-old-files`, `tar` continues
processing independent entries after a collision and leaves the metadata of
existing directories unchanged.

Tar creation defaults to GNU headers. `--format=gnu|ustar|posix|pax` selects
the output format; `posix` and `pax` use PAX extensions for names and metadata
that do not fit USTAR fields. USTAR creation rejects unrepresentable fields
instead of truncating them or adding GNU extensions. Reading accepts GNU,
USTAR and PAX metadata. `-a`, `-h`, `--wildcards`, `--zstd`, and `-m`/`--touch`
are supported. Globs operate on bytes with ASCII character classes, not locale
collation.

GNU-format archives record pre-epoch modification times incorrectly. PAX
creation preserves negative and fractional times.

## Storage reports

`df` supports `-m`, `--output`, and `--type=TYPE`. Without `-a`, it selects one representative mount for each device, including bind aliases. Block-size options follow command-line order.

`blkid -l -t NAME=value` prints the first match; `-L LABEL` and `-U UUID` print
only the matching device path. Tokens are case-sensitive. `-p` includes
filesystem version metadata; an ambiguous low-level probe exits with status 8.
LUKS1 detection requires a complete probe-readable header and rejects
truncated images.
Partition-table metadata is separate from filesystem type detection. A matching
magic number alone does not identify a truncated or structurally invalid image.
These are identity probes, not complete filesystem consistency checks.

`blockdev --report` accepts an optional device list. If you omit the list,
`--report` must be the first argument. In that case it reads
`/proc/partitions`, skips zero-capacity entries, and continues quietly after
device errors. An empty list succeeds, but any device failure makes the
report unsuccessful.

`mountpoint PATH` exits with status 0 for a mountpoint, 32 for an existing
non-mountpoint, and 1 when the path cannot be resolved. Linux mount detection
uses `/proc/self/mountinfo`, including bind mounts on the same filesystem.

`inotifywait` and `inotifywatch` use inotify. `fsnotifywait` and
`fsnotifywatch` use fanotify and support `-S`/`--filesystem` and `-M`/`--mount`
scopes. All four are nonrecursive unless `-r` is requested. `@PATH` operands
exclude paths. Recursive monitoring also covers directories created later and
skips inaccessible or vanished subdirectories during setup. Requested event
filters also apply to unmount events where the backend provides them.

## Mounting filesystems

The bundled `mount` follows util-linux `mount(8)`. Without arguments it lists mounts; with `-t`/`-o` it mounts a filesystem. It also supports remount, `--bind`/`--rbind`, `--move`, `--make-*` propagation, single-operand lookup in `/etc/fstab`, `-a` with `-t` and `-O` filters, and `/sbin/mount.<type>` helpers.

A remount changes only the flags you name. Other flags, such as `nosuid`, `nodev`, and the atime mode, keep their current values.

`umount` accepts mountpoints or sources, including explicit `--target` and `--source` operands. `-A`/`--all-targets` requires an operand and selects every mountpoint of that filesystem. `-R` follows the mount-ID graph, including overmount stacks; a failure stops that chain while independent operands are still attempted. `-a` preserves `/` and excludes `proc`, `devfs`, `devpts`, `sysfs`, `rpc_pipefs`, `nfsd`, and `selinuxfs`; `-t` replaces those exclusions. Type (`-t`) and option (`-O`) filters apply to `-a`, not explicit targets.

Unmount options include force (`-f`), lazy detach (`-l`), read-only fallback
(`-r`), fake execution (`--fake`), disabling canonicalization (`-c`),
disabling helpers (`-i`), suppressing missing-target errors (`-q`), and
selecting a mount namespace (`-N PID|PATH`). `--fake` performs no unmount or
read-only remount. Verbose messages (`-v`) go to stderr.

When the filesystem rejects an option, `mount` prints the kernel's message, for example `fsconfig() failed: tmpfs: Unknown parameter 'size2'`. On kernels without the `fsopen` API it falls back to `mount(2)` and prints a generic error.

Image files mount through loop devices. `mount` attaches one for `-o loop`, `loop=/dev/loopN`, `offset=`, or `sizelimit=`, and for any regular file mounted as a block filesystem. The device detaches after the last unmount. If the same file and range is already attached, `mount` reuses that device. It refuses an overlapping range, and it attaches a write-protected file read-only.

Without an explicit filesystem type, `mount` rejects ambiguous filesystem
signatures with status 32 before attempting filesystem mounts or helpers.
If `mount` finds no identifiable signature, it can still fall back to the
kernel. Use `-t` to select a type explicitly.

For `mount`, `-o encryption`, `-N`, `-T`, and `-F` are not supported.

## Process and network compatibility

The Store `ip` command is the iproute2 implementation on Linux. It supports
network inspection and configuration when Store delivery is available.

The bundled `ifconfig`, `arp`, and `route` commands work without
Store delivery. `ifconfig` displays interface configuration, `arp` displays
the kernel's `/proc/net/arp` table with net-tools ATF flags, and `route`
provides read-only routing-table inspection. `route -n` selects numeric
output; `route -A inet` and `route -A inet6` select an address family.
Route mutation, cache-table inspection, and unsupported options are rejected.

`w -t` lists terminals even when there are no utmp login records. As in
procps, terminal mode ignores the optional username. `w -c` measures uptime
from the start of PID 1 in the current PID namespace.
`w -u` lets the foreground command belong to a different user from the login.

The bundled `ps` accepts BSD option clusters such as `aux` and `auxww`. `a` selects processes with a terminal, `x` selects the current user's processes including those without a terminal, and `ax` or `aux` selects all processes visible through `/proc`, including other users' processes without a terminal.

`ps aux`, `ps -ef`, and `ps -p PID` work without `/proc/self` if the corresponding process entries are readable. Plain `ps` and BSD `ps T` need the caller's controlling terminal. If `ps` cannot verify its own entry in `/proc`, these modes report an error rather than use another process's terminal.

`ps -a` selects terminal-attached processes other than session leaders. `T`
adds processes on the caller's terminal. `r` restricts the selection to
running or uninterruptible processes. `-U` selects real UIDs, while `-u` and
`--user` select effective UIDs. These options accept user names, numeric IDs,
and comma- or whitespace-separated lists. Explicit `-p` lists replace broad
selections such as `-e` or `ax`, but add to selections made with UID lists or
`T`.

`ps -f` prints `UID PID PPID C STIME TTY TIME CMD`, with effective-user names and `TIME` in `HH:MM:SS` form. With no matching processes, it prints the headers and exits with status 1. Custom `-o` headers disappear only when every field has an empty label, as in `-o pid=,args=`.

`ps -L`, `-T`, and BSD `H` list threads, including the main thread. `PID` and `TGID` identify the process; `TID`, `LWP`, and `SPID` identify the thread. Memory and `NLWP` describe the process. `-L` adds `LWP` to fixed formats; `-T` adds `SPID`. `-m` or BSD `m` prints each process summary before its threads, with `-` for inapplicable fields. `-p` accepts process IDs, not nonleader thread IDs. With `r`, flat thread modes select active threads; mixed mode selects active processes.

`ps --sort=KEY,-KEY,...` and BSD `k` accept multiple case-sensitive keys: `+` or no prefix means ascending, `-` means descending. Sorting uses values before display rounding or clipping. `%cpu` is lifetime utilization, `%mem` sorts RSS, and `pri` sorts kernel priority. `comm` sorts thread names; `args`, `cmd`, and `command` sort full command lines. Invalid, missing, or repeated sort options exit with status 1. Equal keys retain PID/TID order. Flat thread modes sort threads together; mixed mode keeps each summary before its sorted threads.

```console
axe ps -eL
axe ps -L -p "$PID" -o pid,tid,pcpu,stat,comm --sort=-pcpu
axe ps aux --sort=-rss,pid
axe ps axk-rss,pid
```

Output width comes from `COLUMNS` or the terminal. Redirected output without `COLUMNS` has no screen-width bound, but retains a 128 KiB output-buffer limit. `w` or `-w` widens bounded output to at least 132 columns; two occurrences, including `ww`, `-ww`, or `w -w`, remove the width bound. `--cols`, `--columns`, and `--width` set an explicit width; the last value wins, then `w` options apply. Command fields are clipped without splitting UTF-8; fixed fields and headers survive narrow widths.

`RSS` is in KiB; `%MEM` truncates to one decimal place. `%CPU` is a lifetime average, not recent utilization: it truncates to one decimal below 100%, then prints whole percentages without capping multicore usage. Use interval samples from `top` for recent CPU activity.

Command text supports C and UTF-8 locales. Newlines in command-line arguments become spaces; other control characters become `?`, including terminal escape sequences. Legacy non-UTF-8 character sets are not emulated.

`killall` sends a signal to every process with an exact Linux kernel command name (`comm`, limited to 15 bytes), not a command-line substring or regular expression. The default signal is `TERM`. Supported options are `-s SIGNAL`, `-SIGNAL`, `-NUM`, `-I` for case-insensitive names, `-u USER` for a real-UID filter, `-l` to list signals, `-q`, and `-v`. No match, failed signal delivery or an unknown option exits with status 1; missing names and invalid signals exit with status 2. It does not support signal 0, full-length executable-name matching, process-group signaling, interactive confirmation, waiting, or the regex, age, namespace, and SELinux filters from psmisc `killall`.

`pidof -o '%PPID' NAME` excludes the calling process (usually the shell). `%PPID` also works in comma-separated omission lists, such as `-o '%PPID,1234'`.

`free` reports used memory as `MemTotal - MemAvailable`, with the legacy
free/buffers/cache calculation on kernels without `MemAvailable`. Its columns
use procps-style headings and widths.

`vmstat` uses memory values from `/proc/meminfo`, including reclaimable slab in
cache, and scales swap rates to the selected unit. Its first context-switch rate
is averaged over uptime, so it can differ from procps 4.0.7.
`top` reports processes. `top -b -n 1 -w 80` takes one 80-column snapshot;
`-H` thread view and `-o` ordering are not supported. The first CPU display
is cumulative; later samples use the change
in CPU counters over each interval. `RES` and `%MEM` use resident memory
from `/proc/PID/status`; `SHR` is `RssFile + RssShmem`.
`hugetop` has an AXE interface: `-b` selects batch mode and `-n COUNT`
sets the sample count; it does not emulate procps NUMA, once or human-size modes.
`tload` uses the current terminal, not a TTY pathname operand.

`lsof` lists visible entries for current working directories, roots,
executables, memory-mapped files and file descriptors. Like upstream `lsof`,
it lists each mapped file once, reports deleted mapped files as `DEL`, and
annotates names when the path no longer refers to the mapped file. Unlike
upstream `lsof`, it preserves whitespace within mapped paths. With `-a`, an
entry must match all requested selection classes; otherwise the classes
are combined. For example, `lsof -a -p "$pid" -d 3 -Fpfn` selects descriptor
3 of one process. `lsof` accepts the `-F` fields `p`, `c`, `f`, `n`, `t`, `u`,
`L`, `i`, `D`, `s`, `P`, `a`, `o`, `r` and the NUL terminator selector `0`.
It rejects other fields. `+d` and `+D` match directory entries by device and
inode, so hardlinks match and unlinked files do not. `+D` stays on the same
filesystem and does not follow directory symlinks.
Path selectors accept non-UTF-8 names. An inaccessible named operand produces
a diagnostic and nonzero status even when another operand matches.

`iostat` uses uptime for the first interval and interval deltas thereafter.
Extended `-x` output is limited to device, `await`, `aqu-sz` and `%util` fields;
`-o JSON` is not supported. `lspci` uses visible sysfs entries, not `/proc`
fallback or PCI configuration-space reads; `-mm` and full verbose capabilities
are not supported. `lsscsi` does not implement host, address-filter, NVMe or
transport modes. `ipcs -b` and `--human` are not supported.

`ping` reports reply TTL/hop-limit data from received packets. `traceroute`
matches actual replies and error-queue messages to its probes; unresponsive
hops remain `*`. `host` and `nslookup` report which DNS server responded and
retry truncated UDP replies over TCP.

`ipcalc` supports numeric IPv4/IPv6 information and validation, not DNS, GeoIP,
random-network generation, splitting or deaggregation.

## Compatibility boundaries

Bundled applets are not a universal GNU/Linux drop-in replacement. Supported
standard fields and layouts matter even when their numeric data agrees.
Help/version identity, free-form diagnostics, vendor databases, terminal
wrapping and generic CLI-error statuses can differ. In particular, awk/sed
generic usage failures use status 2; tar CLI failures use 2 rather than GNU 64.
Linux builds report `Linux` for `uname -o`, not `GNU/Linux`.

`logname` does not use `LOGNAME` or `USER` to determine the login identity.
On Linux it looks up the audit login UID in the passwd database. If the login
identity is missing, unset or unresolved, `logname` exits with status 1.
Other targets use the native login lookup.

`printf` floating-point conversion uses the platform's `long double` precision
and range; it is not arbitrary-precision decimal arithmetic. `more` copies
input without a terminal; its interactive layout and `stty -a` wrapping are not
exact replicas of the reference.
`stty -g` preserves active control characters and independent Linux baud rates.
Linux `stty` accepts arbitrary decimal speeds and the GNU `exta`/`extb`
aliases. Other targets accept their standard baud-rate names and reject
unsupported numeric rates.

Some behavior differs from the reference tools: compression preserves
existing output after a failed decode, `strings` reports stdout failures,
and `file` identifies valid JSON scalars as JSON even when libmagic reports
text. Custom commands such as HTTP, Vzik and Goblin retain their own
interfaces. Goblin's JSON path display is not a lossless Unix pathname
transport; see its [output schema](../skills/axe/references/goblin-output-schema.md).
