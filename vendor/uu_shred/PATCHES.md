# uu_shred patches

Source: the `uu_shred` 0.13.0 crate from crates.io, upstream revision
`07b76df463390fd56856725201ae52df5df0a063` (`.cargo_vcs_info.json`, path
`src/uu/shred`).

- Flush the truncation with `sync_all` before renaming or unlinking, preserving
  the size change for already open descriptors and independently of the unlink.
- Keep a standalone manifest without upstream workspace lint/benchmark wiring;
  AXE owns dependency resolution.

Upstreamability: synchronizing the final truncation is intended for upstream; no
upstream issue or commit is recorded in AXE.

AXE consumer regressions are in `crates/axe/tests/misc_applets.rs`.
