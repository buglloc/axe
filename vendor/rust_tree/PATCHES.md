# rust_tree patches

Source: the `rust_tree` 1.5.0 crate from crates.io, upstream revision
`ac74129e54ce1ea4d9f659cd47a044f041b9b568` (`.cargo_vcs_info.json`).
Crate SHA-256: `5c0c1bc20b1fdeb55d0dd07adfca3fbe470b4ca7532f11c2f517bbb9b1dcf70d`.

- Expose the executable parser and filtered directory walk to AXE so that
  filesystem and `--fromfile` listings share pattern and highlighting rules.
- Preserve raw pathname bytes and resolve `LC_ALL`, `LC_CTYPE`, and `LANG` to
  choose C/UTF-8 quoting, rather than converting names through lossy UTF-8.
- Add GNU-compatible `-N` raw-name and question-mark control-character modes,
  including locale-specific escaping and byte-exact output.
- Match tree 2.3.2 color selection for terminal and redirected output. Keep
  `TREE_COLORS` and `LS_COLORS` codes and suffixes as bytes, including custom
  delimiters and resets, for both filesystem and `--fromfile` listings.
- Keep `-F` indicators outside color sequences. Classify link targets after
  the arrow, show file types in `-p`, and count roots with visible entries.
- Keep a standalone manifest without the upstream binary, integration tests,
  benchmarks, benchmark dependencies, and Windows lockfile; AXE invokes the
  library through its own applet wrapper.

Upstreamability: pathname quoting and the `-N` behavior are intended for
upstream; no upstream issue or commit is recorded in AXE.

AXE consumer regressions are in `crates/axe/tests/tree_compat.rs` and
`crates/axe/tests/path_transport_compat.rs`.
