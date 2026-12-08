# russh patches

Source: the `russh` 0.66.1 crate from crates.io, upstream revision
`047b5ae8b3dfa49fa1d5dd4d01bf32c5aef8c57d` (path `russh`). The release
manifest declares Apache-2.0; the license text is included here.

- Add opt-in server receive credit tied to reads from a byte-bounded channel
  stream. The dispatcher can continue processing sibling channels while the
  peer waits for credit on a slow channel. EOF drains buffered bytes; full
  CLOSE separately cancels the stream. The default non-AXE behavior is unchanged.
- Keep encrypted PKCS#5 key decoding warning-free when RSA is disabled.
- Exclude the upstream standalone lockfile. `just vendor-test` skips the
  upstream dev-dependency graph; AXE exercises this mode in the SSH loopback
  tests in `crates/axe/src/applets/sshd.rs`.
