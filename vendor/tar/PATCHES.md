# tar patches

Source: the `tar` 0.4.47 crate from crates.io, upstream revision
`345f692523563e3c57f204b936aa97c75320b610` (`.cargo_vcs_info.json`).
Archive SHA-256: `371538b942cd836601a670383ddda29bd103594ebfeec5b0aa66e3de8365287c`.

- Write only permission and special mode bits in Unix tar headers. The
  separate typeflag already records the file type, including GNU sparse files.
- Keep the library and its unit tests, without the upstream examples or
  integration test fixtures.

AXE consumer regressions are in `crates/axe/tests/tar_formats.rs`.
