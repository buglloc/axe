# AXE patches to uu_join 0.13.0

Source: the `uu_join` 0.13.0 crate from crates.io, commit `07b76df463390fd56856725201ae52df5df0a063`.

`just vendor-test` skips upstream test targets that require the non-member package's dev-dependency graph. AXE integration regressions exercise the bundled consumer.

- Default output emits no synthetic field for whitespace-only input, including
  newline whitespace inside NUL-delimited records.
