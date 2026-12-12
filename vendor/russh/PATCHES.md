# russh patches

Source: the `russh` 0.66.1 crate from crates.io, upstream revision
`047b5ae8b3dfa49fa1d5dd4d01bf32c5aef8c57d` (path `russh`). The release
manifest declares Apache-2.0; the license text is included here.

- Use `ssh-key` 0.7.0 and `ssh-encoding` 0.4.1. The `CryptoVec` writer
  must implement the same `ssh-encoding` trait as `russh`. The published
  `russh-cryptovec` 0.66.0 pins `=0.4.0-rc.2`, so `cryptovec/` contains
  that crate with only the encoding dependency updated. Its crates.io
  archive has SHA-256 `2268368917138c15d6f4105abe15662d9cf4faf02cafa72c0690ddea7e9f0351`;
  upstream marked revision `5bcf538470eae5b0abfc825595b13b496c97b8a7` dirty.
- Add opt-in server receive credit tied to reads from a byte-bounded channel
  stream. The dispatcher can continue processing sibling channels while the
  peer waits for credit on a slow channel. EOF drains buffered bytes; full
  CLOSE separately cancels the stream. The default non-AXE behavior is unchanged.
- Keep encrypted PKCS#5 key decoding warning-free when RSA is disabled.
- Exclude both upstream standalone lockfiles. `just vendor-test` skips the
  upstream dev-dependency graph; AXE exercises this mode in the SSH loopback
  tests in `crates/axe/src/applets/sshd.rs`.
