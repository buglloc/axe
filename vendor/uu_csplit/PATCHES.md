# uu_csplit patches

Source: the `uu_csplit` 0.13.0 crate from crates.io, upstream revision
`07b76df463390fd56856725201ae52df5df0a063` (`.cargo_vcs_info.json`, path
`src/uu/csplit`).

- Configure byte regex matching from LC_CTYPE; the default Unicode regex mode
  would misclassify non-ASCII byte values in the C locale.
- Keep a standalone manifest without the upstream benchmark and benchmark
  dependencies; AXE owns dependency resolution and locales.

AXE consumer regressions are in `crates/axe/tests/core_text_compat.rs` and
`crates/axe/tests/layout_repair.rs`.
