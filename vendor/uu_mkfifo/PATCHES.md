# uu_mkfifo patches

Source: the `uu_mkfifo` 0.13.0 crate from crates.io, upstream revision
`07b76df463390fd56856725201ae52df5df0a063` (`.cargo_vcs_info.json`, path
`src/uu/mkfifo`).

- Parse FIFO operands as `OsString`/`OsStr` and create them with byte-preserving
  paths, so invalid Unix pathname bytes are not rejected by a UTF-8 conversion.
- Keep a standalone manifest without upstream workspace lint/benchmark wiring;
  AXE owns dependency resolution.

Upstreamability: byte-preserving path handling is intended for upstream; no
upstream issue or commit is recorded in AXE.

AXE consumer regressions are in `crates/axe/tests/admin_terminal_compat.rs`.
