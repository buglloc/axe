# uu_pidwait patches

Source: `uu_pidwait` 0.0.1 from `https://github.com/uutils/procps`, revision
`498c88fdfc93db6893a66e5465f42e8246e3f995` (source path `src/uu/pidwait`).

- Build the upstream sources against AXE's `uucore` 0.13 and the local
  `uu_pgrep` matcher so `pidwait -F -` uses the same pidfile handling.

AXE consumer regressions are in `crates/axe/tests/procutils_compat.rs`.
