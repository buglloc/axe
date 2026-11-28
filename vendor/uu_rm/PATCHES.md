# AXE patches to uu_rm 0.13.0

Source: the `uu_rm` 0.13.0 crate from crates.io, uutils/coreutils commit `07b76df463390fd56856725201ae52df5df0a063`.

- Preserve GNU trailing-slash operand semantics: recursive removal empties the
  directory reached through an operand symlink, but retains the symlink and its
  target directory. Links discovered inside that directory are not followed.
  Force mode ignores the final ENOTDIR when unlinking the operand; nonrecursive
  removal still rejects the directory.

Consumer regression: `crates/axe/tests/path_repair.rs`. `just vendor-test` skips upstream targets requiring this non-member package's dev-dependency graph.
