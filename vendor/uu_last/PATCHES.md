# uu_last patches

Source: `uu_last` 0.0.1 from `https://github.com/uutils/util-linux`,
revision `6e305109ff428fd2906357a402ef5e42c8ec13fd` (source path
`src/uu/last`).

- Use AXE's patched `uucore` 0.13 login-record reader so `last -f` can read
  Linux wtmp files on musl. Keep `uucore` 0.2.2 for command dispatch, help,
  localization and errors.
- Use a standalone library manifest with explicit dependencies. AXE registers
  the library directly.

AXE consumer coverage is in `crates/axe/tests/linux_diagnostics.rs`.
