# uu_stat patches

Source: the `uu_stat` 0.13.0 crate from crates.io, upstream revision
`07b76df463390fd56856725201ae52df5df0a063` (`.cargo_vcs_info.json`, path
`src/uu/stat`).

- Keep filenames and symlink targets as `OsStr`/`OsString` through format
  expansion, preserving invalid bytes instead of using lossy UTF-8 strings.
- Keep ASCII single-quote delimiters for `QUOTING_STYLE=locale`, even in UTF-8.
- Preserve `QUOTING_STYLE=literal` bytes through output, including the symlink
  target; selecting the style uses the shared uucore parser.
- Keep a standalone manifest without upstream workspace lint/benchmark wiring;
  AXE owns dependency resolution.

Upstreamability: byte-preserving names and quoting styles target GNU stat and
are upstreamable; no upstream issue or commit is recorded in AXE.

AXE consumer regressions are in `crates/axe/tests/path_transport_compat.rs`.
