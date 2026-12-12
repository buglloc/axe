# sed-rs patches

Source: the `sed-rs` 2.0.1 crate from crates.io, upstream revision
`e2348f9bff934e7c50f4ff18956fb41d288ab6fa` (`.cargo_vcs_info.json`).

- Keep scripts, addresses, regexes, replacements, transliteration tables,
  labels, commands, and filenames byte-oriented; decode GNU escapes without
  forcing invalid input through UTF-8.
- Share the bracket-expression scanner between delimiter parsing and Oniguruma
  translation. Scan the script bytes before decoding GNU escapes so a delimiter
  inside a regex class is literal without changing how `y///` reads brackets.
- Resolve the active locale with libc so `y///` uses bytes in single-byte
  locales and characters in UTF-8 locales, matching GNU sed's locale model.
- Keep empty-match substitution progress on character boundaries in UTF-8
  locales. GNU sed's `sed/execute.c` `do_subst` advances `matched = 1` byte
  after a vacuous match, which can insert replacements inside a UTF-8 character.
  AXE follows the character-oriented locale contract documented in
  <https://www.gnu.org/software/sed/manual/html_node/Locale-Considerations.html>,
  not that byte-step artifact
  (<https://github.com/mirror/sed/blob/master/sed/execute.c>).
- Open each distinct `w`/`W` and `s///w` target once at startup, truncate regular
  files, retain handles across input cycles, and preserve `/dev/stdout` and
  `/dev/stderr` special outputs.
- Implement GNU `addr1,+N` and `addr1,~N` ranges and preserve input-file
  lifecycle/last-line behavior.
- Publish in-place replacements with source metadata while clearing
  `S_ISUID` and `S_ISGID`, preserving ordinary permission and sticky bits as GNU
  sed does after a `chown`.
- Omit the upstream workspace declaration, binary, integration tests,
  benchmarks, benchmark dependencies, and release profile from the build
  manifest; AXE owns the workspace lockfile.

Upstreamability: the byte pipeline, locale handling, address ranges, and file
lifecycle are intended for upstream; the set-ID clearing patch is an AXE
compatibility backport. No upstream issue or commit is recorded in AXE.

AXE consumer regressions are in `crates/axe/tests/sed_compat.rs` and
`crates/axe/tests/language_repair.rs`.
