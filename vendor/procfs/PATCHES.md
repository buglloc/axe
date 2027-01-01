# procfs patches

Source: the `procfs` 0.18.0 crate from crates.io, upstream revision
`7d3a0cd0f5b5a8147608fba577b2da26c09dd326` (`.cargo_vcs_info.json`, path
`procfs`).

- Use `usize::MAX` for the unbounded page range instead of the deprecated
  `std::usize::MAX`. The standalone manifest omits examples, benchmarks and
  their dependencies.
- AXE uses the default features of several procutils dependencies but does not
  use the date APIs. Keep `flate2` enabled by default for `/proc/config.gz`.
  Unlike upstream, enable Chrono in both `procfs` and `procfs-core` only when
  the `chrono` feature is requested.

`just vendor-test` skips this non-workspace package because the shipped lockfile
omits the upstream tests' `failure` and `procinfo` dev-dependencies. AXE exercises
its consumers in `crates/axe/tests/procutils_compat.rs`.
