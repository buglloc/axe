# uu_pgrep patches

Source: `uu_pgrep` 0.0.1 from `https://github.com/uutils/procps`, revision
`498c88fdfc93db6893a66e5465f42e8246e3f995` (source path `src/uu/pgrep`).

- Read `-F -` directly from standard input in the matcher used by `pidwait`.
  Parse the first pidfile line without waiting for EOF and apply `-L` to the
  same descriptor the PID is read from.
- Use a standalone manifest; AXE owns dependency resolution.

AXE consumer regressions are in `crates/axe/tests/procutils_compat.rs`.
