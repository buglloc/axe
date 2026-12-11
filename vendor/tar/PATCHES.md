# tar patches

Source: the `tar` 0.4.46 crate from crates.io, upstream revision
`fc459c149f83bf4daceaa52e17d351989002e1a9` (`.cargo_vcs_info.json`).

- Write only permission and special mode bits in Unix tar headers. The
  separate typeflag already records the file type, including GNU sparse files.
- Keep the library and its unit tests, without the upstream examples or
  integration test fixtures.

AXE consumer regressions are in `crates/axe/tests/tar_formats.rs`.
