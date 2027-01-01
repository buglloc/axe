# sed-rs patches

Source: the [`sed-rs` 3.0.1 crate](https://crates.io/crates/sed-rs/3.0.1),
upstream revision `f4dde5e8486ae6ab73dd8884f9d48b6a71343d9f`
(`.cargo_vcs_info.json`). Crate SHA-256:
`19917ac7c69536eccb07231d41a1fb98a81fca80d78bd19aee5e259e0f546f40`.

- Use upstream's lossless script encoding, delimiter parser, address ranges,
  and input and output lifecycle. Keep byte scripts and byte output in the
  library API and return `q`/`Q` status from stream processing.
- Resolve the CLI locale with libc. In single-byte locales, match regexes,
  convert case and transliterate one byte at a time. In UTF-8 locales, a
  pattern containing invalid script bytes still uses byte matching.
- Use Oniguruma for pattern backreferences and leftmost-longest alternation.
  Alternations that mix raw byte escapes with Unicode character steps use
  Rust regex instead. Backreferences with raw literals use byte matching.
  `--sandbox` retains upstream's size-limited Rust regex engine, which rejects
  pattern backreferences.
- Keep empty-match substitution progress on character boundaries in UTF-8
  locales. GNU sed's `sed/execute.c` `do_subst` advances `matched = 1` byte
  after a vacuous match, which can insert replacements inside a UTF-8 character.
  AXE follows the character-oriented locale contract documented in
  <https://www.gnu.org/software/sed/manual/html_node/Locale-Considerations.html>,
  not that byte-step artifact
  (<https://github.com/mirror/sed/blob/master/sed/execute.c>).
- Reject non-regular inputs before opening them for `-i`. Apply metadata and
  sync the replacement after writing, clear both set-ID bits even as root,
  and restore the backup if publication fails. Keep upstream's Linux ACL
  handling.
- Omit the upstream workspace declaration, binary, and release profile from
  the build manifest; AXE owns the workspace lockfile.

AXE consumer regressions are in `crates/axe/tests/sed_compat.rs` and
`crates/axe/tests/language_repair.rs`.
