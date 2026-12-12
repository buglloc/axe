# procutils-w patches

Source: the `procutils-w` 0.2.0 crate from crates.io, upstream revision
`5daf44943ecf490b6912abe9d10863c6b6f4d147` (`.cargo_vcs_info.json`, path
`tools/w`).

- Treat a missing utmp file as an empty session list, as procps does on systems
  without utmp, instead of failing before printing the header.
- Print the column header in the requested header mode and return success for an
  empty session list.
- Match procps field widths and spacing for `USER`, `TTY`, `FROM`, `LOGIN@`,
  `IDLE`, `JCPU`, `PCPU`, and `WHAT`, truncating long tty names to eight cells.
- Use Jiff for the local header and login times. Choose the login format by
  local calendar date and elapsed seconds, including across daylight saving changes.
- `-c` and `PROCPS_CONTAINER` report elapsed time since PID 1 started, using
  `CLOCK_BOOTTIME`. `-t` groups processes by terminal even without utmp.
  Login mode selects the newest eligible foreground group member; `-u`
  removes the real/effective UID check. Stale login records have no row.
- Match procps 4.0.7's `-f`/`-i` ordering, PID prefixes, interval formats,
  and command width. Read the recorded IP address rather than querying DNS.
  Parse the Linux utmp file layout independently of musl's x86-64 `utmpx`.
- Read process fields relative to an open proc directory. Non-UTF-8 names
  and command arguments do not hide otherwise readable processes.
- Keep a standalone manifest without the upstream workspace test harness and
  package metadata; AXE owns dependency resolution.

Reference: [procps-ng 4.0.7 w](https://gitlab.com/procps-ng/procps/-/blob/v4.0.7/src/w.c)
and [uptime](https://gitlab.com/procps-ng/procps/-/blob/v4.0.7/library/uptime.c).
These compatibility changes are upstreamable; AXE does not link to logind.

AXE consumer regressions are in `crates/axe/tests/procutils_compat.rs`.
