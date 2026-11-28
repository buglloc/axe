# uu_env patches

Source: the `uu_env` 0.13.0 crate from crates.io, upstream revision
`07b76df463390fd56856725201ae52df5df0a063` (`.cargo_vcs_info.json`, path
`src/uu/env`).

- Return GNU `env`'s failure status 125 for malformed signal operands,
  unsupported argv0 handling, and output/flush failures.
- Flush the environment-only output before returning so a successful write and
  the resulting I/O status are observable by callers.
- Keep a standalone manifest without upstream workspace lint/benchmark wiring;
  AXE owns dependency resolution and locales. `just vendor-test` skips the
  upstream unit tests, which require `temp-env` outside the shipped workspace
  lockfile.

Upstreamability: status and flush behavior target GNU env and are upstreamable;
no upstream issue or commit is recorded in AXE.

AXE consumer regressions are in `crates/axe/tests/admin_terminal_compat.rs`.
