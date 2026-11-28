# uu_expand patches

Source: the `uu_expand` 0.13.0 crate from crates.io, upstream revision
`07b76df463390fd56856725201ae52df5df0a063` (`.cargo_vcs_info.json`, path
`src/uu/expand`).

- Use byte columns in single-byte locales and Unicode display widths in UTF-8
  locales; `--no-utf8` keeps byte columns regardless of the locale.
- Keep a standalone manifest without the upstream benchmark and benchmark
  dependencies; AXE owns dependency resolution and locales.

AXE consumer regressions are in `crates/axe/tests/core_text_compat.rs` and
`crates/axe/tests/stream_repair.rs`.
