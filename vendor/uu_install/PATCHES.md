# uu_install patches

Source: the `uu_install` 0.13.0 crate from crates.io, upstream revision
`07b76df463390fd56856725201ae52df5df0a063` (`.cargo_vcs_info.json`, path
`src/uu/install`).

- Traverse parent paths containing `..` without dropping an unresolved prefix;
  use pinned directory descriptors to create and modify each component.
- Add the required filesystem/rustix support in the standalone manifest and
  omit upstream workspace benchmark/lint wiring; AXE owns dependency resolution.
- Check source/destination entry identity before backups, including directory
  aliases, while allowing replacement of distinct hardlinks and symlinks pointing
  to the source.

Upstreamability: descriptor-pinned directory creation is intended for upstream;
no upstream issue or commit is recorded in AXE.

AXE consumer regressions are in `crates/axe/tests/admin_terminal_compat.rs`.
