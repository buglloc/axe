# AXE patches to uu_mv 0.13.0

Source: the `uu_mv` 0.13.0 crate from crates.io, commit `07b76df463390fd56856725201ae52df5df0a063`.

`just vendor-test` skips upstream test targets that require the non-member package's dev-dependency graph. AXE integration regressions exercise the bundled consumer.

Destination existence checks use symlink metadata so no-clobber preserves dangling
and cyclic symlinks and backups retain those directory entries.

No-clobber skips same-inode destinations successfully, including directory aliases,
before same-file rejection.
