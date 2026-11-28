# uu_df patches

Source: the `uu_df` 0.13.0 crate from crates.io/uutils/coreutils, upstream
revision `07b76df463390fd56856725201ae52df5df0a063`. The package's upstream
provenance is retained in `.cargo_vcs_info.json` and `Cargo.toml.orig`.

- Replace the selected mount when a better entry for the same device appears,
  rather than appending a second row. The upstream `is_best` ordering and
  filesystem filters are unchanged. Related issue:
  [uutils/coreutils#9883](https://github.com/uutils/coreutils/issues/9883).
- Keep a standalone manifest without benchmarks or their development
  dependencies. The AXE workspace owns dependency resolution and `Cargo.lock`.
  The upstream test module still references its omitted `tempfile` dev-dependency,
  so standalone vendored tests do not compile; this is a packaging-only test
  limitation, not an applet behavior change.

The uucore multicall build embeds df's locales from the pinned coreutils tag,
including the translated help for `-m`.

AXE consumer regressions are in `crates/axe/tests/df_smoke.rs`.
