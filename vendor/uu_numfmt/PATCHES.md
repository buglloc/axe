# uu_numfmt patches

Source: the `uu_numfmt` 0.13.0 crate from crates.io, upstream revision
`07b76df463390fd56856725201ae52df5df0a063` (`.cargo_vcs_info.json`, path
`src/uu/numfmt`).

- Exclude the optional input `--suffix` from the default alignment width.
- Keep a standalone manifest without the upstream benchmark and development-only
  dependencies; AXE owns dependency resolution and locales.

AXE consumer regressions are in `crates/axe/tests/core_text_compat.rs`.
