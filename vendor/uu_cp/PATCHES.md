# AXE patches to uu_cp 0.13.0

Source: the `uu_cp` 0.13.0 crate from crates.io, commit `07b76df463390fd56856725201ae52df5df0a063`.

`just vendor-test` skips upstream test targets that require the non-member package's dev-dependency graph. AXE integration regressions exercise the bundled consumer.

Recursive command-line symlink handling applies `-H` to initial directory
dispatch, the traversal root, directory classification, file copies and final
directory permissions, without following nested symlinks.

Backups rename the destination entry instead of copying its contents, preserving
its inode and hardlink relationships while creating an independent replacement.

No-clobber skips existing same-inode destinations before same-file rejection,
but propagates destination lookup errors such as symlink loops.

