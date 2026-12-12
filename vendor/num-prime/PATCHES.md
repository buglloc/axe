# num-prime patches

Source: `num-prime` 0.7.0 from crates.io, upstream revision
`a271307d551f517778cf9f838d2285a4e641014b` (`.cargo_vcs_info.json`).

- Use `lru` 0.18.5 for the prime-counting cache (RUSTSEC-2026-0253).
  Its minimum Rust version is 1.85. The library sources are unmodified.
- Keep only the library and its tests. Remove this patch when `uu_factor`
  resolves to a `num-prime` release using a fixed `lru`.
