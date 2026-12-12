# uu_last patches

Source: `uu_last` 0.0.1 from `https://github.com/uutils/util-linux`,
revision `6e305109ff428fd2906357a402ef5e42c8ec13fd` (source path
`src/uu/last`).

- Use AXE's `uucore` 0.13 for command dispatch and the login-record reader
  that supports Linux wtmp files on musl. Keep the upstream help text in the
  command definition and preserve non-UTF-8 paths in `last -f` and its output.
- Use `parse_datetime` 0.17 and Jiff for inclusive time filters and local
  timestamps. Apply the offset at each login and logout, not today's offset.
- Use a standalone library manifest with explicit dependencies. AXE registers
  the library directly.

AXE consumer coverage is in `crates/axe/tests/linux_diagnostics.rs`.
