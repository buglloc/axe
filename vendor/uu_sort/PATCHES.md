# uu_sort patches

Source: the `uu_sort` 0.13.0 crate from crates.io, upstream revision
`07b76df463390fd56856725201ae52df5df0a063` (`.cargo_vcs_info.json`, path
`src/uu/sort`).

- Preserve GNU's exit status 2 for reader and output failures. Check temporary
  writer flushes and reap a compressor even if the flush fails.
- Keep the standalone manifest without upstream benchmarks and benchmark
  development dependencies; AXE owns dependency resolution and locales.

Upstreamability: error propagation targets GNU sort and is upstreamable; no
upstream issue or commit is recorded in AXE.

AXE consumer regressions are in `crates/axe/tests/core_text_compat.rs` and
`crates/axe/tests/layout_repair.rs`.
