# uu_fold patches

Source: the `uu_fold` 0.13.0 crate from crates.io, upstream revision
`07b76df463390fd56856725201ae52df5df0a063` (`.cargo_vcs_info.json`, path
`src/uu/fold`).

- Wrap repeatedly while a multi-column character or tab still exceeds the
  width, preserving GNU fold's boundary behavior for long graphemes and raw
  bytes.
- Keep a standalone manifest without the upstream benchmark and benchmark
  dependencies; AXE owns dependency resolution and locales.
- Count nonprinting control characters as one column (except zero-width NUL),
  consistently in ASCII, decoded UTF-8, and retained wraparound buffers.
- Use single-byte folding in C/POSIX locales; UTF-8 byte-count mode counts
  encoded bytes without splitting a decoded character.

Upstreamability: byte and wrapping behavior target GNU fold and are
upstreamable; no upstream issue or commit is recorded in AXE.

AXE consumer regressions are in `crates/axe/tests/core_text_compat.rs` and
`crates/axe/tests/layout_repair.rs`.
