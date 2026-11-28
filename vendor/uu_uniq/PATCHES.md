# AXE patches to uu_uniq 0.13.0

Source: the `uu_uniq` 0.13.0 crate from crates.io, commit `07b76df463390fd56856725201ae52df5df0a063`.

`just vendor-test` skips upstream test targets that require the non-member package's dev-dependency graph. AXE integration regressions exercise the bundled consumer.

- Use the active locale to recognize horizontal blanks when skipping fields,
  rather than limiting blanks to their ASCII spellings.
