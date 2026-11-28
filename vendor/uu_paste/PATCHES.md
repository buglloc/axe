# AXE patches to uu_paste 0.13.0

Source: the `uu_paste` 0.13.0 crate from crates.io, commit `07b76df463390fd56856725201ae52df5df0a063`.

`just vendor-test` skips upstream test targets that require the non-member package's dev-dependency graph. AXE integration regressions exercise the bundled consumer.

- Open and process serial operands in order, retaining earlier output and
  continuing to later operands after an open error.
- Serial conversion uses a fixed-size buffer and one pending separator instead
  of collecting an entire file as one output record.
