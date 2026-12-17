# russh patches

Source: the `russh` 0.66.2 crate from crates.io, upstream revision
`783e717f416b0d57b4d85ffb64de6853fb519634` (path `russh`). The release
manifest declares Apache-2.0; the license text is included here.
Archive SHA-256: `25af06e8bdcf60aef54e1aae1f26aa586eabdd7692c5167e15f7d5906c9963ec`.

- Add opt-in server receive credit tied to reads from a byte-bounded channel
  stream. The dispatcher can continue processing sibling channels while the
  peer waits for credit on a slow channel. EOF drains buffered bytes; full
  CLOSE separately cancels the stream. The default non-AXE behavior is unchanged.
- Keep encrypted PKCS#5 key decoding warning-free when RSA is disabled.
- Exclude the upstream standalone lockfile. `just vendor-test` skips the
  upstream dev-dependency graph; AXE exercises this mode in the SSH loopback
  tests in `crates/axe/src/applets/sshd.rs`.
